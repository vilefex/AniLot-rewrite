//! Нативные адаптеры видеоповерхности. Указатели не проходят через UniFFI: Kotlin/Swift вызывают
//! JNI-функции / C-функции ниже, передавая числовой id плеера (`PlayerHandle.id_value()`).
//!
//! Владение поверхностью описано в `player.rs` (`SurfaceToken`, блокировка жизненного цикла): здесь нет глобальных таблиц,
//! `GlobalRef` на Android принадлежит `PlayerHandle` и освобождается только после подтверждения движка.

use crate::player::lookup;

/// iOS (`UIViewRepresentable`): `layer` — `CAMetalLayer*` (MoltenVK-бэкенд MPVKit).
/// Объявление для Swift — `platform/ios-swiftui/Sources/AniLotPlayer-Bridging-Header.h`.
///
/// Rust **не** удерживает слой: владелец (`PlayerModel` в Swift) обязан держать `CAMetalLayer` строго живым, пока
/// libmpv может им пользоваться, т. е. до возврата `true` из `anilot_player_detach_surface` или до завершения `close()`.
///
/// # Safety
/// `layer` должен быть валидным указателем на `CAMetalLayer`, живущий до подтверждённого detach/close.
#[no_mangle]
pub unsafe extern "C" fn anilot_player_attach_surface(id: u64, layer: *mut std::ffi::c_void) -> bool {
    if layer.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| {
        lookup(id)
            .map(|h| h.attach_surface(layer as i64, Box::new(())).is_ok())
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Отключает видеовыход. `true` — mpv подтвердил, что слой больше не используется (можно освобождать);
/// `false` — не подтверждено или плеер уже закрыт: слой нужно оставить живым до `close()`.
#[no_mangle]
pub extern "C" fn anilot_player_detach_surface(id: u64) -> bool {
    std::panic::catch_unwind(|| match lookup(id) {
        Some(h) => h.detach_surface(),
        // Плеера нет (закрыт/уничтожен): mpv уже уничтожен, слой не используется.
        None => true,
    })
    .unwrap_or(false)
}

#[cfg(any(target_os = "android", feature = "android"))]
mod android {
    use super::*;
    use jni::objects::{JClass, JObject};
    use jni::sys::{jboolean, jint, jlong, JNI_FALSE, JNI_TRUE, JNI_VERSION_1_6};
    use jni::{JNIEnv, JavaVM};
    use std::ffi::c_void;

    #[no_mangle]
    pub extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
        // FFmpeg (mediacodec) и ao=audiotrack получают JavaVM. Ошибка не фатальна: останется программное декодирование.
        let _ = anilot_player::libmpv::set_java_vm(vm.get_java_vm_pointer() as *mut c_void);
        JNI_VERSION_1_6
    }

    /// Вызывается из фонового потока (создание mpv блокирует). `GlobalRef` создаётся здесь и сразу переходит во владение
    /// `PlayerHandle`: при ошибке он освобождается там же — в глобальной таблице ничего не остаётся.
    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeAttachSurface(env: JNIEnv, _class: JClass, id: jlong, surface: JObject) -> jboolean {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let handle = lookup(id as u64)?;
            let global = env.new_global_ref(&surface).ok()?;
            let wid = global.as_obj().as_raw() as i64;
            handle.attach_surface(wid, Box::new(global)).ok()
        }));
        if matches!(result, Ok(Some(()))) { JNI_TRUE } else { JNI_FALSE }
    }

    /// Размер только запоминается/передаётся движку под блокировкой жизненного цикла — вызывать из того же фонового потока, что и attach.
    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeSurfaceChanged(_env: JNIEnv, _class: JClass, id: jlong, width: jint, height: jint) {
        let _ = std::panic::catch_unwind(|| {
            if let Some(h) = lookup(id as u64) {
                h.surface_resized(width, height);
            }
        });
    }

    /// `surfaceDestroyed`: возвращается только после подтверждения, что VO отпустил поверхность (или по таймауту — тогда
    /// `GlobalRef` остаётся у `PlayerHandle` до `close()`, и `false` сообщает об этом).
    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeDetachSurface(
        _env: JNIEnv,
        _class: JClass,
        id: jlong,
    ) -> jboolean {
        let r = std::panic::catch_unwind(|| match lookup(id as u64) {
            Some(h) => h.detach_surface(),
            None => true,
        });
        if matches!(r, Ok(true)) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }
}
