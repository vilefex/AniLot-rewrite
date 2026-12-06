package dev.anilot.app

import android.content.Context
import android.system.Os
import android.util.Log
import android.view.Surface
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.KeyStore
import java.util.Base64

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

    /**
     * FFmpeg внутри libmpv собран с Mbed TLS, а он НЕ видит системное хранилище сертификатов Android.
     * Без `tls-ca-file` каждая https-ссылка падает с «loading failed» (так выглядит «Loading error» в плеере).
     * mpv-android лечит это, копируя `cacert.pem` из assets; здесь пакет CA собирается из системного `AndroidCAStore`
     * (всегда актуальный, ничего не нужно хранить в репозитории) и кладётся в `filesDir/cacert.pem`.
     * Путь передаётся Rust-части через переменную окружения `ANILOT_CA_FILE` (читается при создании mpv).
     */
    fun prepareTls(ctx: Context) {
        runCatching {
            val file = File(ctx.filesDir, "cacert.pem")
            val stale = !file.isFile || file.length() < 1024 ||
                System.currentTimeMillis() - file.lastModified() > CA_MAX_AGE_MS
            if (stale) {
                val pem = buildCaBundle()
                if (pem.isNotEmpty()) {
                    val tmp = File(ctx.filesDir, "cacert.pem.tmp")
                    tmp.writeText(pem)
                    Files.move(tmp.toPath(), file.toPath(), StandardCopyOption.REPLACE_EXISTING)
                }
            }
            if (file.isFile && file.length() > 0) {
                Os.setenv("ANILOT_CA_FILE", file.absolutePath, true)
            } else {
                Log.e("AniLot", "CA-пакет для libmpv не создан: https-потоки не откроются")
            }
        }.onFailure { Log.e("AniLot", "prepareTls: ${it.javaClass.simpleName}: ${it.message}", it) }
    }

    private const val CA_MAX_AGE_MS = 24L * 60 * 60 * 1000

    private fun buildCaBundle(): String {
        val ks = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
        val mime = Base64.getMimeEncoder(64, "\n".toByteArray())
        val sb = StringBuilder()
        for (alias in ks.aliases()) {
            val cert = ks.getCertificate(alias) ?: continue
            sb.append("-----BEGIN CERTIFICATE-----\n")
                .append(mime.encodeToString(cert.encoded))
                .append("\n-----END CERTIFICATE-----\n")
        }
        return sb.toString()
    }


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
