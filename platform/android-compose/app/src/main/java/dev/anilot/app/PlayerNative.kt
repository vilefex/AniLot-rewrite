package dev.anilot.app

import android.view.Surface

/**
 * JNI-адаптер видеоповерхности (Rust: `platform/ffi/src/native_surface.rs`).
 * Указатели не проходят через UniFFI: поверхность привязывается к плееру по числовому id.
 * Порядок загрузки важен: libmpv (и FFmpeg) → anilot_ffi, чьё `JNI_OnLoad` передаёт JavaVM в FFmpeg (MediaCodec).
 */
object PlayerNative {
    val available: Boolean = runCatching {
        System.loadLibrary("mpv")
        System.loadLibrary("anilot_ffi")
    }.isSuccess

    external fun nativeAttachSurface(id: Long, surface: Surface): Boolean
    external fun nativeSurfaceChanged(id: Long, width: Int, height: Int)
    /** `true` — mpv подтвердил, что поверхность больше не используется. Блокирует до подтверждения (контракт `surfaceDestroyed`). */
    external fun nativeDetachSurface(id: Long): Boolean
}
