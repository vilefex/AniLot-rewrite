//! Нативные адаптеры видеоповерхности. Указатели не проходят через UniFFI: Kotlin/Swift вызывают
//! JNI-функции / C-функции ниже, передавая числовой id плеера (`PlayerHandle.id_value()`).

use crate::player::lookup;

/// iOS (`UIViewRepresentable`): `layer` — `CAMetalLayer*` (MoltenVK-бэкенд MPVKit).
/// Объявление для Swift — `platform/ios-swiftui/Sources/AniLotPlayer-Bridging-Header.h`.
///
/// # Safety
/// `layer` должен быть валидным указателем на слой, живущий до `anilot_player_detach_surface`.
#[no_mangle]
pub unsafe extern "C" fn anilot_player_attach_surface(id: u64, layer: *mut std::ffi::c_void) -> bool {
    if layer.is_null() {
        return false;
    }
    std::panic::catch_unwind(|| lookup(id).map(|h| h.attach_surface(layer as i64).is_ok()).unwrap_or(false)).unwrap_or(false)
}

#[no_mangle]
pub extern "C" fn anilot_player_detach_surface(id: u64) {
    let _ = std::panic::catch_unwind(|| {
        if let Some(h) = lookup(id) {
            h.detach_surface();
        }
    });
}

#[cfg(any(target_os = "android", feature = "android"))]
mod android {
    use super::*;
    use jni::objects::{GlobalRef, JClass, JObject};
    use jni::sys::{jboolean, jint, jlong, JNI_FALSE, JNI_TRUE, JNI_VERSION_1_6};
    use jni::{JNIEnv, JavaVM};
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::sync::{Mutex, OnceLock};

    /// Глобальные ссылки на `Surface`: живут от `attach` до `detach`, чтобы mpv не получил висячий указатель.
    fn surfaces() -> &'static Mutex<HashMap<u64, GlobalRef>> {
        static S: OnceLock<Mutex<HashMap<u64, GlobalRef>>> = OnceLock::new();
        S.get_or_init(|| Mutex::new(HashMap::new()))
    }

    #[no_mangle]
    pub extern "system" fn JNI_OnLoad(vm: JavaVM, _reserved: *mut c_void) -> jint {
        // FFmpeg (mediacodec) и ao=audiotrack получают JavaVM. Ошибка не фатальна: останется программное декодирование.
        let _ = anilot_player::libmpv::set_java_vm(vm.get_java_vm_pointer() as *mut c_void);
        JNI_VERSION_1_6
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeAttachSurface(env: JNIEnv, _class: JClass, id: jlong, surface: JObject) -> jboolean {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let global = env.new_global_ref(&surface).ok()?;
            let wid = global.as_obj().as_raw() as i64;
            let handle = lookup(id as u64)?;
            // Ссылка сохраняется до успешного attach, старая (после поворота) освобождается после замены.
            let old = surfaces().lock().unwrap_or_else(|e| e.into_inner()).insert(id as u64, global);
            let ok = handle.attach_surface(wid).is_ok();
            drop(old);
            ok.then_some(())
        }));
        if matches!(result, Ok(Some(()))) { JNI_TRUE } else { JNI_FALSE }
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeSurfaceChanged(_env: JNIEnv, _class: JClass, id: jlong, width: jint, height: jint) {
        let _ = std::panic::catch_unwind(|| {
            if let Some(h) = lookup(id as u64) {
                h.surface_resized(width, height);
            }
        });
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_anilot_app_PlayerNative_nativeDetachSurface(_env: JNIEnv, _class: JClass, id: jlong) {
        let _ = std::panic::catch_unwind(|| {
            if let Some(h) = lookup(id as u64) {
                // mpv отпускает поверхность синхронно (`vo=null`), и только потом удаляется глобальная ссылка.
                h.detach_surface();
            }
            surfaces().lock().unwrap_or_else(|e| e.into_inner()).remove(&(id as u64));
        });
    }
}
