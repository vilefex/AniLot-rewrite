package dev.anilot.app

import android.view.Surface

/**
 * JNI-адаптер видеоповерхности (Rust: `platform/ffi/src/native_surface.rs`).
 * Указатели не проходят через UniFFI: поверхность привязывается к плееру по числовому id.
 * Порядок загрузки важен: libmpv (и FFmpeg) → anilot_ffi, чьё `JNI_OnLoad` передаёт JavaVM в FFmpeg (MediaCodec).
 */
object PlayerNative {
    /** Причина, по которой нативные библиотеки не загрузились (для сообщения пользователю и logcat). */
    @Volatile var loadError: String? = null

    val available: Boolean = runCatching {
        System.loadLibrary("mpv")
        System.loadLibrary("anilot_ffi")
    }.onFailure {
        loadError = "${it.javaClass.simpleName}: ${it.message}"
        android.util.Log.e("AniLot", "Не удалось загрузить libmpv / anilot_ffi", it)
    }.isSuccess

    @Volatile private var appContextSet = false

    /**
     * FFmpeg (MediaCodec, AudioTrack) и mpv требуют `av_jni_set_android_app_ctx` — так же делает mpv-android в `create()`.
     * Без контекста аппаратное декодирование и звук могут не запускаться.
     */
    fun setAppContext(ctx: android.content.Context) {
        if (appContextSet) return
        runCatching { appContextSet = nativeSetAppContext(ctx) }
            .onFailure { android.util.Log.w("AniLot", "nativeSetAppContext: ${it.message}") }
    }

    private external fun nativeSetAppContext(ctx: android.content.Context): Boolean

    /** Поколение поверхности: читать в `surfaceCreated` (главный поток), передавать в [nativeAttachSurface]. `-1` — плеер закрыт. */
    external fun nativeSurfaceSeq(id: Long): Long
    /** Фоновый поток. [seq] — значение [nativeSurfaceSeq] из `surfaceCreated`: если поверхность уже уничтожена, она не используется. */
    external fun nativeAttachSurface(id: Long, surface: Surface, seq: Long): Boolean
    external fun nativeSurfaceChanged(id: Long, width: Int, height: Int)
    /**
     * `true` — поверхность больше не используется: mpv подтвердил отпускание видеовыхода либо (при отсутствии подтверждения
     * за таймаут) экземпляр mpv уничтожен и серия перезапустится при следующем attach. Блокирует до этого момента
     * (контракт `SurfaceHolder.Callback.surfaceDestroyed`).
     */
    external fun nativeDetachSurface(id: Long): Boolean
}
