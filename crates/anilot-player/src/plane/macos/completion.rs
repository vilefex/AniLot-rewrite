//! macOS: подтверждение завершения GPU-команд Metal через completion handler `MTLCommandBuffer`.
//!
//! GPUI не отдаёт наружу свой командный буфер Metal, а `IOSurface` кадра читается именно им. Поэтому перехватывается
//! `-[MTLCommandBuffer commit]` конкретного класса, который выдаёт Metal на этом устройстве (метод подменяется через
//! Objective-C runtime). Перед настоящим `commit` хук на тот же командный буфер вешает `addCompletedHandler:`:
//!
//! 1. поток интерфейса отметил показ буфера кольца ([`Fences::mark_shown`](super::super::ring::Fences::mark_shown)) —
//!    это происходит при построении сцены GPUI, до коммита;
//! 2. GPUI коммитит командный буфер кадра в том же потоке: хук снимает номер последнего показа
//!    ([`Fences::submitted`](super::super::ring::Fences::submitted)) и вешает handler;
//! 3. когда GPU закончил выполнение команд, handler вызывает
//!    [`Fences::complete_through`](super::super::ring::Fences::complete_through): все буферы, показанные не позже
//!    снимка, больше не читаются и могут быть переписаны.
//!
//! Хук учитывает только коммиты потока интерфейса (того, что отмечает показ) и только пока есть неподтверждённые показы.
//! Если подменить `commit` не удалось, либо хук после установки не вызывается (проверка командным буфером-пустышкой),
//! [`install`] возвращает ошибку: плоскость не создаётся, плеер работает через память. Если подтверждения перестают
//! приходить позже, плоскость отказывает по [`STALL_TICKS`](super::super::STALL_TICKS) — буфер всё равно не
//! переписывается принудительно.

// Макросы `msg_send!` из objc 0.2 проверяют `cfg(feature = "cargo-clippy")`, которого нет у этого crate.
#![allow(unexpected_cfgs)]

use super::super::PlaneShared;
use crate::error::{PlayerError, Result};
use block::ConcreteBlock;
use objc::rc::autoreleasepool;
use objc::runtime::{Object, Sel};
use objc::{msg_send, sel, sel_impl};
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

type CommitFn = unsafe extern "C" fn(*mut Object, Sel);

#[link(name = "Metal", kind = "framework")]
extern "C" {
    /// `NSArray<id<MTLDevice>>*` (+1): все устройства Metal.
    fn MTLCopyAllDevices() -> *mut Object;
}

#[link(name = "objc", kind = "dylib")]
extern "C" {
    fn object_getClass(obj: *const c_void) -> *mut c_void;
    fn class_getSuperclass(cls: *mut c_void) -> *mut c_void;
    fn class_getInstanceMethod(cls: *mut c_void, sel: *const c_void) -> *mut c_void;
    fn method_setImplementation(method: *mut c_void, imp: *const c_void) -> *const c_void;
    fn sel_registerName(name: *const c_char) -> *const c_void;
}

struct Hook {
    /// `Method*` подменённого `commit`.
    method: usize,
    /// Исходная реализация (`IMP`).
    original: usize,
}

static HOOKS: Mutex<Vec<Hook>> = Mutex::new(Vec::new());
static PLANES: Mutex<Vec<Weak<PlaneShared>>> = Mutex::new(Vec::new());
/// Сколько раз вызывался хук (проверка установки).
static HOOK_CALLS: AtomicU64 = AtomicU64::new(0);
static INSTALLED: OnceLock<std::result::Result<(), String>> = OnceLock::new();

fn err(msg: impl Into<String>) -> PlayerError {
    PlayerError::Mpv(format!("macOS/Metal: {}", msg.into()))
}

/// Подключает ограду плоскости к completion handler-ам Metal. Перехват ставится один раз на процесс.
pub(super) fn install(shared: &Arc<PlaneShared>) -> Result<()> {
    match INSTALLED.get_or_init(|| unsafe { install_hooks() }) {
        Ok(()) => {
            let mut planes = PLANES.lock().unwrap_or_else(|e| e.into_inner());
            planes.retain(|w| w.strong_count() > 0);
            planes.push(Arc::downgrade(shared));
            Ok(())
        }
        Err(msg) => Err(err(format!("нет подтверждения завершения GPU-команд: {msg}"))),
    }
}

unsafe fn install_hooks() -> std::result::Result<(), String> {
    let devices = MTLCopyAllDevices();
    if devices.is_null() {
        return Err("устройства Metal не найдены".into());
    }
    let count: usize = msg_send![devices, count];
    let mut hooked = 0usize;
    let mut problems: Vec<String> = Vec::new();
    for i in 0..count {
        let device: *mut Object = msg_send![devices, objectAtIndex: i];
        match hook_device(device) {
            Ok(()) => hooked += 1,
            Err(e) => problems.push(e),
        }
    }
    let _: () = msg_send![devices, release];
    if hooked == 0 {
        return Err(if problems.is_empty() { "нет устройств".into() } else { problems.join("; ") });
    }
    for p in problems {
        eprintln!("anilot-player: Metal: перехват commit на одном из устройств не установлен: {p}");
    }
    Ok(())
}

/// Подменяет `commit` у класса командных буферов устройства и проверяет, что подмена работает.
unsafe fn hook_device(device: *mut Object) -> std::result::Result<(), String> {
    autoreleasepool(|| {
        let queue: *mut Object = msg_send![device, newCommandQueue];
        if queue.is_null() {
            return Err("newCommandQueue вернул nil".to_string());
        }
        let result = (|| {
            let cb: *mut Object = msg_send![queue, commandBuffer];
            if cb.is_null() {
                return Err("commandBuffer вернул nil".to_string());
            }
            swizzle_commit(cb)?;
            // Проверка: настоящий commit (пустого буфера) обязан пройти через хук.
            let before = HOOK_CALLS.load(Ordering::Acquire);
            let _: () = msg_send![cb, commit];
            let _: () = msg_send![cb, waitUntilCompleted];
            if HOOK_CALLS.load(Ordering::Acquire) <= before {
                return Err("хук commit не вызывается".to_string());
            }
            Ok(())
        })();
        let _: () = msg_send![queue, release];
        result
    })
}

/// Подменяет `commit` у класса `cb` (если ещё не подменён).
unsafe fn swizzle_commit(cb: *mut Object) -> std::result::Result<(), String> {
    let sel = sel_registerName(c"commit".as_ptr());
    let cls = object_getClass(cb as *const c_void);
    let method = class_getInstanceMethod(cls, sel);
    if method.is_null() {
        return Err("у класса командного буфера нет commit".into());
    }
    let mut hooks = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    if hooks.iter().any(|h| h.method == method as usize) {
        return Ok(());
    }
    let original = method_setImplementation(method, commit_hook as CommitFn as *const c_void);
    if original.is_null() {
        return Err("method_setImplementation не удался".into());
    }
    hooks.push(Hook { method: method as usize, original: original as usize });
    Ok(())
}

/// Исходный `commit` для объекта: ищется по цепочке суперклассов (подкласс мог не переопределять метод).
unsafe fn original_commit(this: *mut Object) -> Option<CommitFn> {
    let sel = sel_registerName(c"commit".as_ptr());
    let hooks = HOOKS.lock().unwrap_or_else(|e| e.into_inner());
    let mut cls = object_getClass(this as *const c_void);
    while !cls.is_null() {
        let method = class_getInstanceMethod(cls, sel);
        if let Some(h) = hooks.iter().find(|h| h.method == method as usize) {
            return Some(std::mem::transmute::<usize, CommitFn>(h.original));
        }
        cls = class_getSuperclass(cls);
    }
    None
}

/// Подмена `-[MTLCommandBuffer commit]`.
extern "C" fn commit_hook(this: *mut Object, sel: Sel) {
    HOOK_CALLS.fetch_add(1, Ordering::AcqRel);
    // SAFETY: `this` — живой командный буфер, который сейчас коммитится; handler добавляется до настоящего commit.
    unsafe {
        attach_completion(this);
        if let Some(original) = original_commit(this) {
            original(this, sel);
        }
    }
}

/// Вешает completion handler, если этот коммит несёт неподтверждённые показы потока интерфейса.
unsafe fn attach_completion(cb: *mut Object) {
    let items: Vec<(Arc<PlaneShared>, u64)> = {
        let mut planes = PLANES.lock().unwrap_or_else(|e| e.into_inner());
        planes.retain(|w| w.strong_count() > 0);
        planes
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|p| p.fences.on_ui_thread() && p.fences.has_pending())
            .map(|p| {
                let seq = p.fences.submitted();
                (p, seq)
            })
            .collect()
    };
    if items.is_empty() {
        return;
    }
    // Handler выполняется на потоке Metal, когда GPU закончил команды буфера.
    let block = ConcreteBlock::new(move |_cb: *mut Object| {
        for (plane, seq) in &items {
            plane.fences.complete_through(*seq);
        }
    })
    .copy();
    let _: () = msg_send![cb, addCompletedHandler: &*block];
}
