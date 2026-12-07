//! Выбор аппаратного декодера под видеокарту и графическую сессию.
//!
//! Цель — **кадр не покидает видеопамять**: декодирует ASIC видеокарты, а шейдеры libmpv читают его как
//! текстуру через интероп (D3D11 ↔ D3D11, VA-API ↔ EGL, VideoToolbox ↔ IOSurface). Варианты `*-copy`
//! возвращают кадр в оперативную память (копия на CPU), поэтому в автоматический выбор не входят: при отсутствии
//! рабочего интеропа лучше программный декодер, чем скрытая копия каждого кадра. Явный выбор пользователя
//! (`HwDecodeMode::Prefer`) уважается как есть.
//!
//! | Платформа | Вывод | Декодер |
//! | --- | --- | --- |
//! | Windows | D3D11 (нативный `gpu-context=d3d11`) | `d3d11va` для карт всех производителей |
//! | Linux X11 | EGL (`x11egl`) | AMD/Intel — `vaapi`; NVIDIA — `nvdec`, затем `vaapi` (nvidia-vaapi-driver) |
//! | Linux Wayland | EGL через `wl_egl_window` и render API; mpv получает `wl_display` | то же |
//! | macOS | OpenGL → IOSurface | `videotoolbox` |

use crate::gpu::{self, GpuInfo, GpuPrefs, GpuVendor, PickReason};
use crate::settings::{HwDecodeMode, Platform};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayServer {
    Wayland,
    X11,
    /// Не Linux или графическая сессия не определена.
    None,
}

impl DisplayServer {
    /// Wayland, если есть `WAYLAND_DISPLAY` (приоритет у `XDG_SESSION_TYPE`), иначе X11 при наличии `DISPLAY`.
    pub fn from_env() -> DisplayServer {
        let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Self::from_vars(get("XDG_SESSION_TYPE").as_deref(), get("WAYLAND_DISPLAY").is_some(), get("DISPLAY").is_some())
    }

    pub fn from_vars(session_type: Option<&str>, wayland_display: bool, x_display: bool) -> DisplayServer {
        match session_type {
            Some("wayland") if wayland_display => return DisplayServer::Wayland,
            Some("x11") if x_display => return DisplayServer::X11,
            _ => {}
        }
        if wayland_display {
            DisplayServer::Wayland
        } else if x_display {
            DisplayServer::X11
        } else {
            DisplayServer::None
        }
    }
}

/// Итог выбора: значения опций mpv и пояснение для окна «Информация».
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HwPlan {
    /// Значение опции `hwdec`.
    pub hwdec: String,
    /// `gpu-api` / `gpu-context` нативного видеовыхода (Windows, X11). `None` — не навязывать.
    pub gpu_api: Option<&'static str>,
    pub gpu_context: Option<&'static str>,
    /// `--vaapi-device`: render-узел основной карты (нужен на гибридных системах).
    pub vaapi_device: Option<PathBuf>,
    /// Кадры остаются в видеопамяти на всём пути (нет `*-copy` и программного декодера).
    pub zero_copy: bool,
    pub note: String,
}

pub fn is_zero_copy(hwdec: &str) -> bool {
    hwdec != "no" && !hwdec.is_empty() && hwdec.split(',').all(|h| !h.trim().ends_with("-copy") && h.trim() != "no")
}

/// Выбор без учёта переменных окружения гибридной графики (карта с дисплеем).
pub fn select(platform: Platform, gpus: &[GpuInfo], session: DisplayServer) -> HwPlan {
    select_with(platform, gpus, session, &GpuPrefs::default())
}

/// Чистая функция выбора (для тестов и для [`auto_value`]): `prefs` — `DRI_PRIME`, `__NV_PRIME_RENDER_OFFLOAD`,
/// `ANILOT_GPU` (см. [`gpu::render_gpu`]).
pub fn select_with(platform: Platform, gpus: &[GpuInfo], session: DisplayServer, prefs: &GpuPrefs) -> HwPlan {
    let mut plan = HwPlan {
        hwdec: String::new(),
        gpu_api: None,
        gpu_context: None,
        vaapi_device: None,
        zero_copy: true,
        note: String::new(),
    };
    match platform {
        Platform::Windows => {
            plan.hwdec = "d3d11va".into();
            plan.gpu_api = Some("d3d11");
            plan.gpu_context = Some("d3d11");
            plan.note = "D3D11VA → D3D11: декодер и рендерер на одном устройстве".into();
        }
        Platform::MacOs | Platform::Ios => {
            plan.hwdec = "videotoolbox".into();
            plan.note = "VideoToolbox → IOSurface".into();
        }
        Platform::Android => {
            plan.hwdec = "mediacodec".into();
            plan.note = "MediaCodec → Surface".into();
        }
        Platform::Linux => {
            let picked = gpu::render_gpu(gpus, prefs);
            let gpu = picked.map(|(g, _)| g);
            let (list, why) = match gpu.map(|g| (g.vendor, g.driver.as_deref())) {
                Some((GpuVendor::Nvidia, Some("nouveau"))) => ("vaapi", "nouveau: VA-API"),
                Some((GpuVendor::Nvidia, _)) => ("nvdec,vaapi", "NVIDIA: NVDEC, затем VA-API (nvidia-vaapi-driver)"),
                Some((GpuVendor::Amd, _)) => ("vaapi", "AMD: VA-API (Mesa)"),
                Some((GpuVendor::Intel, _)) => ("vaapi", "Intel: VA-API (iHD / i965)"),
                _ => ("vaapi,nvdec", "карта не определена: VA-API, затем NVDEC"),
            };
            plan.hwdec = list.into();
            plan.note = why.into();
            if let Some((g, reason)) = picked.filter(|_| gpus.len() > 1) {
                let how = match reason {
                    PickReason::Explicit => "ANILOT_GPU",
                    PickReason::NvOffload => "NVIDIA PRIME offload",
                    PickReason::DriPrime => "DRI_PRIME",
                    PickReason::Display => "карта с дисплеем",
                    PickReason::Fallback => "дисплей не определён, загрузочная/первая",
                };
                plan.note = format!("{why}; гибрид: {} ({how})", g.name);
            }
            // EGL — единственный путь, на котором mpv умеет импортировать кадры VA-API и NVDEC без копии.
            if session == DisplayServer::X11 {
                plan.gpu_api = Some("opengl");
                plan.gpu_context = Some("x11egl");
            }
            // Гибрид (iGPU + dGPU): декодировать там, где рисуется картинка (карта с дисплеем или выбранная через PRIME).
            if gpus.len() > 1 {
                if let Some(node) = gpu.and_then(|g| g.render_node.clone()) {
                    plan.vaapi_device = Some(node);
                }
            }
        }
    }
    plan.zero_copy = is_zero_copy(&plan.hwdec);
    plan
}

/// Значение `hwdec` для режима «Авто» на текущей машине.
pub fn auto_value(platform: Platform) -> String {
    select_with(platform, gpu::detect(), DisplayServer::from_env(), &GpuPrefs::from_env()).hwdec
}

/// Дополнительные опции инициализации, вытекающие из выбора (только для режима «Авто»).
pub fn init_extras(platform: Platform, mode: &HwDecodeMode) -> Vec<(&'static str, String)> {
    if !matches!(mode, HwDecodeMode::Auto) {
        return Vec::new();
    }
    let plan = select_with(platform, gpu::detect(), DisplayServer::from_env(), &GpuPrefs::from_env());
    let mut o = Vec::new();
    if let Some(api) = plan.gpu_api {
        o.push(("gpu-api", api.to_string()));
    }
    if let Some(ctx) = plan.gpu_context {
        o.push(("gpu-context", ctx.to_string()));
    }
    if let Some(dev) = plan.vaapi_device {
        o.push(("vaapi-device", dev.to_string_lossy().into_owned()));
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu(vendor: GpuVendor, primary: bool, driver: Option<&str>, node: Option<&str>) -> GpuInfo {
        GpuInfo {
            vendor,
            vendor_id: match vendor {
                GpuVendor::Nvidia => 0x10DE,
                GpuVendor::Amd => 0x1002,
                GpuVendor::Intel => 0x8086,
                _ => 0,
            },
            device_id: 1,
            name: vendor.name().into(),
            discrete: matches!(vendor, GpuVendor::Nvidia),
            primary,
            boot_vga: primary,
            display_connected: primary,
            pci_slot: None,
            driver: driver.map(Into::into),
            render_node: node.map(PathBuf::from),
        }
    }

    #[test]
    fn windows_is_d3d11va_for_every_vendor() {
        for v in [GpuVendor::Nvidia, GpuVendor::Amd, GpuVendor::Intel] {
            let p = select(Platform::Windows, &[gpu(v, true, None, None)], DisplayServer::None);
            assert_eq!(p.hwdec, "d3d11va");
            assert_eq!(p.gpu_context, Some("d3d11"));
            assert!(p.zero_copy);
        }
    }

    #[test]
    fn linux_vendor_matrix() {
        let amd = select(Platform::Linux, &[gpu(GpuVendor::Amd, true, Some("amdgpu"), None)], DisplayServer::Wayland);
        assert_eq!(amd.hwdec, "vaapi");
        assert_eq!(amd.gpu_context, None, "на Wayland вывод ведёт render API, а не gpu-context mpv");
        let intel = select(Platform::Linux, &[gpu(GpuVendor::Intel, true, Some("i915"), None)], DisplayServer::X11);
        assert_eq!((intel.hwdec.as_str(), intel.gpu_context), ("vaapi", Some("x11egl")));
        let nv = select(Platform::Linux, &[gpu(GpuVendor::Nvidia, true, Some("nvidia"), None)], DisplayServer::X11);
        assert_eq!(nv.hwdec, "nvdec,vaapi");
        let nouveau = select(Platform::Linux, &[gpu(GpuVendor::Nvidia, true, Some("nouveau"), None)], DisplayServer::X11);
        assert_eq!(nouveau.hwdec, "vaapi");
        let unknown = select(Platform::Linux, &[], DisplayServer::None);
        assert_eq!(unknown.hwdec, "vaapi,nvdec");
    }

    #[test]
    fn hybrid_decodes_on_the_primary_card() {
        let gpus = [
            gpu(GpuVendor::Nvidia, false, Some("nvidia"), Some("/dev/dri/renderD129")),
            gpu(GpuVendor::Intel, true, Some("i915"), Some("/dev/dri/renderD128")),
        ];
        let p = select(Platform::Linux, &gpus, DisplayServer::X11);
        assert_eq!(p.hwdec, "vaapi");
        assert_eq!(p.vaapi_device, Some(PathBuf::from("/dev/dri/renderD128")));
        // Одна карта — устройство не навязывается.
        let one = select(Platform::Linux, &gpus[1..], DisplayServer::X11);
        assert_eq!(one.vaapi_device, None);
    }

    #[test]
    fn macos_is_videotoolbox() {
        let p = select(Platform::MacOs, &[], DisplayServer::None);
        assert_eq!(p.hwdec, "videotoolbox");
        assert!(p.zero_copy);
    }

    #[test]
    fn copy_variants_are_not_zero_copy() {
        assert!(is_zero_copy("vaapi,nvdec"));
        assert!(!is_zero_copy("vaapi-copy"));
        assert!(!is_zero_copy("vaapi,nvdec-copy"));
        assert!(!is_zero_copy("no"));
    }

    #[test]
    fn display_server_detection() {
        assert_eq!(DisplayServer::from_vars(Some("wayland"), true, true), DisplayServer::Wayland);
        assert_eq!(DisplayServer::from_vars(Some("x11"), true, true), DisplayServer::X11);
        // Сессия X11 без DISPLAY, но с Wayland-сокетом: берём Wayland.
        assert_eq!(DisplayServer::from_vars(Some("x11"), true, false), DisplayServer::Wayland);
        assert_eq!(DisplayServer::from_vars(None, false, true), DisplayServer::X11);
        assert_eq!(DisplayServer::from_vars(None, false, false), DisplayServer::None);
    }

    #[test]
    fn prime_offload_decodes_on_the_nvidia_card_not_the_display_card() {
        let gpus = [
            gpu(GpuVendor::Intel, true, Some("i915"), Some("/dev/dri/renderD128")),
            gpu(GpuVendor::Nvidia, false, Some("nvidia"), Some("/dev/dri/renderD129")),
        ];
        let prefs = GpuPrefs { nv_offload: true, ..Default::default() };
        let p = select_with(Platform::Linux, &gpus, DisplayServer::X11, &prefs);
        assert_eq!(p.hwdec, "nvdec,vaapi");
        assert_eq!(p.vaapi_device, Some(PathBuf::from("/dev/dri/renderD129")));
        assert!(p.note.contains("NVIDIA PRIME offload"), "{}", p.note);
        // Без PRIME — прежнее поведение: карта с дисплеем.
        let d = select_with(Platform::Linux, &gpus, DisplayServer::X11, &GpuPrefs::default());
        assert_eq!((d.hwdec.as_str(), d.vaapi_device), ("vaapi", Some(PathBuf::from("/dev/dri/renderD128"))));
    }

    #[test]
    fn dri_prime_moves_vaapi_to_the_other_card() {
        let gpus = [
            gpu(GpuVendor::Intel, true, Some("i915"), Some("/dev/dri/renderD128")),
            gpu(GpuVendor::Amd, false, Some("amdgpu"), Some("/dev/dri/renderD129")),
        ];
        let prefs = GpuPrefs { dri_prime: Some("1".into()), ..Default::default() };
        let p = select_with(Platform::Linux, &gpus, DisplayServer::Wayland, &prefs);
        assert_eq!(p.hwdec, "vaapi");
        assert_eq!(p.vaapi_device, Some(PathBuf::from("/dev/dri/renderD129")));
    }
}
