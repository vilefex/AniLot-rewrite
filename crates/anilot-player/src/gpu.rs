//! Определение видеокарт: DXGI (Windows), DRM/sysfs ядра (Linux), Apple (macOS).
//!
//! Результат нужен выбору аппаратного декодера ([`crate::hwdec`]): VA-API подходит картам AMD и Intel,
//! NVDEC — NVIDIA, а на гибридных ноутбуках декодировать нужно на той карте, которая выводит картинку
//! (иначе кадры придётся гонять между картами через память).
//!
//! * Windows — `dxgi.dll` загружается во время работы (`CreateDXGIFactory1` → `EnumAdapters1` → `GetDesc1`),
//!   программные адаптеры (WARP, «Microsoft Basic Render Driver») отбрасываются;
//! * Linux — `/sys/class/drm/card*/device/{vendor,device,boot_vga,uevent}` и имя драйвера из ссылки `device/driver`;
//!   для каждой карты находится её render-узел `renderD*` (его принимает `--vaapi-device`). Какая карта «основная»,
//!   определяется **не** по `boot_vga` (это лишь карта, инициализированная прошинкой при загрузке: на ПК с монитором на
//!   дискретной карте и на ноутбуках в режиме dGPU-only она не та, что выводит картинку), а по подключённым дисплеям
//!   (`card*-<разъём>/status == connected`); `boot_vga` — лишь второй признак. Для гибридной графики и PRIME учитываются
//!   переменные окружения (`DRI_PRIME`, `__NV_PRIME_RENDER_OFFLOAD`, `ANILOT_GPU`) — см. [`render_gpu`];
//! * macOS — одна карта «Apple» (VideoToolbox не зависит от производителя GPU).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Other(u32),
}

impl GpuVendor {
    /// PCI vendor id → производитель.
    pub fn from_pci(id: u32) -> GpuVendor {
        match id {
            0x10DE => GpuVendor::Nvidia,
            0x1002 | 0x1022 => GpuVendor::Amd,
            0x8086 => GpuVendor::Intel,
            0x106B => GpuVendor::Apple,
            other => GpuVendor::Other(other),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA",
            GpuVendor::Amd => "AMD",
            GpuVendor::Intel => "Intel",
            GpuVendor::Apple => "Apple",
            GpuVendor::Other(_) => "Unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuInfo {
    pub vendor: GpuVendor,
    /// PCI vendor id (`0x10de`…); `0` — неизвестен.
    pub vendor_id: u32,
    pub device_id: u32,
    pub name: String,
    /// Дискретная карта (по видеопамяти на Windows, по производителю/`boot_vga` на Linux).
    pub discrete: bool,
    /// Карта, к которой подключён основной дисплей (Linux: карта с подключёнными разъёмами, при равенстве — `boot_vga`;
    /// Windows: первый адаптер DXGI).
    pub primary: bool,
    /// Linux: карту инициализировала прошивка при загрузке (`boot_vga`). Не признак «выводит картинку».
    pub boot_vga: bool,
    /// Linux: к карте подключён хотя бы один дисплей (`card*-<разъём>/status == connected`).
    pub display_connected: bool,
    /// Linux: адрес на шине PCI (`0000:01:00.0`) — по нему сопоставляется `DRI_PRIME=pci-0000_01_00_0`.
    pub pci_slot: Option<String>,
    /// Имя драйвера ядра (`i915`, `xe`, `amdgpu`, `nvidia`, `nouveau`…), если известно.
    pub driver: Option<String>,
    /// Render-узел DRM (`/dev/dri/renderD128`), если известен.
    pub render_node: Option<PathBuf>,
}

/// Все видеокарты системы (без программных адаптеров). Результат вычисляется один раз за запуск.
pub fn detect() -> &'static [GpuInfo] {
    static CACHE: OnceLock<Vec<GpuInfo>> = OnceLock::new();
    CACHE.get_or_init(detect_uncached)
}

/// Карта, к которой подключён основной дисплей (`primary`), иначе первая.
pub fn primary(gpus: &[GpuInfo]) -> Option<&GpuInfo> {
    gpus.iter().find(|g| g.primary).or_else(|| gpus.first())
}

/// Пожелания к выбору карты: переменные окружения гибридной графики. Читаются один раз ([`GpuPrefs::from_env`]),
/// а выбор — чистая функция [`render_gpu`] (её проверяют тесты).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuPrefs {
    /// `ANILOT_GPU`: `nvidia` / `amd` / `intel`, путь к render-узлу (`/dev/dri/renderD129`), адрес PCI
    /// (`0000:01:00.0` или `pci-0000_01_00_0`) или `vendor:device` (`10de:2520`). Самый сильный признак.
    pub explicit: Option<String>,
    /// `DRI_PRIME` (Mesa): `1` — «другая, не основная карта»; `pci-0000_01_00_0`; `10de:2520`. `0` и пусто — не задано.
    pub dri_prime: Option<String>,
    /// `__NV_PRIME_RENDER_OFFLOAD=1` (NVIDIA PRIME render offload): рисовать и декодировать на NVIDIA.
    pub nv_offload: bool,
}

impl GpuPrefs {
    pub fn from_env() -> GpuPrefs {
        GpuPrefs::from_vars(|k| std::env::var(k).ok())
    }

    pub fn from_vars(get: impl Fn(&str) -> Option<String>) -> GpuPrefs {
        let nonempty = |k: &str| get(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        GpuPrefs {
            explicit: nonempty("ANILOT_GPU"),
            dri_prime: nonempty("DRI_PRIME").map(|v| v.trim_end_matches('!').to_string()).filter(|v| v != "0" && !v.eq_ignore_ascii_case("false")),
            nv_offload: nonempty("__NV_PRIME_RENDER_OFFLOAD").is_some_and(|v| v != "0"),
        }
    }
}

/// Почему выбрана именно эта карта (для журнала и окна «Информация»).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickReason {
    /// Явное указание пользователя (`ANILOT_GPU`).
    Explicit,
    /// `__NV_PRIME_RENDER_OFFLOAD=1`.
    NvOffload,
    /// `DRI_PRIME`.
    DriPrime,
    /// Карта с подключённым основным дисплеем (то, чем по умолчанию рисует композитор / X-сервер).
    Display,
    /// Нет данных о дисплеях: карта, инициализированная прошивкой, или первая.
    Fallback,
}

fn matches_selector(g: &GpuInfo, sel: &str) -> bool {
    let sel = sel.trim();
    let lower = sel.to_ascii_lowercase();
    match lower.as_str() {
        "nvidia" => return g.vendor == GpuVendor::Nvidia,
        "amd" | "radeon" => return g.vendor == GpuVendor::Amd,
        "intel" => return g.vendor == GpuVendor::Intel,
        _ => {}
    }
    if sel.starts_with("/dev/") {
        return g.render_node.as_deref() == Some(Path::new(sel));
    }
    // `pci-0000_01_00_0` (формат DRI_PRIME) или `0000:01:00.0`.
    let slot = lower.strip_prefix("pci-").map(|r| {
        // Только последний `_` — функция устройства (`.`), остальные — `:`.
        let mut chars: Vec<char> = r.chars().map(|c| if c == '_' { ':' } else { c }).collect();
        if let Some(i) = r.rfind('_') {
            chars[i] = '.';
        }
        chars.into_iter().collect::<String>()
    });
    let slot = slot.unwrap_or_else(|| lower.clone());
    if g.pci_slot.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&slot)) {
        return true;
    }
    // `10de:2520`
    if let Some((v, d)) = lower.split_once(':') {
        if let (Some(v), Some(d)) = (parse_hex_id(v), parse_hex_id(d)) {
            return g.vendor_id == v && g.device_id == d;
        }
    }
    false
}

/// Карта, на которой будут рисовать и декодировать. Порядок: `ANILOT_GPU` → NVIDIA PRIME offload → `DRI_PRIME` → карта
/// с подключённым дисплеем → `boot_vga` → первая. На ПК с монитором на дискретной карте и ноутбуках в режиме
/// dGPU-only это не та карта, что отмечена `boot_vga`.
pub fn render_gpu<'a>(gpus: &'a [GpuInfo], prefs: &GpuPrefs) -> Option<(&'a GpuInfo, PickReason)> {
    if let Some(sel) = &prefs.explicit {
        if let Some(g) = gpus.iter().find(|g| matches_selector(g, sel)) {
            return Some((g, PickReason::Explicit));
        }
    }
    if prefs.nv_offload {
        if let Some(g) = gpus.iter().find(|g| g.vendor == GpuVendor::Nvidia) {
            return Some((g, PickReason::NvOffload));
        }
    }
    if let Some(v) = &prefs.dri_prime {
        let picked = if v == "1" || v.eq_ignore_ascii_case("true") {
            // «Другая карта»: не та, что выводит картинку; из нескольких — дискретная (при равенстве — первая).
            let main = primary(gpus);
            gpus.iter()
                .filter(|g| main.map_or(true, |m| !std::ptr::eq(*g, m)))
                .fold(None::<&GpuInfo>, |best, g| match best {
                    Some(b) if b.discrete >= g.discrete => Some(b),
                    _ => Some(g),
                })
        } else {
            gpus.iter().find(|g| matches_selector(g, v))
        };
        if let Some(g) = picked {
            return Some((g, PickReason::DriPrime));
        }
    }
    let g = primary(gpus)?;
    Some((g, if g.display_connected || gpus.len() == 1 { PickReason::Display } else { PickReason::Fallback }))
}

#[cfg(windows)]
fn detect_uncached() -> Vec<GpuInfo> {
    dxgi::enumerate().unwrap_or_default()
}

#[cfg(target_vendor = "apple")]
fn detect_uncached() -> Vec<GpuInfo> {
    vec![GpuInfo {
        vendor: GpuVendor::Apple,
        vendor_id: 0x106B,
        device_id: 0,
        name: "Apple GPU".into(),
        discrete: false,
        primary: true,
        boot_vga: false,
        display_connected: true,
        pci_slot: None,
        driver: None,
        render_node: None,
    }]
}

#[cfg(all(not(windows), not(target_vendor = "apple")))]
fn detect_uncached() -> Vec<GpuInfo> {
    scan_drm(Path::new("/sys/class/drm"))
}

// ───────────────────────── Linux: DRM / sysfs ─────────────────────────

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// `0x10de` / `0x1002` → число.
pub fn parse_hex_id(s: &str) -> Option<u32> {
    u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
}

/// Карты, к которым подключён хотя бы один дисплей: каталоги разъёмов `card1-eDP-1` с `status == connected`.
fn connected_cards(root: &Path) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((card, _connector)) = name.split_once('-') else { continue };
        let digits = card.strip_prefix("card").unwrap_or("");
        if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if read_trim(&e.path().join("status")).as_deref() == Some("connected") {
            out.insert(card.to_string());
        }
    }
    out
}

/// Адрес PCI устройства: `PCI_SLOT_NAME` из `uevent`, иначе имя целевого каталога ссылки `device`.
fn pci_slot_of(dev: &Path) -> Option<String> {
    if let Ok(u) = std::fs::read_to_string(dev.join("uevent")) {
        if let Some(v) = u.lines().find_map(|l| l.strip_prefix("PCI_SLOT_NAME=")) {
            return Some(v.trim().to_string());
        }
    }
    std::fs::read_link(dev).ok().and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()))
}

/// Дискретная ли карта. NVIDIA — да (кроме встроенных Tegra); AMD — по объёму выделенной видеопамяти (у APU это
/// небольшой кусок оперативной памяти; без данных — «не загрузочная»); Intel — только Arc/Flex (есть локальная память).
fn is_discrete(vendor: GpuVendor, driver: Option<&str>, card: &Path, dev: &Path, boot_vga: bool) -> bool {
    match vendor {
        GpuVendor::Nvidia => driver != Some("tegra"),
        GpuVendor::Amd => match read_trim(&dev.join("mem_info_vram_total")).and_then(|s| s.parse::<u64>().ok()) {
            Some(bytes) => bytes >= 3 << 30,
            None => !boot_vga,
        },
        GpuVendor::Intel => card.join("lmem_total_bytes").exists() || dev.join("lmem_total_bytes").exists(),
        _ => false,
    }
}

/// Разбирает каталог вида `/sys/class/drm` (параметр — чтобы проверять разбор на подготовленном дереве файлов).
/// Узлы `card0-DP-1` (разъёмы) и `renderD*` пропускаются; render-узел карты ищется в `device/drm/`.
///
/// «Основная» карта (`primary`) — та, к которой подключён дисплей; если дисплеи подключены к нескольким, то среди них
/// загрузочная (`boot_vga`), иначе первая из них. Нет сведений о дисплеях (виртуалка, ARM SoC, пустой `status`) —
/// загрузочная, иначе первая.
pub fn scan_drm(root: &Path) -> Vec<GpuInfo> {
    let Ok(rd) = std::fs::read_dir(root) else { return Vec::new() };
    let mut cards: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let digits = name.strip_prefix("card")?;
            (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit())).then(|| (name, e.path()))
        })
        .collect();
    cards.sort_by_key(|(n, _)| n[4..].parse::<u32>().unwrap_or(u32::MAX));
    let connected = connected_cards(root);

    let mut out = Vec::new();
    for (card_name, path) in cards {
        let dev = path.join("device");
        let Some(vendor_id) = read_trim(&dev.join("vendor")).and_then(|s| parse_hex_id(&s)) else { continue };
        let device_id = read_trim(&dev.join("device")).and_then(|s| parse_hex_id(&s)).unwrap_or(0);
        let driver = std::fs::read_link(dev.join("driver"))
            .ok()
            .and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()));
        let boot_vga = read_trim(&dev.join("boot_vga")).as_deref() == Some("1");
        let render_node = std::fs::read_dir(dev.join("drm")).ok().and_then(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .find(|n| n.starts_with("renderD"))
                .map(|n| PathBuf::from("/dev/dri").join(n))
        });
        let vendor = GpuVendor::from_pci(vendor_id);
        out.push(GpuInfo {
            vendor,
            vendor_id,
            device_id,
            name: format!("{} [{:04x}:{:04x}]", vendor.name(), vendor_id, device_id),
            discrete: is_discrete(vendor, driver.as_deref(), &path, &dev, boot_vga),
            primary: false,
            boot_vga,
            display_connected: connected.contains(&card_name),
            pci_slot: pci_slot_of(&dev),
            driver,
            render_node,
        });
    }
    // Основная: дисплей важнее `boot_vga`. Среди карт с дисплеем — загрузочная, иначе первая; без дисплеев — по `boot_vga`.
    let pick = out
        .iter()
        .position(|g| g.display_connected && g.boot_vga)
        .or_else(|| out.iter().position(|g| g.display_connected))
        .or_else(|| out.iter().position(|g| g.boot_vga))
        .or(if out.is_empty() { None } else { Some(0) });
    if let Some(i) = pick {
        out[i].primary = true;
    }
    out
}

// ───────────────────────── Windows: DXGI ─────────────────────────

#[cfg(windows)]
mod dxgi {
    use super::*;
    use std::ffi::c_void;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    /// `IID_IDXGIFactory1` = {770aae78-f26f-4dba-a829-253c83d1b387}
    const IID_FACTORY1: Guid = Guid(0x770a_ae78, 0xf26f, 0x4dba, [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87]);

    #[repr(C)]
    struct AdapterDesc1 {
        description: [u16; 128],
        vendor_id: u32,
        device_id: u32,
        sub_sys_id: u32,
        revision: u32,
        dedicated_video_memory: usize,
        dedicated_system_memory: usize,
        shared_system_memory: usize,
        luid_low: u32,
        luid_high: i32,
        flags: u32,
    }

    const FLAG_SOFTWARE: u32 = 2;
    const DXGI_ERROR_NOT_FOUND: i32 = 0x887A_0002u32 as i32;

    type Unknown = *mut *const usize;
    type FnRelease = unsafe extern "system" fn(Unknown) -> u32;
    type FnEnum = unsafe extern "system" fn(Unknown, u32, *mut Unknown) -> i32;
    type FnDesc = unsafe extern "system" fn(Unknown, *mut AdapterDesc1) -> i32;
    type FnCreate = unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32;

    /// Метод `index` таблицы виртуальных функций COM-объекта.
    unsafe fn vt<T: Copy>(obj: Unknown, index: usize) -> T {
        let table = *obj;
        std::mem::transmute_copy::<usize, T>(&*table.add(index))
    }

    pub fn enumerate() -> Option<Vec<GpuInfo>> {
        unsafe {
            let lib = libloading::Library::new("dxgi.dll").ok()?;
            let create: libloading::Symbol<FnCreate> = lib.get(b"CreateDXGIFactory1\0").ok()?;
            let mut raw: *mut c_void = std::ptr::null_mut();
            if create(&IID_FACTORY1, &mut raw) < 0 || raw.is_null() {
                return None;
            }
            let factory = raw as Unknown;
            let mut out = Vec::new();
            let mut i = 0u32;
            loop {
                let mut adapter: Unknown = std::ptr::null_mut();
                // IDXGIFactory1::EnumAdapters1 — слот 12.
                let hr = vt::<FnEnum>(factory, 12)(factory, i, &mut adapter);
                if hr == DXGI_ERROR_NOT_FOUND || hr < 0 || adapter.is_null() {
                    break;
                }
                let mut d: AdapterDesc1 = std::mem::zeroed();
                // IDXGIAdapter1::GetDesc1 — слот 10.
                if vt::<FnDesc>(adapter, 10)(adapter, &mut d) >= 0 && d.flags & FLAG_SOFTWARE == 0 && d.vendor_id != 0x1414 {
                    let end = d.description.iter().position(|&c| c == 0).unwrap_or(128);
                    let name = String::from_utf16_lossy(&d.description[..end]);
                    out.push(GpuInfo {
                        vendor: GpuVendor::from_pci(d.vendor_id),
                        vendor_id: d.vendor_id,
                        device_id: d.device_id,
                        name,
                        // Больше 512 МиБ выделенной видеопамяти — признак дискретного адаптера.
                        discrete: d.dedicated_video_memory > 512 << 20,
                        // DXGI перечисляет адаптеры начиная с того, к которому подключён основной вывод.
                        primary: i == 0,
                        boot_vga: false,
                        display_connected: i == 0,
                        pci_slot: None,
                        driver: None,
                        render_node: None,
                    });
                }
                // IUnknown::Release — слот 2.
                vt::<FnRelease>(adapter, 2)(adapter);
                i += 1;
            }
            vt::<FnRelease>(factory, 2)(factory);
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn card(root: &Path, name: &str, vendor: &str, device: &str, boot: Option<&str>, render: Option<&str>) {
        let dev = root.join(name).join("device");
        fs::create_dir_all(&dev).unwrap();
        fs::write(dev.join("vendor"), format!("{vendor}\n")).unwrap();
        fs::write(dev.join("device"), format!("{device}\n")).unwrap();
        if let Some(b) = boot {
            fs::write(dev.join("boot_vga"), format!("{b}\n")).unwrap();
        }
        if let Some(r) = render {
            fs::create_dir_all(dev.join("drm").join(r)).unwrap();
            fs::create_dir_all(dev.join("drm").join(name)).unwrap();
        }
    }

    fn tmp(tag: &str) -> PathBuf {
        // Несколько тестов одновременно вызывают hybrid() с одним tag.
        // У каждого вызова должен быть отдельный каталог, иначе параллельные
        // тесты могут удалить дерево sysfs друг у друга.
        static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("anilot-gpu-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn pci_vendors() {
        assert_eq!(GpuVendor::from_pci(0x10DE), GpuVendor::Nvidia);
        assert_eq!(GpuVendor::from_pci(0x1002), GpuVendor::Amd);
        assert_eq!(GpuVendor::from_pci(0x8086), GpuVendor::Intel);
        assert_eq!(GpuVendor::from_pci(0x1234), GpuVendor::Other(0x1234));
        assert_eq!(parse_hex_id("0x10de\n"), Some(0x10DE));
        assert_eq!(parse_hex_id("zz"), None);
    }

    #[test]
    fn hybrid_laptop_keeps_the_boot_card_primary() {
        let root = tmp("hybrid");
        card(&root, "card0", "0x8086", "0x46a6", Some("1"), Some("renderD128"));
        card(&root, "card1", "0x10de", "0x2520", Some("0"), Some("renderD129"));
        // Разъёмы и render-узлы не принимаются за карты.
        fs::create_dir_all(root.join("card0-eDP-1")).unwrap();
        fs::create_dir_all(root.join("renderD128")).unwrap();
        let g = scan_drm(&root);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].vendor, g[0].primary), (GpuVendor::Intel, true));
        assert_eq!((g[1].vendor, g[1].primary, g[1].discrete), (GpuVendor::Nvidia, false, true));
        assert_eq!(g[0].render_node.as_deref(), Some(Path::new("/dev/dri/renderD128")));
        assert_eq!(primary(&g).unwrap().vendor, GpuVendor::Intel);
    }

    #[test]
    fn without_boot_vga_the_first_card_is_primary() {
        let root = tmp("single");
        card(&root, "card0", "0x1002", "0x73bf", None, None);
        let g = scan_drm(&root);
        assert_eq!(g.len(), 1);
        assert!(g[0].primary);
        assert!(g[0].render_node.is_none());
    }

    #[test]
    fn missing_sysfs_is_empty() {
        assert!(scan_drm(Path::new("/definitely/not/here")).is_empty());
    }

    #[test]
    fn cards_sorted_numerically() {
        let root = tmp("order");
        card(&root, "card10", "0x8086", "0x1", None, None);
        card(&root, "card2", "0x1002", "0x2", None, None);
        let g = scan_drm(&root);
        assert_eq!(g[0].vendor, GpuVendor::Amd);
    }

    fn connector(root: &Path, name: &str, status: &str) {
        let d = root.join(name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("status"), format!("{status}\n")).unwrap();
    }

    fn slot(root: &Path, card: &str, pci: &str) {
        fs::write(root.join(card).join("device").join("uevent"), format!("DRIVER=x\nPCI_SLOT_NAME={pci}\n")).unwrap();
    }

    #[test]
    fn monitor_on_the_discrete_card_beats_boot_vga() {
        // ПК: прошивка инициализировала iGPU (boot_vga), но монитор воткнут в дискретную карту.
        let root = tmp("monitor-on-dgpu");
        card(&root, "card0", "0x8086", "0x4680", Some("1"), Some("renderD128"));
        card(&root, "card1", "0x10de", "0x2684", Some("0"), Some("renderD129"));
        connector(&root, "card0-HDMI-A-1", "disconnected");
        connector(&root, "card1-DP-1", "connected");
        let g = scan_drm(&root);
        assert_eq!((g[0].boot_vga, g[0].display_connected, g[0].primary), (true, false, false));
        assert_eq!((g[1].boot_vga, g[1].display_connected, g[1].primary), (false, true, true));
        assert_eq!(primary(&g).unwrap().vendor, GpuVendor::Nvidia);
        assert_eq!(render_gpu(&g, &GpuPrefs::default()).unwrap().1, PickReason::Display);
    }

    #[test]
    fn hybrid_laptop_with_external_monitor_on_dgpu_stays_on_the_boot_igpu() {
        // eDP — на iGPU, HDMI — на NVIDIA: дисплеи у обеих, выбирается загрузочная (на ней обычно живёт композитор).
        let root = tmp("laptop-hdmi");
        card(&root, "card0", "0x8086", "0x46a6", Some("1"), Some("renderD128"));
        card(&root, "card1", "0x10de", "0x2520", Some("0"), Some("renderD129"));
        connector(&root, "card0-eDP-1", "connected");
        connector(&root, "card1-HDMI-A-1", "connected");
        let g = scan_drm(&root);
        assert_eq!(primary(&g).unwrap().vendor, GpuVendor::Intel);
        assert!(g[0].display_connected && g[1].display_connected);
    }

    #[test]
    fn dgpu_only_mode_follows_the_display_even_if_boot_vga_is_elsewhere() {
        let root = tmp("dgpu-only");
        card(&root, "card0", "0x1002", "0x1681", Some("1"), Some("renderD128")); // iGPU AMD без дисплеев
        card(&root, "card1", "0x10de", "0x2520", None, Some("renderD129"));
        connector(&root, "card1-eDP-1", "connected");
        connector(&root, "card0-Writeback-1", "unknown");
        let g = scan_drm(&root);
        assert_eq!(primary(&g).unwrap().vendor, GpuVendor::Nvidia);
    }

    #[test]
    fn connector_nodes_are_not_cards_and_status_must_be_connected() {
        let root = tmp("connectors");
        card(&root, "card0", "0x8086", "0x1", Some("1"), None);
        connector(&root, "card0-DP-1", "disconnected");
        connector(&root, "card0-DP-2", "unknown");
        let g = scan_drm(&root);
        assert_eq!(g.len(), 1);
        assert!(!g[0].display_connected);
        assert!(g[0].primary, "без дисплеев единственная карта всё равно основная");
    }

    #[test]
    fn pci_slot_and_discreteness_are_read_from_sysfs() {
        let root = tmp("slot");
        card(&root, "card0", "0x1002", "0x73bf", Some("0"), Some("renderD128"));
        slot(&root, "card0", "0000:03:00.0");
        fs::write(root.join("card0/device/mem_info_vram_total"), "17163091968\n").unwrap();
        card(&root, "card1", "0x1002", "0x1681", Some("1"), Some("renderD129"));
        fs::write(root.join("card1/device/mem_info_vram_total"), "536870912\n").unwrap();
        let g = scan_drm(&root);
        assert_eq!(g[0].pci_slot.as_deref(), Some("0000:03:00.0"));
        assert!(g[0].discrete, "16 ГБ видеопамяти — дискретная");
        assert!(!g[1].discrete, "512 МБ — APU, хотя карта не boot_vga у первой");
    }

    fn hybrid() -> Vec<GpuInfo> {
        let root = tmp("prime-set");
        card(&root, "card0", "0x8086", "0x46a6", Some("1"), Some("renderD128"));
        card(&root, "card1", "0x10de", "0x2520", Some("0"), Some("renderD129"));
        connector(&root, "card0-eDP-1", "connected");
        slot(&root, "card1", "0000:01:00.0");
        scan_drm(&root)
    }

    fn prefs(vars: &[(&str, &str)]) -> GpuPrefs {
        GpuPrefs::from_vars(|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()))
    }

    #[test]
    fn default_render_gpu_is_the_display_gpu() {
        let g = hybrid();
        let (gpu, why) = render_gpu(&g, &GpuPrefs::default()).unwrap();
        assert_eq!((gpu.vendor, why), (GpuVendor::Intel, PickReason::Display));
    }

    #[test]
    fn dri_prime_variants() {
        let g = hybrid();
        // DRI_PRIME=1 — «не основная»; `!` в конце (без отката) не мешает.
        for v in ["1", "1!"] {
            let (gpu, why) = render_gpu(&g, &prefs(&[("DRI_PRIME", v)])).unwrap();
            assert_eq!((gpu.vendor, why), (GpuVendor::Nvidia, PickReason::DriPrime), "DRI_PRIME={v}");
        }
        // По адресу PCI и по vendor:device.
        assert_eq!(render_gpu(&g, &prefs(&[("DRI_PRIME", "pci-0000_01_00_0")])).unwrap().0.vendor, GpuVendor::Nvidia);
        assert_eq!(render_gpu(&g, &prefs(&[("DRI_PRIME", "10de:2520")])).unwrap().0.vendor, GpuVendor::Nvidia);
        assert_eq!(render_gpu(&g, &prefs(&[("DRI_PRIME", "8086:46a6")])).unwrap().0.vendor, GpuVendor::Intel);
        // 0 / пусто / неизвестная карта — как будто не задано.
        for v in ["0", "", "pci-0000_09_00_0"] {
            let (gpu, _) = render_gpu(&g, &prefs(&[("DRI_PRIME", v)])).unwrap();
            assert_eq!(gpu.vendor, GpuVendor::Intel, "DRI_PRIME={v:?}");
        }
        // Одна карта: «другой» нет — остаётся та же.
        assert_eq!(render_gpu(&g[..1], &prefs(&[("DRI_PRIME", "1")])).unwrap().0.vendor, GpuVendor::Intel);
    }

    #[test]
    fn nvidia_offload_and_explicit_override() {
        let g = hybrid();
        let (gpu, why) = render_gpu(&g, &prefs(&[("__NV_PRIME_RENDER_OFFLOAD", "1")])).unwrap();
        assert_eq!((gpu.vendor, why), (GpuVendor::Nvidia, PickReason::NvOffload));
        assert_eq!(render_gpu(&g, &prefs(&[("__NV_PRIME_RENDER_OFFLOAD", "0")])).unwrap().0.vendor, GpuVendor::Intel);
        // ANILOT_GPU сильнее всех остальных признаков.
        let p = prefs(&[("ANILOT_GPU", "intel"), ("DRI_PRIME", "1"), ("__NV_PRIME_RENDER_OFFLOAD", "1")]);
        let (gpu, why) = render_gpu(&g, &p).unwrap();
        assert_eq!((gpu.vendor, why), (GpuVendor::Intel, PickReason::Explicit));
        assert_eq!(render_gpu(&g, &prefs(&[("ANILOT_GPU", "/dev/dri/renderD129")])).unwrap().0.vendor, GpuVendor::Nvidia);
        assert_eq!(render_gpu(&g, &prefs(&[("ANILOT_GPU", "0000:01:00.0")])).unwrap().0.vendor, GpuVendor::Nvidia);
        // Карты нет в системе — указание игнорируется, плеер не остаётся без карты.
        assert_eq!(render_gpu(&g, &prefs(&[("ANILOT_GPU", "amd")])).unwrap().0.vendor, GpuVendor::Intel);
    }

    #[test]
    fn no_gpus_means_no_choice() {
        assert!(render_gpu(&[], &GpuPrefs::default()).is_none());
        assert!(render_gpu(&[], &prefs(&[("DRI_PRIME", "1")])).is_none());
    }
}
