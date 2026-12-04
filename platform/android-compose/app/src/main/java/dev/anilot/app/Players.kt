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

    fun launch(ctx: Context, media: ResolvedMedia, url: String, title: String, player: String) {
        when (player) {
            "CopyLink" -> copy(ctx, url)
            "Mpv" -> if (installed(ctx, MPV)) mpv(ctx, media, url, title) else system(ctx, url, title)
            "Vlc" -> if (installed(ctx, VLC)) vlc(ctx, url, title) else system(ctx, url, title)
            else -> system(ctx, url, title)
        }
    }

    fun copy(ctx: Context, text: String) {
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("AniLot", text))
        Toast.makeText(ctx, "Ссылка скопирована", Toast.LENGTH_SHORT).show()
    }

    fun openUrl(ctx: Context, url: String) {
        start(ctx, Intent(Intent.ACTION_VIEW, Uri.parse(url)))
    }

    private fun installed(ctx: Context, pkg: String): Boolean =
        runCatching { ctx.packageManager.getPackageInfo(pkg, 0) }.isSuccess

    private fun mpv(ctx: Context, media: ResolvedMedia, url: String, title: String) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(Uri.parse(url), "video/*")
            setPackage(MPV)
            putExtra("title", title)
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

    private fun vlc(ctx: Context, url: String, title: String) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(Uri.parse(url), "video/*")
            setPackage(VLC)
            putExtra("title", title)
        }
        start(ctx, intent)
    }

    private fun system(ctx: Context, url: String, title: String) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(Uri.parse(url), "video/*")
            putExtra("title", title)
        }
        start(ctx, Intent.createChooser(intent, title))
    }

    private fun start(ctx: Context, intent: Intent) {
        try {
            ctx.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        } catch (e: ActivityNotFoundException) {
            Toast.makeText(ctx, "Не найдено приложение для воспроизведения", Toast.LENGTH_LONG).show()
        }
    }
}
