//! Пользовательские GLSL-шейдеры mpv (`glsl-shaders`) и профили Anime4K.
//!
//! Файлы Anime4K (MIT, bloc97) в репозиторий не вкладываются: `scripts/fetch-anime4k.sh` скачивает
//! зафиксированный релиз v4.0.1, проверяет SHA-256 и кладёт `*.glsl` в каталог ресурсов приложения.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShaderWeight {
    /// Модели S/M — подходят и для мобильных GPU.
    Light,
    /// Модели L.
    Medium,
    /// VL/UL — только для мощных дискретных и интегрированных GPU.
    Heavy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShaderProfile {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Имена файлов (для встроенных) или абсолютные пути (для пользовательских) в порядке применения.
    pub files: Vec<String>,
    pub weight: ShaderWeight,
    pub builtin: bool,
}

/// GPU-бэкенд, на котором работает видеовыход mpv.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuBackend {
    OpenGl,
    OpenGlEs,
    D3d11,
    Vulkan,
    /// Vulkan поверх MoltenVK (macOS/iOS).
    MoltenVk,
    /// Бэкенд не определён (видеовыход ещё не создан или `gpu-api` незнаком). Это «не проверено», а не «поддерживается»:
    /// `ShaderProfile::compat` возвращает для него `Compat::Unverified`.
    Unknown,
}

impl GpuBackend {
    /// Определяет бэкенд по `gpu-api` / `gpu-context` mpv и платформе.
    pub fn detect(gpu_api: &str, gpu_context: &str) -> GpuBackend {
        let ctx = gpu_context.to_ascii_lowercase();
        match gpu_api.to_ascii_lowercase().as_str() {
            "d3d11" => GpuBackend::D3d11,
            "vulkan" if ctx.contains("moltenvk") || ctx.contains("macvk") => GpuBackend::MoltenVk,
            "vulkan" => GpuBackend::Vulkan,
            "opengl"
                if ctx.contains("android")
                    || (ctx.contains("egl") && cfg!(target_os = "android")) =>
            {
                GpuBackend::OpenGlEs
            }
            "opengl" => GpuBackend::OpenGl,
            _ => GpuBackend::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Compat {
    /// Ожидается, что работает: бэкенд определён, и таблица совместимости не содержит ограничений.
    /// Это **логическая таблица**, а не результат запуска на конкретном GPU.
    Supported,
    /// Работает, но на слабом GPU возможны пропуски кадров.
    Heavy(String),
    Unsupported(String),
    /// GPU-бэкенд не определён (видеовыход ещё не создан или `gpu-api` неизвестен): совместимость не проверена.
    /// Интерфейс не должен показывать профиль как «проверенный».
    Unverified(String),
}

impl ShaderProfile {
    /// Таблица совместимости «профиль × GPU-бэкенд».
    ///
    /// Anime4K — обычные `//!HOOK`-шейдеры: поддерживаются `vo=gpu` и `vo=gpu-next` на OpenGL, D3D11 и Vulkan.
    /// Тяжёлые модели (VL/UL) на мобильных GPU (OpenGL ES, MoltenVK) — только как «может тормозить».
    pub fn compat(&self, backend: GpuBackend) -> Compat {
        match (self.weight, backend) {
            // Неизвестный бэкенд — это «не проверено», а не «поддерживается»: ветка стоит первой и перекрывает любые веса.
            (_, GpuBackend::Unknown) => Compat::Unverified(
                "GPU-бэкенд не определён — совместимость профиля не проверена".into(),
            ),
            (ShaderWeight::Heavy, GpuBackend::OpenGlEs) => Compat::Heavy(
                "модели VL/UL рассчитаны на мощные GPU; на телефоне выберите профиль «Fast»".into(),
            ),
            (ShaderWeight::Heavy, GpuBackend::MoltenVk) => {
                Compat::Heavy("модели VL/UL тяжёлые для мобильного GPU".into())
            }
            (ShaderWeight::Medium, GpuBackend::OpenGlEs) => {
                Compat::Heavy("модели L на мобильном GPU могут быть медленными".into())
            }
            // Остальные сочетания «ожидаются рабочими» по таблице, без замеров на устройстве.
            (ShaderWeight::Light | ShaderWeight::Medium | ShaderWeight::Heavy, _) => {
                Compat::Supported
            }
        }
    }
}

fn p(id: &str, name: &str, desc: &str, weight: ShaderWeight, files: &[&str]) -> ShaderProfile {
    ShaderProfile {
        id: id.into(),
        name: name.into(),
        description: desc.into(),
        files: files.iter().map(|f| format!("{f}.glsl")).collect(),
        weight,
        builtin: true,
    }
}

/// Готовые профили Anime4K — цепочки из `GLSL_Instructions.md` релиза v4.0.1.
pub fn builtin_profiles() -> Vec<ShaderProfile> {
    use ShaderWeight::*;
    const CL: &str = "Anime4K_Clamp_Highlights";
    const D2: &str = "Anime4K_AutoDownscalePre_x2";
    const D4: &str = "Anime4K_AutoDownscalePre_x4";
    vec![
        p(
            "anime4k-a-fast",
            "Anime4K · Mode A (Fast)",
            "Восстановление → апскейл. Для 720p с лёгкими артефактами сжатия",
            Light,
            &[
                CL,
                "Anime4K_Restore_CNN_M",
                "Anime4K_Upscale_CNN_x2_M",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_S",
            ],
        ),
        p(
            "anime4k-b-fast",
            "Anime4K · Mode B (Fast)",
            "Мягкое восстановление → апскейл. Для 720p/480p",
            Light,
            &[
                CL,
                "Anime4K_Restore_CNN_Soft_M",
                "Anime4K_Upscale_CNN_x2_M",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_S",
            ],
        ),
        p(
            "anime4k-c-fast",
            "Anime4K · Mode C (Fast)",
            "Апскейл с шумоподавлением. Для 1080p и источников без артефактов",
            Light,
            &[
                CL,
                "Anime4K_Upscale_Denoise_CNN_x2_M",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_S",
            ],
        ),
        p(
            "anime4k-a-hq",
            "Anime4K · Mode A (HQ)",
            "Максимальное качество восстановления; нужен мощный GPU",
            Heavy,
            &[
                CL,
                "Anime4K_Restore_CNN_VL",
                "Anime4K_Upscale_CNN_x2_VL",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_M",
            ],
        ),
        p(
            "anime4k-b-hq",
            "Anime4K · Mode B (HQ)",
            "Мягкое восстановление, максимальное качество; нужен мощный GPU",
            Heavy,
            &[
                CL,
                "Anime4K_Restore_CNN_Soft_VL",
                "Anime4K_Upscale_CNN_x2_VL",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_M",
            ],
        ),
        p(
            "anime4k-c-hq",
            "Anime4K · Mode C (HQ)",
            "Апскейл с шумоподавлением, максимальное качество; нужен мощный GPU",
            Heavy,
            &[
                CL,
                "Anime4K_Upscale_Denoise_CNN_x2_VL",
                D2,
                D4,
                "Anime4K_Upscale_CNN_x2_M",
            ],
        ),
    ]
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShaderIssue {
    Missing(String),
    NotGlsl(String),
    /// Нет директивы `//!HOOK` — mpv не применит такой файл как пользовательский шейдер.
    NotMpvShader(String),
    TooLarge(String),
    Unreadable(String, String),
}

impl std::fmt::Display for ShaderIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ShaderIssue::Missing(p) => write!(f, "Файл шейдера не найден: {p}"),
            ShaderIssue::NotGlsl(p) => write!(f, "Ожидался файл .glsl/.hook: {p}"),
            ShaderIssue::NotMpvShader(p) => write!(
                f,
                "Файл не содержит //!HOOK и не является шейдером mpv: {p}"
            ),
            ShaderIssue::TooLarge(p) => write!(f, "Файл шейдера слишком большой (> 4 МБ): {p}"),
            ShaderIssue::Unreadable(p, e) => write!(f, "Не удалось прочитать шейдер {p}: {e}"),
        }
    }
}

const MAX_SHADER_BYTES: u64 = 4 * 1024 * 1024;

/// Проверяет один файл шейдера (существование, расширение, размер, `//!HOOK`).
/// Читает файл целиком — вызывайте не из потока интерфейса (контроллер делает это в потоке команд).
pub fn validate_file(path: &Path) -> Result<(), ShaderIssue> {
    let shown = path.display().to_string();
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "glsl" && ext != "hook" && ext != "frag" {
        return Err(ShaderIssue::NotGlsl(shown));
    }
    let meta = std::fs::metadata(path).map_err(|_| ShaderIssue::Missing(shown.clone()))?;
    if !meta.is_file() {
        return Err(ShaderIssue::Missing(shown));
    }
    if meta.len() > MAX_SHADER_BYTES {
        return Err(ShaderIssue::TooLarge(shown));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| ShaderIssue::Unreadable(shown.clone(), e.to_string()))?;
    if !text.lines().any(|l| l.trim_start().starts_with("//!HOOK")) {
        return Err(ShaderIssue::NotMpvShader(shown));
    }
    Ok(())
}

/// Разворачивает профиль в абсолютные пути и проверяет каждый файл.
/// Возвращает пути рабочих файлов и список проблем (несовместимые файлы пропускаются, остальные применяются).
pub fn resolve_profile(
    profile: &ShaderProfile,
    shader_dir: &Path,
) -> (Vec<PathBuf>, Vec<ShaderIssue>) {
    resolve_files(&profile.files, shader_dir)
}

pub fn resolve_files(files: &[String], shader_dir: &Path) -> (Vec<PathBuf>, Vec<ShaderIssue>) {
    let mut ok = Vec::new();
    let mut issues = Vec::new();
    for f in files {
        let path = {
            let candidate = PathBuf::from(f);
            if candidate.is_absolute() {
                candidate
            } else {
                shader_dir.join(f)
            }
        };
        match validate_file(&path) {
            Ok(()) => ok.push(path),
            Err(i) => issues.push(i),
        }
    }
    (ok, issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_are_consistent() {
        let profiles = builtin_profiles();
        assert_eq!(profiles.len(), 6);
        for p in &profiles {
            assert!(
                p.files
                    .iter()
                    .all(|f| f.starts_with("Anime4K_") && f.ends_with(".glsl")),
                "{}",
                p.id
            );
            assert!(p.files[0] == "Anime4K_Clamp_Highlights.glsl");
        }
        let ids: std::collections::HashSet<_> = profiles.iter().map(|p| &p.id).collect();
        assert_eq!(ids.len(), profiles.len());
    }

    #[test]
    fn compat_table() {
        let fast = &builtin_profiles()[0];
        let hq = &builtin_profiles()[3];
        assert_eq!(fast.compat(GpuBackend::OpenGlEs), Compat::Supported);
        assert!(matches!(hq.compat(GpuBackend::OpenGlEs), Compat::Heavy(_)));
        assert_eq!(hq.compat(GpuBackend::D3d11), Compat::Supported);
        assert_eq!(GpuBackend::detect("d3d11", "d3d11"), GpuBackend::D3d11);
        assert_eq!(
            GpuBackend::detect("vulkan", "moltenvk"),
            GpuBackend::MoltenVk
        );
        assert_eq!(
            GpuBackend::detect("opengl", "android"),
            GpuBackend::OpenGlEs
        );
    }

    #[test]
    fn unknown_gpu_is_unverified_not_supported() {
        for p in builtin_profiles() {
            assert!(
                matches!(p.compat(GpuBackend::Unknown), Compat::Unverified(_)),
                "{}",
                p.id
            );
        }
        assert_eq!(GpuBackend::detect("", ""), GpuBackend::Unknown);
        assert_eq!(
            GpuBackend::detect("something-new", "x"),
            GpuBackend::Unknown
        );
    }

    /// Цепочки сверены с `GLSL_Instructions.md` релиза Anime4K v4.0.1 (раздел Mode A/B/C, Fast и HQ).
    #[test]
    fn anime4k_chains_match_release_v4_0_1() {
        let want: [(&str, &[&str]); 6] = [
            (
                "anime4k-a-fast",
                &[
                    "Clamp_Highlights",
                    "Restore_CNN_M",
                    "Upscale_CNN_x2_M",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_S",
                ],
            ),
            (
                "anime4k-b-fast",
                &[
                    "Clamp_Highlights",
                    "Restore_CNN_Soft_M",
                    "Upscale_CNN_x2_M",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_S",
                ],
            ),
            (
                "anime4k-c-fast",
                &[
                    "Clamp_Highlights",
                    "Upscale_Denoise_CNN_x2_M",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_S",
                ],
            ),
            (
                "anime4k-a-hq",
                &[
                    "Clamp_Highlights",
                    "Restore_CNN_VL",
                    "Upscale_CNN_x2_VL",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_M",
                ],
            ),
            (
                "anime4k-b-hq",
                &[
                    "Clamp_Highlights",
                    "Restore_CNN_Soft_VL",
                    "Upscale_CNN_x2_VL",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_M",
                ],
            ),
            (
                "anime4k-c-hq",
                &[
                    "Clamp_Highlights",
                    "Upscale_Denoise_CNN_x2_VL",
                    "AutoDownscalePre_x2",
                    "AutoDownscalePre_x4",
                    "Upscale_CNN_x2_M",
                ],
            ),
        ];
        let profiles = builtin_profiles();
        for (id, chain) in want {
            let p = profiles
                .iter()
                .find(|p| p.id == id)
                .unwrap_or_else(|| panic!("нет профиля {id}"));
            let expected: Vec<String> = chain.iter().map(|f| format!("Anime4K_{f}.glsl")).collect();
            assert_eq!(p.files, expected, "{id}");
        }
    }

    /// Список файлов, которые обязан скачать `scripts/build-mpv/fetch-anime4k.sh`, получается из профилей.
    #[test]
    fn all_profile_files_are_listed_for_fetch_script() {
        let mut files: Vec<String> = builtin_profiles()
            .into_iter()
            .flat_map(|p| p.files)
            .collect();
        files.sort();
        files.dedup();
        let script = include_str!("../../../scripts/build-mpv/fetch-anime4k.sh");
        for f in &files {
            let stem = f.trim_end_matches(".glsl");
            assert!(
                script.contains(stem),
                "fetch-anime4k.sh не проверяет файл {f}"
            );
        }
        assert_eq!(files.len(), 12);
    }

    /// Таблица совместимости полна и без дублей: для каждого профиля и бэкенда есть ровно один ответ, а `Unknown` не бывает «поддерживается».
    #[test]
    fn compat_table_is_total_and_honest() {
        let backends = [
            GpuBackend::OpenGl,
            GpuBackend::OpenGlEs,
            GpuBackend::D3d11,
            GpuBackend::Vulkan,
            GpuBackend::MoltenVk,
            GpuBackend::Unknown,
        ];
        for p in builtin_profiles() {
            for b in backends {
                let c = p.compat(b);
                match b {
                    GpuBackend::Unknown => {
                        assert!(matches!(c, Compat::Unverified(_)), "{} / {b:?}", p.id)
                    }
                    GpuBackend::OpenGlEs | GpuBackend::MoltenVk
                        if p.weight == ShaderWeight::Heavy =>
                    {
                        assert!(matches!(c, Compat::Heavy(_)), "{} / {b:?}", p.id)
                    }
                    GpuBackend::OpenGlEs if p.weight == ShaderWeight::Medium => {
                        assert!(matches!(c, Compat::Heavy(_)))
                    }
                    _ => assert_eq!(c, Compat::Supported, "{} / {b:?}", p.id),
                }
            }
        }
    }

    #[test]
    fn missing_and_wrong_files() {
        assert!(matches!(
            validate_file(Path::new("/nonexistent/a.glsl")),
            Err(ShaderIssue::Missing(_))
        ));
        assert!(matches!(
            validate_file(Path::new("/etc/passwd")),
            Err(ShaderIssue::NotGlsl(_))
        ));
    }
}
