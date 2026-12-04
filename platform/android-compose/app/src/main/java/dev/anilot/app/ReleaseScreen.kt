@file:OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)

package dev.anilot.app

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Favorite
import androidx.compose.material.icons.filled.FavoriteBorder
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.launch

private val listStatuses = listOf(0 to "Не в списке", 1 to "Смотрю", 2 to "В планах", 3 to "Просмотрено", 4 to "Отложено", 5 to "Брошено")

@Composable
fun ReleaseScreen(id: Long, onBack: () -> Unit, onOpen: (Long) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        ScreenBar("", onBack)
        Loader(id, { Api.release(id) }) { r -> ReleaseBody(r, onOpen) }
    }
}

@Composable
private fun ReleaseBody(r: Release, onOpen: (Long) -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()

    var listStatus by remember { mutableIntStateOf(r.profileListStatus) }
    var favorite by remember { mutableStateOf(r.isFavorite) }
    var myVote by remember { mutableIntStateOf(r.myVote) }
    var expanded by remember { mutableStateOf(false) }
    var showComments by remember { mutableStateOf(false) }

    var dubbers by remember { mutableStateOf<List<Dubber>>(emptyList()) }
    var dubber by remember { mutableStateOf<Dubber?>(null) }
    var sources by remember { mutableStateOf<List<Source>>(emptyList()) }
    var source by remember { mutableStateOf<Source?>(null) }
    var episodes by remember { mutableStateOf<List<Episode>>(emptyList()) }
    var epLoading by remember { mutableStateOf(true) }
    var epError by remember { mutableStateOf<String?>(null) }
    var busyPos by remember { mutableIntStateOf(-1) }
    var chooser by remember { mutableStateOf<Pair<ResolvedMedia, Episode>?>(null) }
    var chooserMarkers by remember { mutableStateOf<SkipMarkers?>(null) }
    var showVideos by remember { mutableStateOf(false) }

    var reload by remember { mutableIntStateOf(0) }

    LaunchedEffect(r.id, reload) {
        epLoading = true; epError = null
        try {
            val list = Api.dubbers(r.id)
            dubbers = list
            val mem = if (Prefs.settings.rememberSource) runCatching { Api.rememberedSource(r.id) }.getOrNull() else null
            dubber = list.firstOrNull { it.id == mem?.typeId } ?: list.firstOrNull()
            if (list.isEmpty()) epLoading = false
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { epError = e.message; epLoading = false }
    }
    LaunchedEffect(dubber) {
        val d = dubber ?: return@LaunchedEffect
        epLoading = true; epError = null; source = null; episodes = emptyList()
        try {
            val list = Api.sources(r.id, d.id)
            sources = list
            val mem = if (Prefs.settings.rememberSource) runCatching { Api.rememberedSource(r.id) }.getOrNull() else null
            source = list.firstOrNull { it.id == mem?.sourceId } ?: list.firstOrNull()
            if (list.isEmpty()) epLoading = false
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { epError = e.message; epLoading = false }
    }
    LaunchedEffect(source) {
        val d = dubber ?: return@LaunchedEffect
        val s = source ?: return@LaunchedEffect
        epLoading = true
        try {
            episodes = Api.episodes(r.id, d.id, s.id)
            if (Prefs.settings.rememberSource) runCatching { Api.rememberSource(r.id, d, s) }
        } catch (e: CancellationException) { throw e }
        catch (e: Exception) { epError = e.message }
        finally { epLoading = false }
    }

    fun startPlayer(media: ResolvedMedia, url: String, ep: Episode, markers: SkipMarkers?) {
        // AniSkip: опенинг в самом начале серии — сразу перематываем на его конец (как автопропуск на desktop).
        val start = markers?.takeIf { Prefs.settings.autoSkip }?.opening
            ?.takeIf { it.size == 2 && it[0] < 10.0 }?.get(1) ?: 0.0
        Players.launch(ctx, media, url, "${r.title} — ${ep.displayName}", Prefs.settings.player, start)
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

    fun requireAuth(block: () -> Unit) {
        if (Auth.authorized) block() else toast(ctx, "Войдите в аккаунт на вкладке «Профиль»")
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
        item {
            Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Poster(r.image, Modifier.width(120.dp).aspectRatio(2f / 3f).clip(RoundedCornerShape(12.dp)), thumb = false)
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(r.title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    if (r.titleOriginal.isNotBlank()) Text(r.titleOriginal, fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    val meta = listOfNotNull(r.year.ifBlank { null }, r.category?.name, r.status?.name).joinToString(" · ")
                    if (meta.isNotEmpty()) Text(meta, fontSize = 13.sp)
                    if (r.episodesText.isNotEmpty()) Text(r.episodesText, fontSize = 13.sp)
                    if (r.grade > 0) Text("★ %.2f  (%d)".format(r.grade, r.voteCount), fontSize = 13.sp, color = MaterialTheme.colorScheme.primary)
                    if (r.studio.isNotBlank()) Text(r.studio, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }
        item {
            Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                var menu by remember { mutableStateOf(false) }
                Box {
                    OutlinedButton(onClick = { menu = true }) { Text(listStatuses.first { it.first == listStatus }.second) }
                    DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        listStatuses.forEach { (sid, label) ->
                            DropdownMenuItem(text = { Text(label) }, onClick = {
                                menu = false
                                requireAuth {
                                    val old = listStatus
                                    scope.launch {
                                        try { Api.setListStatus(r.id, old, sid); listStatus = sid }
                                        catch (e: CancellationException) { throw e }
                                        catch (e: Exception) { toast(ctx, e.message) }
                                    }
                                }
                            })
                        }
                    }
                }
                IconButton(onClick = {
                    requireAuth {
                        val next = !favorite
                        scope.launch {
                            try { Api.setFavorite(r.id, next); favorite = next }
                            catch (e: CancellationException) { throw e }
                            catch (e: Exception) { toast(ctx, e.message) }
                        }
                    }
                }) { Icon(if (favorite) Icons.Filled.Favorite else Icons.Filled.FavoriteBorder, "Избранное", tint = MaterialTheme.colorScheme.primary) }

                var voteMenu by remember { mutableStateOf(false) }
                Box {
                    IconButton(onClick = { voteMenu = true }) {
                        Icon(if (myVote > 0) Icons.Filled.Star else Icons.Filled.StarBorder, "Оценка", tint = MaterialTheme.colorScheme.primary)
                    }
                    DropdownMenu(expanded = voteMenu, onDismissRequest = { voteMenu = false }) {
                        (5 downTo 1).forEach { n ->
                            DropdownMenuItem(text = { Text("★".repeat(n)) }, onClick = {
                                voteMenu = false
                                requireAuth { scope.launch { runCatching { Api.vote(r.id, n) }.onSuccess { myVote = n } } }
                            })
                        }
                        if (myVote > 0) DropdownMenuItem(text = { Text("Убрать оценку") }, onClick = {
                            voteMenu = false
                            requireAuth { scope.launch { runCatching { Api.vote(r.id, 0) }.onSuccess { myVote = 0 } } }
                        })
                    }
                }
            }
        }
        if (r.description.isNotBlank()) item {
            Text(
                r.description,
                Modifier.fillMaxWidth().clickable { expanded = !expanded }.padding(16.dp),
                maxLines = if (expanded) Int.MAX_VALUE else 5,
                overflow = TextOverflow.Ellipsis,
                fontSize = 14.sp,
            )
        }
        if (r.genres.isNotBlank()) item {
            Text(r.genres, Modifier.padding(horizontal = 16.dp), fontSize = 13.sp, color = MaterialTheme.colorScheme.primary)
        }

        item { SectionTitle("Серии") }
        if (dubbers.size > 1) item {
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(dubbers) { d -> FilterChip(selected = d.id == dubber?.id, onClick = { dubber = d }, label = { Text(d.name) }) }
            }
        }
        if (sources.size > 1) item {
            LazyRow(contentPadding = PaddingValues(16.dp, 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(sources) { s -> FilterChip(selected = s.id == source?.id, onClick = { source = s }, label = { Text(s.name) }) }
            }
        }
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

        if (r.screenshotImages.isNotEmpty()) {
            item { SectionTitle("Кадры") }
            item {
                LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    items(r.screenshotImages) { u -> Poster(u, Modifier.width(240.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp))) }
                }
            }
        }

        item {
            OutlinedButton(onClick = { showVideos = !showVideos }, modifier = Modifier.padding(start = 16.dp, top = 8.dp, end = 16.dp)) {
                Text(if (showVideos) "Скрыть видео" else "Трейлеры и видео")
            }
        }
        if (showVideos) item { VideosSection(r.id) }

        item {
            OutlinedButton(onClick = { showComments = !showComments }, modifier = Modifier.padding(16.dp)) {
                Text(if (showComments) "Скрыть комментарии" else "Комментарии (${r.commentCount})")
            }
        }
        if (showComments) item { CommentsSection(r.id) }

        if (r.relatedReleases.isNotEmpty()) {
            item { SectionTitle("Связанное") }
            item { ReleaseStrip(r.relatedReleases, onOpen) }
        }
        if (r.recommendedReleases.isNotEmpty()) {
            item { SectionTitle("Похожее") }
            item { ReleaseStrip(r.recommendedReleases, onOpen) }
        }
    }
}

@Composable
private fun CommentsSection(releaseId: Long) {
    val ctx = LocalContext.current
    val openProfile = LocalOpenProfile.current
    val scope = rememberCoroutineScope()
    var page by remember { mutableIntStateOf(0) }
    var hasNext by remember { mutableStateOf(true) }
    var loading by remember { mutableStateOf(false) }
    var items by remember { mutableStateOf<List<Comment>>(emptyList()) }
    var text by remember { mutableStateOf("") }

    fun more() {
        if (loading || !hasNext) return
        loading = true
        scope.launch {
            try {
                val p = Api.comments(releaseId, page)
                items = items + p.items
                hasNext = p.hasNext
                page++
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { toast(ctx, e.message); hasNext = false }
            finally { loading = false }
        }
    }
    LaunchedEffect(releaseId) { more() }

    Column(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (Auth.authorized) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(text, { text = it }, Modifier.weight(1f), placeholder = { Text("Ваш комментарий") })
                Button(enabled = text.isNotBlank(), onClick = {
                    val msg = text.trim()
                    scope.launch {
                        try {
                            Api.addComment(releaseId, msg, false)
                            text = ""; items = emptyList(); page = 0; hasNext = true; more()
                        } catch (e: CancellationException) { throw e }
                        catch (e: Exception) { toast(ctx, e.message) }
                    }
                }) { Text("ОК") }
            }
        }
        items.filter { !it.isDeleted }.forEach { c ->
            Column {
                Text(c.profile?.login.orEmpty(), Modifier.clickable { c.profile?.id?.let(openProfile) }, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, color = MaterialTheme.colorScheme.primary)
                Text(if (c.isSpoiler) "[спойлер] ${c.message}" else c.message, fontSize = 14.sp)
            }
        }
        if (hasNext) TextButton(onClick = { more() }, enabled = !loading) { Text(if (loading) "Загрузка…" else "Ещё") }
        else if (items.isEmpty()) Text("Комментариев пока нет", color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
