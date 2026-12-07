//! Абстракция над `mpv_handle`. Реальная реализация — [`crate::libmpv::LibMpv`];
//! в тестах используется программная [`crate::fake::FakeMpv`], поэтому вся логика плеера
//! (состояние, очередь команд, события) проверяется без видеокарты и без libmpv.

use crate::error::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropKind {
    Flag,
    Int,
    Double,
    Str,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropValue {
    /// Свойство недоступно (например, `aid` при отсутствии аудио).
    None,
    Flag(bool),
    Int(i64),
    Double(f64),
    Str(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    Eof,
    Stop,
    Quit,
    Error,
    Redirect,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RawEvent {
    /// Таймаут `mpv_wait_event` или событие, которое нам не нужно.
    None,
    Shutdown,
    StartFile,
    FileLoaded,
    VideoReconfig,
    AudioReconfig,
    Seek,
    PlaybackRestart,
    EndFile {
        reason: EndReason,
        error: Option<String>,
    },
    Property {
        name: String,
        value: PropValue,
    },
    Log {
        level: String,
        prefix: String,
        text: String,
    },
}

/// Бит «есть новый видеокадр» в значении `mpv_render_context_update` (`MPV_RENDER_UPDATE_FRAME`).
pub const RENDER_UPDATE_FRAME: u64 = 1;

/// Программный видеовыход libmpv (render API `sw`): кадры рисуются в память, а не в окно.
/// Используется только потоком `anilot-mpv-video`; при уничтожении освобождает `mpv_render_context`.
pub trait SwRenderer: Send {
    /// `mpv_render_context_update`: флаги обновления ([`RENDER_UPDATE_FRAME`]). Вызывать после каждого сигнала.
    fn update(&self) -> u64;
    /// Рисует текущий кадр в буфер BGRA (`w * h * 4` байт, строка = `w * 4`). Ошибка — кадра ещё нет.
    fn render(&mut self, w: u32, h: u32, buf: &mut [u8]) -> Result<()>;
}

/// Потокобезопасный доступ к одному экземпляру mpv.
///
/// Контракт повторяет libmpv: `wait_event` вызывается только из одного потока (поток событий),
/// остальные методы — из любых потоков. `shutdown` вызывают после остановки потока событий.
pub trait MpvBackend: Send + Sync {
    /// Опция до `initialize` (после — то же, что свойство).
    fn set_option(&self, name: &str, value: &str) -> Result<()>;
    /// Целочисленная опция (`wid`).
    fn set_option_i64(&self, name: &str, value: i64) -> Result<()>;
    fn initialize(&self) -> Result<()>;
    fn set_property(&self, name: &str, value: &str) -> Result<()>;
    /// Список строк без экранирования (`http-header-fields`, `sub-files`): через `mpv_node`.
    fn set_property_list(&self, name: &str, values: &[String]) -> Result<()>;
    fn get_property(&self, name: &str) -> Result<Option<String>>;
    /// Строгое чтение: `Ok(None)` — только если mpv **явно** ответил «свойство недоступно»
    /// (`MPV_ERROR_PROPERTY_UNAVAILABLE`, например `current-vo`, когда видеовыхода нет). Любая другая ошибка
    /// (неизвестное свойство, сбой формата, неинициализированный mpv) — `Err`: она не может считаться подтверждением.
    /// Нужен подтверждению отпускания видеовыхода; по умолчанию совпадает с `get_property`.
    fn get_property_strict(&self, name: &str) -> Result<Option<String>> {
        self.get_property(name)
    }
    fn command(&self, args: &[&str]) -> Result<()>;
    /// Создаёт программный видеовыход (после `initialize`, при `vo=libmpv`). `wake` вызывается из потоков
    /// libmpv при появлении нового кадра и **не должна** обращаться к mpv.
    fn create_sw_renderer(
        &self,
        _wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn SwRenderer>> {
        Err(crate::error::PlayerError::InvalidArgument(
            "этот бэкенд не поддерживает программный видеовыход".into(),
        ))
    }
    /// Создаёт GPU-видеовыход: libmpv рисует через OpenGL во внеэкранный буфер, кадр читается в память (поддерживает
    /// GLSL-шейдеры). **Вызывать из потока отрисовки**: внутри создаётся контекст OpenGL, привязанный к вызывающему потоку,
    /// и все дальнейшие вызовы рендерера должны идти из него же. Ошибка — GPU/драйвер недоступны, остаётся программный путь.
    fn create_gl_renderer(
        &self,
        _wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn SwRenderer>> {
        Err(crate::error::PlayerError::InvalidArgument(
            "этот бэкенд не поддерживает OpenGL-видеовыход".into(),
        ))
    }
    /// Создаёт видеовыход «в приёмник на GPU» ([`crate::plane::GlSink`]): libmpv рисует через OpenGL прямо в цель
    /// приёмника (текстура IOSurface, окно Wayland), кадр **не читается в память**. Как и [`MpvBackend::create_gl_renderer`],
    /// вызывается из потока отрисовки — в нём остаётся текущий контекст приёмника.
    fn create_plane_renderer(
        &self,
        _sink: Box<dyn crate::plane::GlSink>,
        _wake: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Box<dyn crate::plane::PlaneRenderer>> {
        Err(crate::error::PlayerError::InvalidArgument(
            "этот бэкенд не поддерживает вывод render API в приёмник GPU".into(),
        ))
    }
    fn observe(&self, id: u64, name: &str, kind: PropKind) -> Result<()>;
    fn request_log_messages(&self, min_level: &str) -> Result<()>;
    fn wait_event(&self, timeout_secs: f64) -> RawEvent;
    /// Будит `wait_event`.
    fn wakeup(&self);
    /// `mpv_terminate_destroy`. Повторные вызовы безопасны.
    fn shutdown(&self);
}
