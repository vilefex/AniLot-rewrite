//! Программный `MpvBackend` для тестов: имитирует протокол mpv (команды → свойства → события),
//! чтобы проверять `PlayerController` без libmpv, GPU и звука.

use crate::backend::*;
use crate::error::{PlayerError, Result};
use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
struct State {
    /// OpenGL-рендерер «доступен» (по умолчанию нет — как машина без GPU/драйвера).
    gl_available: bool,
    options: HashMap<String, String>,
    props: HashMap<String, String>,
    lists: HashMap<String, Vec<String>>,
    commands: Vec<Vec<String>>,
    events: VecDeque<RawEvent>,
    observed: Vec<String>,
    initialized: bool,
    closed: bool,
    loadfile_error: Option<String>,
    no_back_step: bool,
    fail_commands: Vec<String>,
    /// Имитация «видеовыход ещё не отпустил поверхность»: `vo=null` / `vid=no` применяются только после `complete_vo_release`.
    vo_stuck: bool,
    fail_props: Vec<String>,
    pending_vo: Option<Option<String>>,
    /// `get_property_strict(name)` возвращает ошибку (не «недоступно»): сбой чтения не должен считаться подтверждением.
    strict_read_errors: Vec<String>,
}

#[derive(Default)]
pub struct FakeMpv {
    st: Mutex<State>,
    cv: Condvar,
}

impl FakeMpv {
    pub fn new() -> Self {
        Self::default()
    }

    /// Включает OpenGL-рендерер ([`MpvBackend::create_gl_renderer`]); без этого создание GPU-видеовыхода отказывает.
    pub fn set_gl_available(&self, on: bool) {
        self.st.lock().unwrap().gl_available = on;
    }

    pub fn push(&self, ev: RawEvent) {
        self.st.lock().unwrap().events.push_back(ev);
        self.cv.notify_all();
    }

    pub fn prop_event(&self, name: &str, value: PropValue) {
        self.push(RawEvent::Property {
            name: name.into(),
            value,
        });
    }

    pub fn commands(&self) -> Vec<Vec<String>> {
        self.st.lock().unwrap().commands.clone()
    }

    pub fn prop(&self, name: &str) -> Option<String> {
        self.st.lock().unwrap().props.get(name).cloned()
    }

    pub fn list(&self, name: &str) -> Option<Vec<String>> {
        self.st.lock().unwrap().lists.get(name).cloned()
    }

    pub fn option(&self, name: &str) -> Option<String> {
        self.st.lock().unwrap().options.get(name).cloned()
    }

    pub fn is_closed(&self) -> bool {
        self.st.lock().unwrap().closed
    }

    pub fn observed(&self) -> Vec<String> {
        self.st.lock().unwrap().observed.clone()
    }

    pub fn fail_loadfile(&self, msg: &str) {
        self.st.lock().unwrap().loadfile_error = Some(msg.into());
    }

    pub fn disable_back_step(&self) {
        self.st.lock().unwrap().no_back_step = true;
    }

    pub fn fail_command(&self, name: &str) {
        self.st.lock().unwrap().fail_commands.push(name.into());
    }

    /// Задаёт `track-list` и посылает событие `track-list/count`.
    /// Элемент: (тип, id, язык, название, выбрана).
    pub fn set_tracks(&self, tracks: &[(&str, i64, &str, &str, bool)]) {
        {
            let mut st = self.st.lock().unwrap();
            st.props
                .insert("track-list/count".into(), tracks.len().to_string());
            for (i, (kind, id, lang, title, sel)) in tracks.iter().enumerate() {
                let set = |st: &mut State, f: &str, v: &str| {
                    st.props
                        .insert(format!("track-list/{i}/{f}"), v.to_string());
                };
                set(&mut st, "type", kind);
                set(&mut st, "id", &id.to_string());
                set(&mut st, "lang", lang);
                set(&mut st, "title", title);
                set(&mut st, "codec", if *kind == "sub" { "ass" } else { "aac" });
                set(&mut st, "selected", if *sel { "yes" } else { "no" });
            }
        }
        self.prop_event("track-list/count", PropValue::Int(tracks.len() as i64));
    }

    /// `set_property(name, …)` будет возвращать ошибку (проверка отката при сбое подключения поверхности).
    pub fn fail_property(&self, name: &str) {
        self.st.lock().unwrap().fail_props.push(name.into());
    }

    /// Пока `true`, смена видеовыхода (`vo`, `vid`) не применяется — как медленное завершение VO в настоящем mpv.
    pub fn hold_vo_release(&self, hold: bool) {
        self.st.lock().unwrap().vo_stuck = hold;
    }

    /// Завершает отложенную смену видеовыхода и шлёт `video-reconfig`.
    pub fn complete_vo_release(&self) {
        let mut st = self.st.lock().unwrap();
        st.vo_stuck = false;
        if let Some(v) = st.pending_vo.take() {
            match v {
                Some(vo) => st.props.insert("current-vo".into(), vo),
                None => st.props.remove("current-vo"),
            };
            st.events.push_back(RawEvent::VideoReconfig);
            self.cv.notify_all();
        }
    }

    /// Чтение свойства в строгом режиме завершается ошибкой (а не «свойство недоступно»).
    pub fn fail_strict_read(&self, name: &str) {
        self.st.lock().unwrap().strict_read_errors.push(name.into());
    }

    pub fn set_prop(&self, name: &str, value: &str) {
        self.st
            .lock()
            .unwrap()
            .props
            .insert(name.into(), value.into());
    }

    /// Имитация загрузки файла: свойства + `start-file`/`file-loaded`.
    pub fn finish_loading(&self, duration: f64) {
        {
            let mut st = self.st.lock().unwrap();
            st.props.insert("video-params/w".into(), "1920".into());
            st.props.insert("video-params/h".into(), "1080".into());
            st.props.insert("container-fps".into(), "23.976".into());
            st.props.insert("current-vo".into(), "gpu-next".into());
            st.props.insert("gpu-api".into(), "vulkan".into());
        }
        self.push(RawEvent::StartFile);
        self.prop_event("duration", PropValue::Double(duration));
        self.push(RawEvent::FileLoaded);
        self.prop_event("pause", PropValue::Flag(false));
        self.prop_event("hwdec-current", PropValue::Str("d3d11va".into()));
    }
}

/// Программный видеовыход для тестов: первый `update` сообщает о новом кадре, `render` рисует сплошной цвет
/// с «мусором» в четвёртом байте (как `bgr0` настоящей libmpv).
struct FakeSw {
    pending: std::sync::atomic::AtomicBool,
}

impl SwRenderer for FakeSw {
    fn update(&self) -> u64 {
        if self.pending.swap(false, std::sync::atomic::Ordering::AcqRel) {
            RENDER_UPDATE_FRAME
        } else {
            0
        }
    }
    fn render(&mut self, w: u32, h: u32, buf: &mut [u8]) -> Result<()> {
        if buf.len() < (w * h * 4) as usize {
            return Err(PlayerError::InvalidArgument("маленький буфер".into()));
        }
        for px in buf.chunks_exact_mut(4) {
            px.copy_from_slice(&[10, 20, 30, 0x7F]);
        }
        Ok(())
    }
}

impl MpvBackend for FakeMpv {
    fn create_gl_renderer(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn SwRenderer>> {
        if !self.st.lock().unwrap().gl_available {
            return Err(PlayerError::Mpv("OpenGL: нет контекста (тест)".into()));
        }
        wake();
        Ok(Box::new(FakeSw { pending: std::sync::atomic::AtomicBool::new(true) }))
    }
    fn create_sw_renderer(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Result<Box<dyn SwRenderer>> {
        wake();
        Ok(Box::new(FakeSw { pending: std::sync::atomic::AtomicBool::new(true) }))
    }
    fn set_option(&self, name: &str, value: &str) -> Result<()> {
        self.st
            .lock()
            .unwrap()
            .options
            .insert(name.into(), value.into());
        Ok(())
    }
    fn set_option_i64(&self, name: &str, value: i64) -> Result<()> {
        self.set_option(name, &value.to_string())
    }
    fn initialize(&self) -> Result<()> {
        self.st.lock().unwrap().initialized = true;
        Ok(())
    }
    fn set_property(&self, name: &str, value: &str) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        if st.closed {
            return Err(PlayerError::Closed);
        }
        if st.fail_props.iter().any(|p| p == name) {
            return Err(PlayerError::Mpv(format!("property {name} rejected")));
        }
        st.props.insert(name.into(), value.into());
        // Видеовыход: `vo=null` / `vid=no` → `current-vo` пуст или `null`; `vo=gpu` / `vid=auto` → активный VO.
        let vo_change = match (name, value) {
            ("vo", "null") => Some(Some("null".to_string())),
            ("vo", v) => Some(Some(v.to_string())),
            ("vid", "no") => Some(None),
            ("vid", "auto") => Some(Some("gpu-next".to_string())),
            _ => None,
        };
        if let Some(change) = vo_change {
            if st.vo_stuck {
                st.pending_vo = Some(change);
            } else {
                match change {
                    Some(vo) => st.props.insert("current-vo".into(), vo),
                    None => st.props.remove("current-vo"),
                };
                st.events.push_back(RawEvent::VideoReconfig);
                self.cv.notify_all();
            }
        }
        let ev = match name {
            "pause" => Some(PropValue::Flag(value == "yes")),
            "mute" => Some(PropValue::Flag(value == "yes")),
            "speed" | "volume" | "audio-delay" | "sub-delay" => {
                value.parse::<f64>().ok().map(PropValue::Double)
            }
            "aid" | "sid" | "vid" => Some(
                value
                    .parse::<i64>()
                    .map(PropValue::Int)
                    .unwrap_or(PropValue::None),
            ),
            _ => None,
        };
        if let Some(v) = ev {
            st.events.push_back(RawEvent::Property {
                name: name.into(),
                value: v,
            });
            self.cv.notify_all();
        }
        Ok(())
    }
    fn set_property_list(&self, name: &str, values: &[String]) -> Result<()> {
        self.st
            .lock()
            .unwrap()
            .lists
            .insert(name.into(), values.to_vec());
        Ok(())
    }
    fn get_property(&self, name: &str) -> Result<Option<String>> {
        Ok(self.st.lock().unwrap().props.get(name).cloned())
    }
    fn get_property_strict(&self, name: &str) -> Result<Option<String>> {
        let st = self.st.lock().unwrap();
        if st.closed {
            return Err(PlayerError::Closed);
        }
        if st.strict_read_errors.iter().any(|p| p == name) {
            return Err(PlayerError::Mpv(format!("property {name}: error")));
        }
        Ok(st.props.get(name).cloned())
    }
    fn command(&self, args: &[&str]) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        if st.closed {
            return Err(PlayerError::Closed);
        }
        st.commands
            .push(args.iter().map(|s| s.to_string()).collect());
        let name = args.first().copied().unwrap_or("");
        if st.fail_commands.iter().any(|c| c == name) {
            return Err(PlayerError::Mpv(format!("command {name} failed")));
        }
        match name {
            "loadfile" => {
                if let Some(msg) = st.loadfile_error.clone() {
                    st.events.push_back(RawEvent::StartFile);
                    st.events.push_back(RawEvent::EndFile {
                        reason: EndReason::Error,
                        error: Some(msg),
                    });
                    self.cv.notify_all();
                }
            }
            "frame-back-step" if st.no_back_step => {
                return Err(PlayerError::Mpv("unsupported".into()))
            }
            "seek" => {
                if let (Some(t), Some(mode)) =
                    (args.get(1).and_then(|v| v.parse::<f64>().ok()), args.get(2))
                {
                    let cur: f64 = st
                        .props
                        .get("time-pos")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0.0);
                    let target = if mode.starts_with("relative") {
                        cur + t
                    } else {
                        t
                    };
                    st.props.insert("time-pos".into(), target.to_string());
                    st.events.push_back(RawEvent::Property {
                        name: "seeking".into(),
                        value: PropValue::Flag(true),
                    });
                    st.events.push_back(RawEvent::Property {
                        name: "time-pos".into(),
                        value: PropValue::Double(target),
                    });
                    st.events.push_back(RawEvent::PlaybackRestart);
                    st.events.push_back(RawEvent::Property {
                        name: "seeking".into(),
                        value: PropValue::Flag(false),
                    });
                    self.cv.notify_all();
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn observe(&self, _id: u64, name: &str, _kind: PropKind) -> Result<()> {
        self.st.lock().unwrap().observed.push(name.into());
        Ok(())
    }
    fn request_log_messages(&self, _l: &str) -> Result<()> {
        Ok(())
    }
    fn wait_event(&self, timeout_secs: f64) -> RawEvent {
        let mut st = self.st.lock().unwrap();
        if st.closed {
            return RawEvent::Shutdown;
        }
        if let Some(e) = st.events.pop_front() {
            return e;
        }
        if timeout_secs <= 0.0 {
            return RawEvent::None;
        }
        let (mut st, _) = self
            .cv
            .wait_timeout(st, Duration::from_secs_f64(timeout_secs))
            .unwrap();
        if st.closed {
            return RawEvent::Shutdown;
        }
        st.events.pop_front().unwrap_or(RawEvent::None)
    }
    fn wakeup(&self) {
        self.cv.notify_all();
    }
    fn shutdown(&self) {
        self.st.lock().unwrap().closed = true;
        self.cv.notify_all();
    }
}
