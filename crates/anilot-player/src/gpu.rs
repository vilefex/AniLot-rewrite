//! Определение видеокарт: DXGI (Windows), DRM/sysfs ядра (Linux), Apple (macOS).
//!
//! Результат нужен выбору аппаратного декодера ([`crate::hwdec`]): VA-API подходит картам AMD и Intel,
//! NVDEC — NVIDIA, а на гибридных ноутбуках декодировать нужно на той карте, которая выводит картинку
//! (иначе кадры придётся гонять между картами через память).
//!
//! * Windows — `dxgi.dll` загружается во время работы (`CreateDXGIFactory1` → `EnumAdapters1` → `GetDesc1`),
//!   программные адаптеры (WARP, «Microsoft Basic Render Driver») отбрасываются;
//! * Linux — `/sys/class/drm/card*/device/{vendor,device,boot_vga}` и имя драйвера из ссылки `device/driver`;
//!   для каждой карты находится её render-узел `renderD*` (его принимает `--vaapi-device`);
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
    pub device_id: u32,
    pub name: String,
    /// Дискретная карта (по видеопамяти на Windows, по производителю/`boot_vga` на Linux).
    pub discrete: bool,
    /// Карта, к которой подключён основной дисплей (`boot_vga` на Linux, первый адаптер DXGI на Windows).
    pub primary: bool,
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

/// Карта для декодирования: основная (`primary`), иначе первая.
pub fn primary(gpus: &[GpuInfo]) -> Option<&GpuInfo> {
    gpus.iter().find(|g| g.primary).or_else(|| gpus.first())
}

#[cfg(windows)]
fn detect_uncached() -> Vec<GpuInfo> {
    dxgi::enumerate().unwrap_or_default()
}

#[cfg(target_vendor = "apple")]
fn detect_uncached() -> Vec<GpuInfo> {
    vec![GpuInfo {
        vendor: GpuVendor::Apple,
        device_id: 0,
        name: "Apple GPU".into(),
        discrete: false,
        primary: true,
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

/// Разбирает каталог вида `/sys/class/drm` (параметр — чтобы проверять разбор на подготовленном дереве файлов).
/// Узлы `card0-DP-1` (разъёмы) и `renderD*` пропускаются; render-узел карты ищется в `device/drm/`.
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

    let mut out = Vec::new();
    for (_, path) in cards {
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
            device_id,
            name: format!("{} [{:04x}:{:04x}]", vendor.name(), vendor_id, device_id),
            // Внутренняя графика Intel и APU AMD делят память с процессором; признак грубый, но достаточный
            // для порядка выбора (см. `hwdec::select`).
            discrete: matches!(vendor, GpuVendor::Nvidia) || (matches!(vendor, GpuVendor::Amd) && !boot_vga),
            primary: boot_vga,
            driver,
            render_node,
        });
    }
    // Нет ни одной карты с `boot_vga` (виртуалка, ARM SoC): основной считается первая.
    if !out.is_empty() && !out.iter().any(|g| g.primary) {
        out[0].primary = true;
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
                        device_id: d.device_id,
                        name,
                        // Больше 512 МиБ выделенной видеопамяти — признак дискретного адаптера.
                        discrete: d.dedicated_video_memory > 512 << 20,
                        // DXGI перечисляет адаптеры начиная с того, к которому подключён основной вывод.
                        primary: i == 0,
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
        let p = std::env::temp_dir().join(format!("anilot-gpu-{tag}-{}", std::process::id()));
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
}
