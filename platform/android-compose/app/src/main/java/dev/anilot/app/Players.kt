package dev.anilot.app

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Parcelable
import android.widget.Toast

/** Запуск внешних плееров (в приложении нет собственного декодера). */
object Players {
    private const val MPV = "is.xyz.mpv"
    private const val VLC = "org.videolan.vlc"

    /**
     * [url] — ссылка на поток или путь к скачанному файлу (тогда он отдаётся через FileProvider).
     * [startSec] — с какой секунды начать (AniSkip: пропуск опенинга; mpv-android и VLC понимают `position`).
     */
    fun launch(ctx: Context, media: ResolvedMedia, url: String, title: String, player: String, startSec: Double = 0.0) {
        val local = url.startsWith("/")
        val target = if (local) Uri.parse(contentUri(ctx, url)) else Uri.parse(url)
        when (player) {
            "CopyLink" -> copy(ctx, url)
            "Mpv" -> if (installed(ctx, MPV)) mpv(ctx, media, target, title, startSec, local) else system(ctx, target, title, local)
            "Vlc" -> if (installed(ctx, VLC)) vlc(ctx, target, title, startSec, local) else system(ctx, target, title, local)
            else -> system(ctx, target, title, local)
        }
    }

    /**
     * Скачанная серия: если включено «Открывать в плеере по умолчанию» — отдаётся приложению, которое
     * система выбрала для видео, иначе — плееру из настроек AniLot.
     */
    fun openDownloaded(ctx: Context, path: String, title: String, startSec: Double = 0.0) {
        if (Prefs.settings.openDownloadsInSystemPlayer) playDownloaded(ctx, path, title, startSec)
        else launch(ctx, ResolvedMedia(), path, title, Prefs.settings.player, startSec)
    }

    /**
     * Обычный `ACTION_VIEW` без собственного окна выбора: Android открывает плеер по умолчанию, а если
     * он ещё не назначен — сам предлагает выбрать и запомнить («Всегда»). Тип файла указываем точно
     * (`video/mp4`, а не универсальный MIME-тип), чтобы сработало приложение, назначенное именно для этого формата.
     */
    fun playDownloaded(ctx: Context, path: String, title: String, startSec: Double = 0.0) {
        val uri = Uri.parse(contentUri(ctx, path))
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mimeOf(path))
            putExtra("title", title)
            if (startSec > 0) putExtra("position", (startSec * 1000).toInt())
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            clipData = ClipData.newRawUri(title, uri)
        }
        start(ctx, intent)
    }

    private fun mimeOf(path: String): String = when (path.substringAfterLast('.', "").lowercase()) {
        "mp4", "m4v" -> "video/mp4"
        "mkv" -> "video/x-matroska"
        "webm" -> "video/webm"
        "ts" -> "video/mp2t"
        "mov" -> "video/quicktime"
        else -> "video/*"
    }

    /** Скачанные серии лежат в приватном каталоге приложения — внешним плеерам нужен content://. */
    private fun contentUri(ctx: Context, path: String): String =
        androidx.core.content.FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", java.io.File(path)).toString()

    fun copy(ctx: Context, text: String, message: String = "Ссылка скопирована") {
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("AniLot", text))
        Toast.makeText(ctx, message, Toast.LENGTH_SHORT).show()
    }

    fun openUrl(ctx: Context, url: String) {
        start(ctx, Intent(Intent.ACTION_VIEW, Uri.parse(url)))
    }

    private fun installed(ctx: Context, pkg: String): Boolean =
        runCatching { ctx.packageManager.getPackageInfo(pkg, 0) }.isSuccess

    private fun mpv(ctx: Context, media: ResolvedMedia, url: Uri, title: String, startSec: Double, local: Boolean) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(url, "video/*")
            setPackage(MPV)
            putExtra("title", title)
            if (startSec > 0) putExtra("position", (startSec * 1000).toInt())
            if (local) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (media.headers.isNotEmpty()) {
                putExtra("headers", media.headers.flatMap { listOf(it.name, it.value) }.toTypedArray())
            }
            if (media.subtitles.isNotEmpty()) {
                val subs = media.subtitles.map { Uri.parse(it.url) }.toTypedArray<Parcelable>()
                putExtra("subs", subs)
                putExtra("subs.enable", arrayOf<Parcelable>(Uri.parse(media.subtitles.first().url)))
            }
        }
        start(ctx, intent)
    }

    private fun vlc(ctx: Context, url: Uri, title: String, startSec: Double, local: Boolean) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(url, "video/*")
            setPackage(VLC)
            putExtra("title", title)
            if (startSec > 0) putExtra("position", (startSec * 1000).toLong())
            if (local) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        start(ctx, intent)
    }

    private fun system(ctx: Context, url: Uri, title: String, local: Boolean) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(url, "video/*")
            putExtra("title", title)
            if (local) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        start(ctx, Intent.createChooser(intent, title).also { if (local) it.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION) })
    }

    private fun start(ctx: Context, intent: Intent) {
        try {
            ctx.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: ActivityNotFoundException) {
            Toast.makeText(ctx, "Не найдено приложение для воспроизведения", Toast.LENGTH_LONG).show()
        }
    }
}
