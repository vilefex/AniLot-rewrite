@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridItemSpanScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.foundation.border
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Переходы, нужные из любого места (комментарии, статьи, друзья): профиль, канал, статья. */
val LocalOpenProfile = staticCompositionLocalOf<(Long) -> Unit> { {} }
val LocalOpenChannel = staticCompositionLocalOf<(Long) -> Unit> { {} }

fun agoText(ts: Long): String {
    if (ts <= 0) return ""
    val d = (System.currentTimeMillis() / 1000 - ts).coerceAtLeast(0)
    return when {
        d < 90 -> "только что"
        d < 3600 -> "${d / 60} мин назад"
        d < 86400 -> "${d / 3600} ч назад"
        d < 86400 * 30 -> "${d / 86400} дн. назад"
        else -> dateText(ts)
    }
}

fun dateText(ts: Long): String =
    java.text.SimpleDateFormat("dd.MM.yyyy", java.util.Locale.getDefault()).format(java.util.Date(ts * 1000))

fun watchTimeText(seconds: Long): String {
    val hours = seconds / 3600
    return if (hours >= 24) "${hours / 24} д ${hours % 24} ч" else "$hours ч"
}

// ───────────────────────── Каталог (кнопка «Все» на главной) ─────────────────────────

private val catalogTitles = mapOf(
    "ongoing" to "Онгоинги", "announced" to "Анонсы", "finished" to "Вышедшее",
    "popular" to "Популярное", "movies" to "Фильмы", "ova" to "OVA",
)

@Composable
fun CatalogScreen(kind: String, onBack: () -> Unit, onOpen: (Long) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        ScreenBar(catalogTitles[kind] ?: "Каталог", onBack)
        PagedReleases(kind, onOpen) { Api.catalog(kind, it) }
    }
}

// ───────────────────────── Лента, статьи, каналы ─────────────────────────

@Composable
fun FeedScreen(onOpenArticle: (Long) -> Unit) {
    val openChannel = LocalOpenChannel.current
    // 0 — подписки, 1 — свежее, 2 — каналы
    var mode by rememberSaveable { mutableIntStateOf(if (Auth.authorized) 0 else 1) }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = mode == 0, onClick = { mode = 0 }, label = { Text("Подписки") })
            FilterChip(selected = mode == 1, onClick = { mode = 1 }, label = { Text("Свежее") })
            FilterChip(selected = mode == 2, onClick = { mode = 2 }, label = { Text("Каналы") })
        }
        if (mode == 2) {
            ChannelsList(openChannel)
        } else {
            val latest = mode == 1
            val paged = rememberPaged(latest) { Api.feed(it, latest) }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 12.dp)) {
                items(paged.items) { a -> ArticleCard(a) { onOpenArticle(a.id) } }
                item { PagedFooter(paged) }
            }
        }
    }
}

@Composable
private fun ChannelsList(onOpen: (Long) -> Unit) {
    var recommended by rememberSaveable { mutableStateOf(!Auth.authorized) }
    Column(Modifier.fillMaxSize()) {
        if (Auth.authorized) Row(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = !recommended, onClick = { recommended = false }, label = { Text("Мои подписки") })
            FilterChip(selected = recommended, onClick = { recommended = true }, label = { Text("Рекомендуемые") })
        }
        val paged = rememberPaged(recommended) { if (recommended) Api.channelsRecommended(it) else Api.channelsSubscribed(it) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 12.dp)) {
            items(paged.items) { c ->
                AniCard(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), { onOpen(c.id) }) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Poster(c.avatar, Modifier.size(48.dp).clip(CircleShape))
                        Column(Modifier.weight(1f)) {
                            Text(if (c.isVerified) "${c.title} ✔" else c.title, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text("${c.subscriberCount} подписчиков · ${c.articleCount} статей", fontSize = 12.sp, color = pal.muted)
                        }
                    }
                }
            }
            item { PagedFooter(paged) }
        }
    }
}

@Composable
fun ChannelScreen(id: Long, onBack: () -> Unit, onOpenArticle: (Long) -> Unit) {
    val openProfile = LocalOpenProfile.current
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Канал", onBack)
        Loader(id, { Api.channel(id) }) { ch ->
            var subscribed by remember { mutableStateOf(ch.isSubscribed) }
            var busy by remember { mutableStateOf(false) }
            val paged = rememberPaged(id) { Api.channelArticles(id, it) }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 16.dp)) {
                item {
                    AniCard(Modifier.fillMaxWidth().padding(12.dp)) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                Poster(ch.avatar, Modifier.size(64.dp).clip(CircleShape))
                                Column {
                                    Text(if (ch.isVerified) "${ch.title} ✔" else ch.title, fontWeight = FontWeight.Bold, fontSize = 18.sp)
                                    Text("${ch.subscriberCount} подписчиков · ${ch.articleCount} статей", fontSize = 12.sp, color = pal.muted)
                                }
                            }
                            if (ch.description.isNotBlank()) Text(ch.description, fontSize = 14.sp)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                AniButton(if (subscribed) "Вы подписаны" else "Подписаться", primary = !subscribed, enabled = !busy) {
                                    if (!Auth.authorized) { toast(ctx, "Войдите в аккаунт на вкладке «Профиль»"); return@AniButton }
                                    busy = true
                                    scope.launch {
                                        try { Api.channelSubscribe(id, !subscribed); subscribed = !subscribed }
                                        catch (e: CancellationException) { throw e }
                                        catch (e: Exception) { toast(ctx, e.message) }
                                        finally { busy = false }
                                    }
                                }
                                if (ch.blogProfileId > 0) AniButton("Профиль автора", primary = false) { openProfile(ch.blogProfileId) }
                            }
                        }
                    }
                }
                items(paged.items) { a -> ArticleCard(a) { onOpenArticle(a.id) } }
                item {
                    if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                        Text("В канале пока нет статей", Modifier.fillMaxWidth().padding(24.dp), color = pal.muted)
                    } else PagedFooter(paged)
                }
            }
        }
    }
}

@Composable
fun ArticleScreen(id: Long, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val openProfile = LocalOpenProfile.current
    val openChannel = LocalOpenChannel.current
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Статья", onBack)
        Loader(id, { Api.article(id) }) { a ->
            var vote by remember { mutableIntStateOf(a.vote) }
            var votes by remember { mutableIntStateOf(a.voteCount) }
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        a.channel?.takeIf { it.id > 0 }?.let { c ->
                            FilterChip(selected = false, onClick = { openChannel(c.id) }, label = { Text(c.title.ifBlank { "Канал" }) })
                        }
                        a.author?.takeIf { it.id > 0 }?.let { p ->
                            FilterChip(selected = false, onClick = { openProfile(p.id) }, label = { Text(p.login) })
                        }
                        if (a.creationDate > 0) Text(agoText(a.creationDate), fontSize = 12.sp, color = pal.muted)
                    }
                }
                items(a.blocks) { b ->
                    when (b.type) {
                        "header" -> Text(b.text, style = if (b.level <= 2) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                        "quote" -> Column(Modifier.border(BorderStroke(0.dp, androidx.compose.ui.graphics.Color.Transparent)).padding(start = 12.dp)) {
                            Text(b.text, fontStyle = FontStyle.Italic)
                            if (b.caption.isNotBlank()) Text("— ${b.caption}", fontSize = 12.sp, color = pal.muted)
                        }
                        "list" -> Column {
                            b.items.forEachIndexed { i, t -> Text((if (b.ordered) "${i + 1}. " else "• ") + t, Modifier.padding(vertical = 2.dp)) }
                        }
                        "media" -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            b.urls.forEach { Poster(it, Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp)), thumb = false) }
                        }
                        "embed" -> TextButton(onClick = { Players.openUrl(ctx, b.url) }) { Text(b.title.ifBlank { b.url }, maxLines = 1) }
                        "delimiter" -> HorizontalDivider()
                        else -> Text(b.text)
                    }
                }
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        suspend fun send(v: Int) {
                            try {
                                Api.articleVote(id, v)
                                if (vote == 1) votes--
                                if (v == 1) votes++
                                vote = v
                            } catch (e: CancellationException) { throw e }
                            catch (e: Exception) { toast(ctx, e.message) }
                        }
                        FilterChip(selected = vote == 1, onClick = {
                            if (!Auth.authorized) toast(ctx, "Войдите в аккаунт") else scope.launch { send(if (vote == 1) 0 else 1) }
                        }, label = { Text("▲ $votes") })
                        FilterChip(selected = vote == 2, onClick = {
                            if (!Auth.authorized) toast(ctx, "Войдите в аккаунт") else scope.launch { send(if (vote == 2) 0 else 2) }
                        }, label = { Text("▼") })
                    }
                }
                item { SectionTitle("Комментарии (${a.commentCount})", Modifier.padding(start = 0.dp)) }
                item { ArticleComments(id) }
            }
        }
    }
}

@Composable
private fun ArticleComments(articleId: Long) {
    val openProfile = LocalOpenProfile.current
    val paged = rememberPaged(articleId) { Api.articleComments(articleId, it) }
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        paged.items.filter { !it.isDeleted }.forEach { c ->
            Column {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(c.profile?.login.orEmpty(), Modifier.clickable { c.profile?.id?.let(openProfile) }, fontWeight = FontWeight.SemiBold, fontSize = 13.sp, color = pal.accent)
                    if (c.timestamp > 0) Text(agoText(c.timestamp), fontSize = 12.sp, color = pal.muted)
                }
                Text(if (c.isSpoiler) "[спойлер] ${c.message}" else c.message, fontSize = 14.sp)
            }
        }
        if (paged.hasNext || paged.error != null) PagedFooter(paged)
        else if (paged.items.isEmpty()) Text("Комментариев пока нет", color = pal.muted)
    }
}

// ───────────────────────── Профиль ─────────────────────────

@Composable
fun ProfileScreen(id: Long?, onBack: (() -> Unit)?, onAccount: () -> Unit = {}, onFriends: (Long) -> Unit = {}, onOpen: (Long) -> Unit = {}) {
    if (id == null && !Auth.authorized) {
        Column(Modifier.fillMaxSize()) {
            if (onBack != null) ScreenBar("Профиль", onBack)
            LoginScreen()
        }
        return
    }
    val pid = id ?: Auth.info.profileId
    Column(Modifier.fillMaxSize()) {
        if (onBack != null) ScreenBar("Профиль", onBack)
        Loader(pid, { Api.profile(pid) }) { p -> ProfileBody(p, id == null || p.isMe, onAccount, onFriends, onOpen) }
    }
}

@Composable
private fun ProfileBody(p: Profile, isMe: Boolean, onAccount: () -> Unit, onFriends: (Long) -> Unit, onOpen: (Long) -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var friendStatus by remember { mutableStateOf(p.friendStatus) }
    val navigate = LocalNavigate.current
    var busy by remember { mutableStateOf(false) }
    // 1..5 — списки, 0 — оценки
    var which by rememberSaveable { mutableIntStateOf(1) }
    val lists = listOf(1 to "Смотрю", 2 to "В планах", 3 to "Просмотрено", 4 to "Отложено", 5 to "Брошено", 0 to "Оценки")
    val paged = rememberPaged(listOf(p.id, which)) { page ->
        if (which == 0) Api.profileVotes(p.id, page) else Api.profileList(p.id, which, page)
    }
    val span: LazyGridItemSpanScope.() -> GridItemSpan = { GridItemSpan(maxLineSpan) }

    LazyVerticalGrid(
        columns = GridCells.Adaptive(112.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item(span = span) {
            AniCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Poster(p.avatar, Modifier.size(84.dp).clip(CircleShape))
                        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(p.login, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                            if (p.status.isNotBlank()) Text(p.status, color = pal.muted, maxLines = 3, fontSize = 13.sp)
                            val seen = if (p.isOnline) "в сети" else if (p.lastActivityTime > 0) "был(а) ${agoText(p.lastActivityTime)}" else ""
                            if (seen.isNotEmpty()) Text(seen, fontSize = 12.sp, color = if (p.isOnline) pal.success else pal.muted)
                            if (p.registerDate > 0) Text("На сайте с ${dateText(p.registerDate)}", fontSize = 12.sp, color = pal.muted)
                            if (p.isBanned) Text("Аккаунт заблокирован", fontSize = 12.sp, color = pal.danger)
                        }
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                        if (isMe) {
                            AniButton("Аккаунт", primary = false, onClick = onAccount)
                        } else if (p.isBlocked || p.isMeBlocked) {
                            Text("Действия недоступны: один из вас заблокировал другого", fontSize = 12.sp, color = pal.muted)
                        } else {
                            val (label, primary) = when (friendStatus) {
                                0 -> "Отменить заявку" to false
                                1 -> "Принять заявку" to true
                                2 -> "Убрать из друзей" to false
                                else -> "Добавить в друзья" to true
                            }
                            AniButton(if (busy) "Подождите…" else label, primary = primary, enabled = !busy) {
                                if (!Auth.authorized) { toast(ctx, "Войдите в аккаунт"); return@AniButton }
                                busy = true
                                val send = friendStatus == null || friendStatus == 1
                                scope.launch {
                                    try { friendStatus = Api.friendRequest(p.id, send) }
                                    catch (e: CancellationException) { throw e }
                                    catch (e: Exception) { toast(ctx, e.message) }
                                    finally { busy = false }
                                }
                            }
                        }
                        AniButton("Друзья · ${p.friendCount}", primary = false) { onFriends(p.id) }
                    }
                }
            }
        }
        item(span = span) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                val stats = buildList {
                    add(p.watchedEpisodeCount.toString() to "серий просмотрено")
                    add(watchTimeText(p.watchedTime) to "время просмотра")
                    add(p.commentCount.toString() to "комментариев")
                    add(p.collectionCount.toString() to "коллекций")
                    if (p.favoriteCount > 0) add(p.favoriteCount.toString() to "в избранном")
                }
                stats.chunked(2).forEach { row ->
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { (value, label) ->
                            val target = when (label) {
                                "комментариев" -> "user-comments/${p.id}"
                                "коллекций" -> "collections/${p.id}"
                                else -> null
                            }
                            AniCard(Modifier.weight(1f), target?.let { t -> { navigate(t) } }) {
                                Column(Modifier.padding(12.dp).fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                                    Text(value, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                                    Text(if (target != null) "$label ›" else label, fontSize = 12.sp, color = if (target != null) pal.accent else pal.muted, maxLines = 1)
                                }
                            }
                        }
                        if (row.size == 1) Box(Modifier.weight(1f))
                    }
                }
            }
        }
        if (p.socials.isNotEmpty()) item(span = span) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                p.socials.forEach { (name, value) ->
                    FilterChip(selected = false, onClick = {
                        Players.copy(ctx, value)
                        toast(ctx, "Скопировано: $value")
                    }, label = { Text(name) })
                }
            }
        }
        if (p.history.isNotEmpty()) {
            item(span = span) { SectionTitle("Недавно смотрел", Modifier.padding(start = 0.dp)) }
            item(span = span) { ReleaseStrip(p.history, onOpen) }
        }
        item(span = span) { SectionTitle(if (isMe) "Мои списки" else "Списки", Modifier.padding(start = 0.dp)) }
        item(span = span) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.horizontalScroll(rememberScrollState())) {
                lists.forEach { (sid, label) ->
                    FilterChip(selected = which == sid, onClick = { which = sid }, label = { Text(label) })
                }
            }
        }
        items(paged.items) { r -> ReleaseCard(r) { onOpen(r.id) } }
        item(span = span) {
            if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                Text("Здесь пока пусто (или пользователь скрыл список)", Modifier.fillMaxWidth().padding(24.dp), color = pal.muted)
            } else PagedFooter(paged)
        }
    }
}

@Composable
fun FriendsScreen(id: Long, onBack: () -> Unit) {
    val openProfile = LocalOpenProfile.current
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Друзья", onBack)
        val paged = rememberPaged(id) { Api.friends(id, it) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 12.dp)) {
            items(paged.items) { f ->
                AniCard(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), { openProfile(f.id) }) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box { Poster(f.avatar, Modifier.size(44.dp).clip(CircleShape)) }
                        Column(Modifier.weight(1f)) {
                            Text(f.login, fontWeight = FontWeight.SemiBold)
                            if (f.status.isNotBlank()) Text(f.status, fontSize = 12.sp, color = pal.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        if (f.isOnline) Box(Modifier.size(8.dp).clip(CircleShape).background(pal.success))
                    }
                }
            }
            item {
                if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                    Text("Друзей пока нет", Modifier.fillMaxWidth().padding(24.dp), color = pal.muted)
                } else PagedFooter(paged)
            }
        }
    }
}
