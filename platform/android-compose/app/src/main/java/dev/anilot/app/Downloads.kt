@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.clickable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Общее состояние загрузок (очередь живёт в Rust-ядре, как `AniLotApp::jobs` на desktop).
 * Опрос идёт раз в полсекунды, пока есть активные задачи, иначе — раз в несколько секунд.
 */
object DlState {
    var jobs by mutableStateOf(emptyList<DownloadJob>())
    var downloaded by mutableStateOf(emptySet<String>())
    var groups by mutableStateOf(emptyList<DownloadGroup>())
    var totalSize by mutableStateOf(0L)

    fun key(releaseId: Long, sourceId: Long, position: Int) = "$releaseId:$sourceId:$position"

    fun isDownloaded(releaseId: Long, sourceId: Long, position: Int) = key(releaseId, sourceId, position) in downloaded

    fun job(releaseId: Long, sourceId: Long, position: Int): DownloadJob? =
        jobs.firstOrNull { it.releaseId == releaseId && it.sourceId == sourceId && it.position == position && it.active }

    suspend fun refreshFiles() {
        val g = runCatching { Api.downloads() }.getOrNull() ?: return
        groups = g
        downloaded = g.flatMap { it.items }.map { key(it.releaseId, it.sourceId, it.position) }.toSet()
        totalSize = runCatching { Api.downloadsSize() }.getOrDefault(0L)
    }

    suspend fun poll() {
        refreshFiles()
        var wasActive = false
        while (true) {
            val list = runCatching { Api.downloadJobs() }.getOrNull() ?: jobs
            val doneBefore = jobs.count { it.phase == "done" }
            jobs = list
            val active = list.any { it.active }
            // Серия докачалась — обновляем список файлов.
            if (list.count { it.phase == "done" } != doneBefore || (wasActive && !active)) refreshFiles()
            wasActive = active
            delay(if (active) 500 else 2500)
        }
    }
}

/** Запускает опрос очереди на всё время жизни приложения. */
@Composable
fun PollDownloads() {
    LaunchedEffect(Unit) { DlState.poll() }
}

/** Кнопка в строке серии: ⬇ скачать · круг прогресса · ✓ уже на устройстве. */
@Composable
fun EpisodeDownloadButton(r: Release, source: Source, ep: Episode) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val job = DlState.job(r.id, source.id, ep.position)
    var resolving by remember { mutableStateOf(false) }
    var qualities by remember { mutableStateOf<List<String>?>(null) }

    suspend fun enqueue(quality: String) {
        try {
            val queued = Api.downloadEnqueue(r, source, ep, quality)
            toast(ctx, if (queued) "Серия поставлена в очередь" else "Эта серия уже скачана или в очереди")
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            toast(ctx, e.message)
        }
    }

    /** Постоянное качество из настроек — качаем сразу; «Спрашивать» — показываем качества, доступные у этой серии. */
    fun startDownload() {
        scope.launch {
            val fixed = Prefs.settings.downloadQuality
            if (fixed.isNotBlank() && fixed != "ask") {
                enqueue(fixed)
                return@launch
            }
            resolving = true
            try {
                val target = Api.episodeTarget(r.id, source.id, ep.position)
                qualities = downloadQualityOptions(Api.resolve(target.url.ifBlank { ep.url }))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                toast(ctx, e.message)
            } finally {
                resolving = false
            }
        }
    }

    when {
        DlState.isDownloaded(r.id, source.id, ep.position) ->
            Icon(Icons.Filled.CheckCircle, "Скачано", tint = pal.success, modifier = Modifier.padding(start = 8.dp).size(24.dp))
        job != null -> IconButton(onClick = { scope.launch { runCatching { Api.downloadCancel(job.id) } } }) {
            Box(contentAlignment = Alignment.Center) {
                if (job.phase == "downloading") {
                    CircularProgressIndicator(progress = { job.progress.toFloat() }, modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
                } else {
                    CircularProgressIndicator(modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
                }
                Icon(Icons.Filled.Close, "Отменить", modifier = Modifier.size(12.dp))
            }
        }
        resolving -> Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
            CircularProgressIndicator(modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
        }
        else -> IconButton(onClick = { startDownload() }) { Icon(Icons.Filled.Download, "Скачать", tint = pal.muted) }
    }

    qualities?.let { list ->
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { qualities = null },
            confirmButton = { TextButton(onClick = { qualities = null }) { Text("Отмена") } },
            title = { Text("Качество загрузки") },
            text = {
                Column {
                    Text(ep.displayName, fontSize = 12.sp, color = pal.muted, modifier = Modifier.padding(bottom = 8.dp))
                    list.forEach { q ->
                        TextButton(onClick = { qualities = null; scope.launch { enqueue(q) } }) { Text(qualityLabel(q)) }
                    }
                    Text("Постоянное качество можно задать в Настройки → Загрузки.", fontSize = 12.sp, color = pal.muted, modifier = Modifier.padding(top = 8.dp))
                }
            },
        )
    }
}

@Composable
fun DownloadsScreen(onOpen: (Long) -> Unit, onBack: (() -> Unit)? = null) {
    Column(Modifier.fillMaxSize()) {
        if (onBack != null) ScreenBar("Загрузки", onBack)
        DownloadsContent(onOpen, showTitle = onBack == null)
    }
}

@Composable
private fun DownloadsContent(onOpen: (Long) -> Unit, showTitle: Boolean) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val jobs = DlState.jobs
    val groups = DlState.groups
    LaunchedEffect(Unit) { DlState.refreshFiles() }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    if (showTitle) Text("Загрузки", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                    Text("Занято на устройстве: ${formatSize(DlState.totalSize)}", fontSize = 12.sp, color = pal.muted)
                }
                if (jobs.any { !it.active }) TextButton(onClick = { scope.launch { Api.downloadClearFinished(); DlState.jobs = Api.downloadJobs() } }) {
                    Text("Очистить список")
                }
            }
        }

        if (jobs.isNotEmpty()) {
            item { SectionTitle("Очередь") }
            items(jobs, key = { it.id }) { j ->
                AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Poster(j.image, Modifier.width(44.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(j.releaseTitle, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.SemiBold)
                            Text(j.episodeName, fontSize = 12.sp, color = pal.muted, maxLines = 1)
                            Text(
                                j.phaseText,
                                fontSize = 12.sp,
                                color = if (j.phase == "failed") pal.danger else if (j.phase == "done") pal.success else pal.muted,
                                maxLines = 2,
                            )
                            if (j.phase == "downloading") LinearProgressIndicator(progress = { j.progress.toFloat() }, modifier = Modifier.fillMaxWidth())
                            else if (j.active) LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                        }
                        when {
                            j.active -> IconButton(onClick = { scope.launch { Api.downloadCancel(j.id) } }) { Icon(Icons.Filled.Close, "Отменить") }
                            j.phase == "failed" || j.phase == "cancelled" ->
                                IconButton(onClick = { scope.launch { Api.downloadRetry(j.id) } }) { Icon(Icons.Filled.Refresh, "Повторить") }
                        }
                    }
                }
            }
        }

        item { SectionTitle("Скачанные серии") }
        if (groups.isEmpty()) item {
            Text(
                "Пока ничего нет. Нажмите ⬇ рядом с серией на странице релиза — загрузка идёт в фоне.",
                Modifier.padding(horizontal = 16.dp), color = pal.muted, fontSize = 14.sp,
            )
        }
        items(groups, key = { it.title }) { g ->
            AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        Modifier.fillMaxWidth().clickable { g.items.firstOrNull()?.let { onOpen(it.releaseId) } },
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        Poster(g.items.firstOrNull()?.image.orEmpty(), Modifier.width(52.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(8.dp)))
                        Column(Modifier.weight(1f)) {
                            Text(g.title, fontWeight = FontWeight.Bold, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text("${g.items.size} сер. · ${formatSize(g.items.sumOf { it.size })}", fontSize = 12.sp, color = pal.muted)
                        }
                    }
                    g.items.forEach { d ->
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(d.episodeName.ifBlank { "${d.position} серия" }, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                Text(formatSize(d.size), fontSize = 11.sp, color = pal.muted)
                            }
                            IconButton(onClick = {
                                Players.openDownloaded(ctx, d.path, "${d.releaseTitle} — ${d.episodeName}")
                            }) { Icon(Icons.Filled.PlayArrow, "Смотреть", tint = pal.accent) }
                            IconButton(onClick = { scope.launch { Api.downloadRemove(d.path); DlState.refreshFiles() } }) {
                                Icon(Icons.Filled.Delete, "Удалить", tint = pal.muted)
                            }
                        }
                    }
                }
            }
        }
    }
}

fun formatSize(bytes: Long): String = when {
    bytes >= 1L shl 30 -> "%.1f ГБ".format(bytes / (1L shl 30).toDouble())
    bytes >= 1L shl 20 -> "%.1f МБ".format(bytes / (1L shl 20).toDouble())
    bytes >= 1L shl 10 -> "%d КБ".format(bytes shr 10)
    else -> "$bytes Б"
}

/** Трейлеры и видео релиза (блок «Видео» на странице релиза). */
@Composable
fun VideosSection(releaseId: Long) {
    val ctx = LocalContext.current
    Loader(releaseId, { Api.releaseVideos(releaseId) }, Modifier.fillMaxWidth().height(120.dp)) { blocks ->
        val videos = blocks.flatMap { b -> b.videos.map { v -> (b.category?.name ?: v.category?.name ?: "") to v } }
        if (videos.isEmpty()) {
            Text("Видео нет", Modifier.padding(16.dp), color = pal.muted)
        } else {
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(videos) { (cat, v) ->
                    Column(
                        Modifier.width(200.dp).clip(RoundedCornerShape(12.dp))
                            .clickable { Players.openUrl(ctx, v.url.ifBlank { v.playerUrl }) },
                    ) {
                        Poster(v.image, Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(12.dp)))
                        Text(v.title, fontSize = 12.sp, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 4.dp))
                        if (cat.isNotBlank()) Text(cat, fontSize = 11.sp, color = pal.muted)
                    }
                }
            }
        }
    }
}
