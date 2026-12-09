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
    // Раскрытый блок под кнопками действий — как на ПК: 0 — ничего, 1 — комментарии, 2 — видео.
    var panel by remember { mutableIntStateOf(0) }
    var galleryIndex by remember { mutableStateOf<Int?>(null) }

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

    galleryIndex?.let { start ->
        ShotGallery(r.screenshotImages, start) { galleryIndex = null }
    }

    // Те же поля и тот же порядок, что на странице релиза на ПК.
    val facts = listOf(
        "Год" to r.year,
        "Тип" to (r.category?.name ?: ""),
        "Статус" to (r.status?.name ?: ""),
        "Серии" to r.episodesText,
        "Длительность" to if (r.duration > 0) "${r.duration} мин." else "",
        "Страна" to r.country,
        "Студия" to r.studio,
        "Жанры" to r.genres,
        "Источник" to r.source,
    ).filter { it.second.isNotBlank() }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                Poster(r.image, Modifier.width(140.dp).height(210.dp).clip(RoundedCornerShape(12.dp)), thumb = false)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(r.title, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                    if (r.titleOriginal.isNotBlank()) Text(r.titleOriginal, fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (r.grade > 0) Text("★ %.2f · %d голосов".format(r.grade, r.voteCount), fontSize = 13.sp, color = MaterialTheme.colorScheme.primary)
                    facts.forEach { (label, value) ->
                        Text("$label: $value", fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        item {
            FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = panel == 1, onClick = { panel = if (panel == 1) 0 else 1 }, label = { Text("💬 ${r.commentCount}") })
                FilterChip(selected = panel == 2, onClick = { panel = if (panel == 2) 0 else 2 }, label = { Text("🎞 Видео") })
                if (Auth.authorized) {
                    FilterChip(
                        selected = favorite,
                        onClick = {
                            requireAuth {
                                val next = !favorite
                                scope.launch {
                                    try { Api.setFavorite(r.id, next); favorite = next }
                                    catch (e: CancellationException) { throw e }
                                    catch (e: Exception) { toast(ctx, e.message) }
                                }
                            }
                        },
                        label = { Text(if (favorite) "♥ В избранном" else "♡ В избранное") },
                    )
                }
            }
        }
        when (panel) {
            1 -> item { Box(Modifier.padding(top = 12.dp)) { CommentsSection(r.id) } }
            2 -> item { Box(Modifier.padding(top = 12.dp)) { VideosSection(r.id) } }
        }

        // Страница одинакова на всех устройствах: список → оценка → описание → серии → кадры → связанное.
        if (Auth.authorized) {
            item { SectionTitle("Мой список") }
            item {
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listStatuses.filter { it.first != 0 }.forEach { (sid, label) ->
                        FilterChip(selected = listStatus == sid, onClick = {
                            val next = if (listStatus == sid) 0 else sid
                            val old = listStatus
                            scope.launch {
                                try { Api.setListStatus(r.id, old, next); listStatus = next }
                                catch (e: CancellationException) { throw e }
                                catch (e: Exception) { toast(ctx, e.message) }
                            }
                        }, label = { Text(label) })
                    }
                }
            }
            item { SectionTitle("Моя оценка") }
            item {
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    (1..5).forEach { n ->
                        FilterChip(selected = myVote == n, onClick = {
                            val next = if (myVote == n) 0 else n
                            scope.launch { runCatching { Api.vote(r.id, next) }.onSuccess { myVote = next } }
                        }, label = { Text("$n ★") })
                    }
                }
            }
        }
        if (r.description.isNotBlank()) {
            item { SectionTitle("Описание") }
            item { Text(r.description, Modifier.fillMaxWidth().padding(horizontal = 16.dp), fontSize = 14.sp) }
        }

        item { SectionTitle("Серии") }
        if (r.isPlayDisabled) item {
            Text("Просмотр этого релиза недоступен", Modifier.padding(horizontal = 16.dp), fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (!r.isPlayDisabled && dubbers.isNotEmpty()) {
            item { SectionTitle("Озвучка") }
            item {
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    dubbers.forEach { d ->
                        DubberChip(d, selected = d.id == dubber?.id, onClick = { dubber = d })
                    }
                }
            }
        }
        if (!r.isPlayDisabled && sources.isNotEmpty()) {
            item { SectionTitle("Источник") }
            item {
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    sources.forEach { s ->
                        FilterChip(selected = s.id == source?.id, onClick = { source = s },
                            label = { Text(if (s.episodesCount > 0) "${s.name} · ${s.episodesCount}" else s.name) })
                    }
                }
            }
        }
        if (!r.isPlayDisabled && episodes.isNotEmpty()) item { SectionTitle("Серии (${episodes.size})") }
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
                // Переносимая сетка (как на ПК); нажатие открывает галерею.
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    r.screenshotImages.forEachIndexed { i, u ->
                        Poster(u, Modifier.width(240.dp).height(135.dp).clip(RoundedCornerShape(10.dp)).clickable { galleryIndex = i })
                    }
                }
            }
        }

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

/** 1234 → «1,2 тыс.», 2 500 000 → «2,5 млн» — как счётчики просмотров в Anixart. */
internal fun compactCount(n: Int): String = when {
    n >= 1_000_000 -> "%.1f млн".format(java.util.Locale("ru"), n / 1_000_000.0).replace(",0 ", " ")
    n >= 10_000 -> "${n / 1000} тыс."
    n >= 1_000 -> "%.1f тыс.".format(java.util.Locale("ru"), n / 1000.0).replace(",0 ", " ")
    else -> n.toString()
}

/** Озвучка: логотип студии, название и сколько раз её смотрели (как в Anixart). */
@Composable
private fun DubberChip(d: Dubber, selected: Boolean, onClick: () -> Unit) {
    val p = pal
    val fg = if (selected) p.onAccent else p.text
    val sub = if (selected) p.onAccent.copy(alpha = 0.75f) else p.muted
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(14.dp),
        color = if (selected) p.accent else p.surface2,
        border = BorderStroke(1.dp, if (selected) p.accent else p.border),
    ) {
        Row(Modifier.padding(start = 8.dp, end = 12.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(36.dp).clip(CircleShape).background(p.surface), contentAlignment = Alignment.Center) {
                if (d.icon.isNotBlank()) {
                    // Логотипы часто прозрачные PNG — берём оригинал, а не JPEG-миниатюру.
                    Poster(d.icon, Modifier.fillMaxSize(), thumb = false)
                } else {
                    Text(d.name.take(1).uppercase(), color = p.muted, fontWeight = FontWeight.Bold, fontSize = 15.sp)
                }
            }
            Column(Modifier.padding(start = 10.dp)) {
                Text(d.name, color = fg, fontSize = 14.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.widthIn(max = 200.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Filled.Visibility, contentDescription = "Просмотры", tint = sub, modifier = Modifier.size(13.dp))
                    Text(" ${compactCount(d.viewCount)}", color = sub, fontSize = 12.sp)
                    if (d.episodesCount > 0) Text("  ·  ${d.episodesCount} эп.", color = sub, fontSize = 12.sp)
                }
            }
        }
    }
}

/** Полноэкранная галерея кадров (нажатие на кадр, как на ПК). */
@Composable
private fun ShotGallery(urls: List<String>, start: Int, onClose: () -> Unit) {
    var index by remember { mutableIntStateOf(start.coerceIn(0, (urls.size - 1).coerceAtLeast(0))) }
    Dialog(onDismissRequest = onClose) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Poster(urls[index], Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(12.dp)), thumb = false)
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(enabled = index > 0, onClick = { index-- }) { Text("‹ Назад") }
                Text("${index + 1} / ${urls.size}", color = pal.text)
                TextButton(enabled = index < urls.size - 1, onClick = { index++ }) { Text("Вперёд ›") }
                TextButton(onClick = onClose) { Text("Закрыть") }
            }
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
