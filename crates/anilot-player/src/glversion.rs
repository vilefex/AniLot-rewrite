//! Выбор и проверка версии OpenGL для контекстов EGL (чистые функции без FFI — проверяются тестами на любой ОС).
//!
//! Раньше контекст создавался с пустым списком атрибутов (`EGL_NONE`): версию и профиль выбирал драйвер, а плеер
//! никак не проверял, что libmpv получила то, что ей нужно (бывает контекст 2.1 или OpenGL ES). Теперь версия
//! запрашивается явно (`EGL_KHR_create_context`: core-профиль от новой к старой), а после `eglMakeCurrent` реальная
//! версия читается через `glGetString(GL_VERSION)` и сверяется с [`MIN_GL`].

use std::ffi::c_int;

/// Минимальная версия OpenGL, с которой render API libmpv работает без урезанных возможностей (FBO, VAO, GLSL 1.30).
pub const MIN_GL: (i32, i32) = (3, 0);

/// Версии core-профиля, которые пробуем по порядку (новая → старая). 3.3 есть у любого драйвера Mesa/NVIDIA,
/// умеющего аппаратное декодирование через EGL.
pub const CORE_CANDIDATES: [(i32, i32); 3] = [(4, 6), (4, 3), (3, 3)];

// Значения из `EGL_KHR_create_context` (совпадают с константами ядра EGL 1.5).
pub const EGL_CONTEXT_MAJOR_VERSION: c_int = 0x3098;
pub const EGL_CONTEXT_MINOR_VERSION: c_int = 0x30FB;
pub const EGL_CONTEXT_OPENGL_PROFILE_MASK: c_int = 0x30FD;
pub const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: c_int = 0x0000_0001;
pub const EGL_CONTEXT_OPENGL_COMPATIBILITY_PROFILE_BIT: c_int = 0x0000_0002;
pub const EGL_NONE: c_int = 0x3038;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Core,
    Compatibility,
}

/// Список атрибутов `eglCreateContext` для явной версии и профиля.
pub fn context_attribs(major: i32, minor: i32, profile: Profile) -> [c_int; 7] {
    let mask = match profile {
        Profile::Core => EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
        Profile::Compatibility => EGL_CONTEXT_OPENGL_COMPATIBILITY_PROFILE_BIT,
    };
    [EGL_CONTEXT_MAJOR_VERSION, major, EGL_CONTEXT_MINOR_VERSION, minor, EGL_CONTEXT_OPENGL_PROFILE_MASK, mask, EGL_NONE]
}

/// Что вернул `glGetString(GL_VERSION)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlVersion {
    pub major: i32,
    pub minor: i32,
    /// «OpenGL ES …»: путь рендеринга libmpv здесь не годится.
    pub es: bool,
}

/// Разбор строки `GL_VERSION`: `"4.6.0 NVIDIA 550.54"`, `"3.3 (Core Profile) Mesa 24.0"`, `"OpenGL ES 3.2 Mesa 24.0"`.
pub fn parse_gl_version(s: &str) -> Option<GlVersion> {
    let s = s.trim();
    let (es, rest) = match s.strip_prefix("OpenGL ES-CM ").or_else(|| s.strip_prefix("OpenGL ES ")) {
        Some(r) => (true, r),
        None => (false, s),
    };
    let token = rest.split_whitespace().next()?;
    let mut it = token.split('.');
    let major: i32 = it.next()?.parse().ok()?;
    let minor: i32 = it.next()?.parse().ok()?;
    Some(GlVersion { major, minor, es })
}

/// Подходит ли контекст: настольный OpenGL не ниже [`MIN_GL`].
pub fn is_supported(v: GlVersion) -> bool {
    !v.es && (v.major, v.minor) >= MIN_GL
}

/// Проверка версии по строке `GL_VERSION` с понятным сообщением об ошибке.
pub fn check(version_string: &str) -> Result<GlVersion, String> {
    let v = parse_gl_version(version_string).ok_or_else(|| format!("не удалось разобрать версию OpenGL: «{version_string}»"))?;
    if v.es {
        return Err(format!("получен OpenGL ES ({}.{}), нужен настольный OpenGL {}.{}+", v.major, v.minor, MIN_GL.0, MIN_GL.1));
    }
    if !is_supported(v) {
        return Err(format!("OpenGL {}.{} ниже требуемого {}.{}", v.major, v.minor, MIN_GL.0, MIN_GL.1));
    }
    Ok(v)
}

/// Есть ли расширение в списке `eglQueryString(EGL_EXTENSIONS)` (сравнение по слову, не по подстроке).
pub fn has_extension(list: &str, name: &str) -> bool {
    list.split_whitespace().any(|e| e == name)
}

/// `eglQueryString(EGL_VERSION)` → `(1, 5)`. Строка вида `"1.5 Mesa 24.0"`.
pub fn parse_egl_version(s: &str) -> Option<(i32, i32)> {
    let token = s.split_whitespace().next()?;
    let (a, b) = token.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// Можно ли задавать версию/профиль контекста: EGL 1.5 или расширение `EGL_KHR_create_context`.
pub fn can_request_version(egl_version: Option<(i32, i32)>, extensions: &str) -> bool {
    egl_version.is_some_and(|v| v >= (1, 5)) || has_extension(extensions, "EGL_KHR_create_context")
}

/// Одна попытка создания контекста; `DriverDefault` — «без атрибутов», решает драйвер (последний шанс, версия потом
/// всё равно проверяется).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Versioned(i32, i32, Profile),
    DriverDefault,
}

impl Attempt {
    pub fn describe(&self) -> String {
        match self {
            Attempt::Versioned(a, b, Profile::Core) => format!("{a}.{b} core"),
            Attempt::Versioned(a, b, Profile::Compatibility) => format!("{a}.{b} compatibility"),
            Attempt::DriverDefault => "по умолчанию".into(),
        }
    }
}

/// План попыток: core 4.6 → 4.3 → 3.3, затем compatibility 3.3 и 3.0, в конце — выбор драйвера. Без поддержки
/// запроса версии (старый EGL) остаётся только выбор драйвера.
pub fn plan(can_request: bool) -> Vec<Attempt> {
    if !can_request {
        return vec![Attempt::DriverDefault];
    }
    let mut v: Vec<Attempt> = CORE_CANDIDATES.iter().map(|&(a, b)| Attempt::Versioned(a, b, Profile::Core)).collect();
    v.push(Attempt::Versioned(3, 3, Profile::Compatibility));
    v.push(Attempt::Versioned(3, 0, Profile::Compatibility));
    v.push(Attempt::DriverDefault);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_driver_strings() {
        assert_eq!(parse_gl_version("4.6.0 NVIDIA 550.54.14"), Some(GlVersion { major: 4, minor: 6, es: false }));
        assert_eq!(parse_gl_version("3.3 (Core Profile) Mesa 24.0.5"), Some(GlVersion { major: 3, minor: 3, es: false }));
        assert_eq!(parse_gl_version("OpenGL ES 3.2 Mesa 24.0.5"), Some(GlVersion { major: 3, minor: 2, es: true }));
        assert_eq!(parse_gl_version("OpenGL ES-CM 1.1"), Some(GlVersion { major: 1, minor: 1, es: true }));
        assert_eq!(parse_gl_version("2.1 Mesa 20.0"), Some(GlVersion { major: 2, minor: 1, es: false }));
        assert_eq!(parse_gl_version(""), None);
        assert_eq!(parse_gl_version("garbage"), None);
    }

    #[test]
    fn version_gate() {
        assert!(check("4.6.0 NVIDIA 550").is_ok());
        assert!(check("3.0 Mesa").is_ok());
        assert!(check("2.1 Mesa").unwrap_err().contains("ниже"));
        assert!(check("OpenGL ES 3.2").unwrap_err().contains("ES"));
        assert!(check("???").is_err());
    }

    #[test]
    fn attribs_are_explicit_and_terminated() {
        let a = context_attribs(3, 3, Profile::Core);
        assert_eq!(a, [0x3098, 3, 0x30FB, 3, 0x30FD, 1, EGL_NONE]);
        let b = context_attribs(4, 6, Profile::Compatibility);
        assert_eq!(b[5], 2);
        assert_eq!(*b.last().unwrap(), EGL_NONE);
    }

    #[test]
    fn extension_matching_is_by_word() {
        let list = "EGL_KHR_create_context_no_error EGL_EXT_platform_wayland";
        assert!(!has_extension(list, "EGL_KHR_create_context"));
        assert!(has_extension(list, "EGL_EXT_platform_wayland"));
        assert!(can_request_version(Some((1, 5)), ""));
        assert!(can_request_version(Some((1, 4)), "EGL_KHR_create_context"));
        assert!(!can_request_version(Some((1, 4)), list));
        assert!(!can_request_version(None, ""));
        assert_eq!(parse_egl_version("1.5 Mesa 24.0.5"), Some((1, 5)));
    }

    #[test]
    fn plan_goes_from_new_to_old_and_ends_with_driver_choice() {
        let p = plan(true);
        assert_eq!(p.first(), Some(&Attempt::Versioned(4, 6, Profile::Core)));
        assert_eq!(p.last(), Some(&Attempt::DriverDefault));
        assert!(p.contains(&Attempt::Versioned(3, 3, Profile::Compatibility)));
        assert_eq!(plan(false), vec![Attempt::DriverDefault]);
    }
}
