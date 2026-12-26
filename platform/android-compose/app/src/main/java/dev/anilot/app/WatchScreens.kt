@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class, ExperimentalLayoutApi::class)

package dev.anilot.app

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.background
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.ui.window.Dialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.launch

// Просмотр как в Anixart: «Смотреть» → экран озвучек → экран серий.

@Composable
fun VoiceoversScreen(releaseId: Long, onBack: () -> Unit) {
    val navigate = LocalNavigate.current
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Выбор озвучки", onBack)
        Loader(releaseId, { Api.dubbers(releaseId) }) { dubbers ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (dubbers.isEmpty()) item { Text("Озвучек пока нет", Modifier.padding(24.dp), color = pal.muted) }
                items(dubbers) { d ->
                    AniCard(Modifier.fillMaxWidth(), { navigate("episodes/$releaseId/${d.id}") }) {
                        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            Poster(d.icon, Modifier.size(46.dp).clip(CircleShape))
                            Column(Modifier.weight(1f)) {
                                Text(d.name, fontWeight = FontWeight.SemiBold)
                                Text("${d.episodesCount} серий · ${d.viewCount} просмотров", fontSize = 12.sp, color = pal.muted)
                            }
                            Text("›", color = pal.muted, fontSize = 20.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun EpisodesScreen(releaseId: Long, typeId: Long, onBack: () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        var title by remember { mutableStateOf("Серии") }
        ScreenBar(title, onBack)
        Loader(releaseId to typeId, {
            val r = Api.release(releaseId)
            val d = Api.dubbers(releaseId).firstOrNull { it.id == typeId } ?: Dubber(id = typeId)
            r to d
        }) { (r, d) ->
            LaunchedEffect(d) { if (d.name.isNotBlank()) title = d.name }
            EpisodesBody(r, d)
        }
    }
}

@Composable
private fun EpisodesBody(r: Release, dubber: Dubber) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()

    var sources by remember { mutableStateOf<List<Source>>(emptyList()) }
    var source by remember { mutableStateOf<Source?>(null) }
    var episodes by remember { mutableStateOf<List<Episode>>(emptyList()) }
    var epLoading by remember { mutableStateOf(true) }
    var epError by remember { mutableStateOf<String?>(null) }
    var busyPos by remember { mutableIntStateOf(-1) }
    var chooser by remember { mutableStateOf<Pair<ResolvedMedia, Episode>?>(null) }
    var chooserMarkers by remember { mutableStateOf<SkipMarkers?>(null) }
    var reload by remember { mutableIntStateOf(0) }

    LaunchedEffect(dubber.id, reload) {
        epLoading = true; epError = null; source = null; episodes = emptyList()
        try {
            val list = Api.sources(r.id, dubber.id)
            sources = list
            val mem = if (Prefs.settings.rememberSource) runCatching { Api.rememberedSource(r.id) }.getOrNull() else null
            source = list.firstOrNull { it.id == mem?.sourceId } ?: list.firstOrNull()
            if (list.isEmpty()) epLoading = false
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { epError = e.message; epLoading = false }
    }
    LaunchedEffect(source) {
        val s = source ?: return@LaunchedEffect
        epLoading = true; epError = null
        try {
            episodes = Api.episodes(r.id, dubber.id, s.id)
            if (Prefs.settings.rememberSource) runCatching { Api.rememberSource(r.id, dubber, s) }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { epError = e.message }
        finally { epLoading = false }
    }

    /** Встроенный плеер: серия, соседние серии (переход без закрытия плеера) и отметка «просмотрено». */
    fun startBuiltin(media: ResolvedMedia, url: String, ep: Episode, markers: SkipMarkers?) {
        val s = source ?: return
        val list = episodes
        fun request(m: ResolvedMedia, u: String, e: Episode, mk: SkipMarkers?) = PlayerLaunchRequest(
            media = m, url = u, title = "${r.title} — ${e.displayName}", markers = mk,
            releaseId = r.id, sourceId = s.id, position = e.position.toLong(),
            index = list.indexOfFirst { it.position == e.position }.coerceAtLeast(0), count = list.size,
            releaseTitle = r.title, episodeName = e.displayName,
        )
        PlayerLaunch.start(
            ctx, request(media, url, ep, markers),
            // Переход считается от серии, которая играет в момент нажатия (`fromPosition`), а не от `ep`, с которой плеер открыли.
            step = { fromPosition, delta ->
                val i = stepIndex(list.map { it.position }, fromPosition, delta) ?: return@start null
                val next = list.getOrNull(i) ?: return@start null
                val mk = if (Prefs.settings.aniskip) withTimeoutOrNull(6000) { runCatching { Api.aniskip(r.id, next.position) }.getOrNull() } else null
                val local = Api.downloadedPath(r.id, s.id, next.position)
                if (local != null) request(ResolvedMedia(), local, next, mk) else {
                    val target = Api.episodeTarget(r.id, s.id, next.position)
                    val m = Api.resolve(target.url.ifBlank { next.url })
                    val picked = m.picked ?: m.variants.firstOrNull()?.url ?: return@start null
                    request(m, picked, next, mk)
                }
            },
            // `position` — номер серии из события «просмотрено»; не зависит от того, какая серия показана сейчас.
            onWatched = { position ->
                if (Prefs.settings.markWatched && Auth.authorized) scope.launch {
                    runCatching { Api.markWatched(r.id, s.id, position.toInt()) }.onSuccess {
                        episodes = episodes.map { if (it.position == position.toInt()) it.copy(isWatched = true) else it }
                    }
                }
            },
        )
    }

    fun startPlayer(media: ResolvedMedia, url: String, ep: Episode, markers: SkipMarkers?) {
        // Скачанная серия открывается плеером по умолчанию из системы (если это включено в настройках).
        val systemLocal = url.startsWith("/") && Prefs.settings.openDownloadsInSystemPlayer
        if (!systemLocal && Prefs.settings.player == "Builtin") { startBuiltin(media, url, ep, markers); return }
        // AniSkip: опенинг в самом начале серии — сразу перематываем на его конец (как автопропуск на desktop).
        val start = markers?.takeIf { Prefs.settings.autoSkip }?.opening
            ?.takeIf { it.size == 2 && it[0] < 10.0 }?.get(1) ?: 0.0
        val title = "${r.title} — ${ep.displayName}"
        if (systemLocal) Players.playDownloaded(ctx, url, title, start)
        else Players.launch(ctx, media, url, title, Prefs.settings.player, start)
        val s = source ?: return
        if (Prefs.settings.markWatched && Auth.authorized) {
            scope.launch {
                runCatching { Api.markWatched(r.id, s.id, ep.position) }.onSuccess {
                    episodes = episodes.map { if (it.position == ep.position) it.copy(isWatched = true) else it }
                }
            }
        }
    }

    fun play(ep: Episode, choose: Boolean) {
        val s = source ?: return
        scope.launch {
            busyPos = ep.position
            try {
                // Метки AniSkip (из кэша ядра — работает и офлайн); долгий запрос не задерживает запуск.
                val markers = if (Prefs.settings.aniskip) {
                    withTimeoutOrNull(6000) { runCatching { Api.aniskip(r.id, ep.position) }.getOrNull() }
                } else null
                chooserMarkers = markers
                val local = Api.downloadedPath(r.id, s.id, ep.position)
                if (local != null && !choose) {
                    startPlayer(ResolvedMedia(), local, ep, markers)
                    return@launch
                }
                val target = Api.episodeTarget(r.id, s.id, ep.position)
                val media = Api.resolve(target.url.ifBlank { ep.url })
                val picked = media.picked
                if (choose || picked == null) chooser = media to ep else startPlayer(media, picked, ep, markers)
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { toast(ctx, e.message) }
            finally { busyPos = -1 }
        }
    }

    chooser?.let { (media, ep) ->
        AlertDialog(
            onDismissRequest = { chooser = null },
            confirmButton = { TextButton(onClick = { chooser = null }) { Text("Отмена") } },
            title = { Text("Качество · ${media.provider}") },
            text = {
                Column {
                    chooserMarkers?.takeIf { !it.isEmpty }?.let {
                        Text("AniSkip: ${it.describe()}", fontSize = 12.sp, color = pal.muted, modifier = Modifier.padding(bottom = 8.dp))
                    }
                    media.variants.forEach { v ->
                        TextButton(onClick = { chooser = null; startPlayer(media, v.url, ep, chooserMarkers) }) {
                            Text(if (v.label == "auto") "Авто" else "${v.label}p")
                        }
                    }
                    TextButton(onClick = { chooser = null; Players.copy(ctx, media.picked ?: media.variants.first().url) }) { Text("Скопировать ссылку") }
                }
            },
        )
    }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        val current = source
        if (sources.size > 1 && current != null) item {
            DropdownRow("Источник", current.id, sources.map { it.id to it.name }) { id -> source = sources.first { it.id == id } }
        }
        if (episodes.isNotEmpty()) item { SectionTitle("Серии (${episodes.size})") }
        if (epLoading) item { Box(Modifier.fillMaxWidth().padding(24.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() } }
        epError?.let { msg -> item { ErrorBox(msg) { reload++ } } }
        if (!epLoading && epError == null && episodes.isEmpty()) item {
            Text("Серий нет", Modifier.padding(16.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        items(episodes) { ep ->
            Row(
                Modifier.fillMaxWidth()
                    .combinedClickable(onClick = { play(ep, false) }, onLongClick = { play(ep, true) })
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    ep.displayName,
                    Modifier.weight(1f),
                    color = if (ep.isWatched) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                )
                if (ep.isFiller) Text("филлер", fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.padding(end = 8.dp))
                when {
                    busyPos == ep.position -> CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    ep.isWatched -> Text("✓", color = MaterialTheme.colorScheme.primary)
                }
                source?.let { s ->
                    EpisodeDownloadButton(r, s, ep)
                }
            }
        }
        if (episodes.isNotEmpty() && Auth.authorized) item {
            Row(Modifier.padding(horizontal = 8.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                TextButton(onClick = {
                    val sid = source?.id ?: return@TextButton
                    scope.launch {
                        runCatching { Api.markAllWatched(r.id, sid) }
                            .onSuccess { episodes = episodes.map { it.copy(isWatched = true) } }
                            .onFailure { toast(ctx, it.message) }
                    }
                }) { Text("Все просмотрены") }
            }
        }
        if (episodes.isNotEmpty()) item {
            Text("Нажмите — запустить, удерживайте — выбрать качество, ⬇ — скачать", Modifier.padding(horizontal = 16.dp), fontSize = 11.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
