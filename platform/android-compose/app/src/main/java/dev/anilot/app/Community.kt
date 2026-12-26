@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.ThumbDown
import androidx.compose.material.icons.filled.ThumbUp
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.ThumbDown
import androidx.compose.material.icons.outlined.ThumbUp
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Переход по маршруту NavHost из любого вложенного блока. */
val LocalNavigate = staticCompositionLocalOf<(String) -> Unit> { {} }

// ───────────────────────── Выпадающий список ─────────────────────────

/** Строка «название — текущее значение ▾»; по нажатию раскрывается список вариантов. */
@Composable
fun <T> DropdownRow(
    title: String,
    selected: T,
    options: List<Pair<T, String>>,
    modifier: Modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
    onSelect: (T) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box(modifier.fillMaxWidth()) {
        AniCard(Modifier.fillMaxWidth(), { open = true }) {
            Row(Modifier.padding(horizontal = 14.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), fontWeight = FontWeight.SemiBold)
                Text(
                    options.firstOrNull { it.first == selected }?.second ?: selected.toString(),
                    color = pal.accent, fontSize = 14.sp, maxLines = 1, overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 200.dp),
                )
                Icon(Icons.Filled.ArrowDropDown, contentDescription = null, tint = pal.muted)
            }
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { (value, label) ->
                DropdownMenuItem(
                    text = { Text(label, color = if (value == selected) pal.accent else pal.text) },
                    trailingIcon = { if (value == selected) Icon(Icons.Filled.Check, contentDescription = null, tint = pal.accent) },
                    onClick = { open = false; onSelect(value) },
                )
            }
        }
    }
}

// ───────────────────────── Рейтинг и списки ─────────────────────────

/** Рейтинг как в Anixart: оценка и число голосов, шкалы по звёздам, ниже — аватар и мои звёзды. */
@Composable
fun RatingBlock(r: Release, myVote: Int, avatar: String, onVote: (Int) -> Unit) {
    // Сервер отдаёт распределение на момент загрузки — учитываем только что поставленную оценку.
    val counts = intArrayOf(r.vote1Count, r.vote2Count, r.vote3Count, r.vote4Count, r.vote5Count)
    if (r.myVote != myVote) {
        if (r.myVote in 1..5 && counts[r.myVote - 1] > 0) counts[r.myVote - 1]--
        if (myVote in 1..5) counts[myVote - 1]++
    }
    val total = counts.sum()
    val grade = if (r.myVote == myVote || total == 0) r.grade
    else counts.withIndex().sumOf { (i, n) -> (i + 1) * n }.toDouble() / total

    AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(18.dp)) {
                Column(Modifier.widthIn(min = 96.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(if (grade > 0) "%.1f".format(grade) else "—", fontSize = 46.sp, fontWeight = FontWeight.Bold)
                    Text("${if (total > 0) total else r.voteCount} голосов", fontSize = 12.sp, color = pal.muted)
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    for (star in 5 downTo 1) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("$star", fontSize = 11.sp, color = pal.muted, modifier = Modifier.width(8.dp))
                            val share = if (total > 0) counts[star - 1].toFloat() / total else 0f
                            Box(Modifier.weight(1f).height(7.dp).clip(CircleShape).background(pal.surface2)) {
                                Box(Modifier.fillMaxWidth(share).height(7.dp).background(pal.accent))
                            }
                        }
                    }
                }
            }
            HorizontalDivider(color = pal.border)
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Poster(avatar, Modifier.size(40.dp).clip(CircleShape))
                Row(Modifier.weight(1f), horizontalArrangement = Arrangement.Center) {
                    for (n in 1..5) {
                        IconButton(onClick = { onVote(if (myVote == n) 0 else n) }) {
                            Icon(
                                if (n <= myVote) Icons.Filled.Star else Icons.Outlined.StarOutline,
                                contentDescription = "Оценка $n",
                                tint = if (n <= myVote) pal.accent else pal.muted,
                                modifier = Modifier.size(30.dp),
                            )
                        }
                    }
                }
            }
            if (!Auth.authorized) Text("Войдите в аккаунт, чтобы поставить оценку", fontSize = 12.sp, color = pal.muted)
        }
    }
}

/** «В списках»: общая шкала и число пользователей в каждом списке. */
@Composable
fun ListStatsBlock(r: Release, status: Int) {
    val names = listOf("Смотрю", "В планах", "Просмотрено", "Отложено", "Брошено")
    val colors = listOf(Color(0xFF43A047), Color(0xFF8E24AA), Color(0xFF1E88E5), Color(0xFFFFC107), Color(0xFFE53935))
    // Мой список мог измениться после загрузки страницы.
    val counts = listOf(r.watchingCount, r.planCount, r.completedCount, r.holdOnCount, r.droppedCount).mapIndexed { i, n ->
        (n - (if (r.profileListStatus == i + 1) 1 else 0) + (if (status == i + 1) 1 else 0)).coerceAtLeast(0)
    }
    AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(Modifier.fillMaxWidth().height(12.dp).clip(CircleShape).background(pal.surface2)) {
                counts.forEachIndexed { i, n -> if (n > 0) Box(Modifier.weight(n.toFloat()).height(12.dp).background(colors[i])) }
            }
            counts.forEachIndexed { i, n ->
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Box(Modifier.size(10.dp).clip(CircleShape).background(colors[i]))
                    Text(names[i], Modifier.weight(1f), fontSize = 14.sp)
                    Text("$n", fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                }
            }
        }
    }
}

// ───────────────────────── Комментарии ─────────────────────────

@Composable
fun CommentRow(c: Comment, onReply: (() -> Unit)? = null, onVote: ((Int) -> Unit)? = null) {
    val openProfile = LocalOpenProfile.current
    var revealed by remember(c.id) { mutableStateOf(false) }
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        Poster(c.profile?.avatar.orEmpty(), Modifier.size(38.dp).clip(CircleShape).clickable { c.profile?.id?.let(openProfile) })
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(c.profile?.login.orEmpty(), fontWeight = FontWeight.SemiBold, fontSize = 14.sp, maxLines = 1,
                    overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (c.timestamp > 0) Text(agoText(c.timestamp), fontSize = 12.sp, color = pal.muted)
                if (c.isEdited) Text("изменён", fontSize = 11.sp, color = pal.muted)
            }
            when {
                c.isDeleted -> Text("Комментарий удалён", fontSize = 14.sp, fontStyle = FontStyle.Italic, color = pal.muted)
                c.isSpoiler && !revealed -> Text("Спойлер — нажмите, чтобы показать", fontSize = 14.sp, color = pal.accent, modifier = Modifier.clickable { revealed = true })
                else -> Text(c.message, fontSize = 14.sp)
            }
            if (!c.isDeleted && (onReply != null || onVote != null)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    if (onReply != null) TextButton(onClick = onReply, contentPadding = PaddingValues(0.dp)) { Text("Ответить", fontSize = 12.sp, color = pal.muted) }
                    Spacer(Modifier.weight(1f))
                    if (onVote != null) {
                        IconButton(onClick = { onVote(1) }) {
                            Icon(if (c.vote == 1) Icons.Filled.ThumbUp else Icons.Outlined.ThumbUp, "Нравится",
                                tint = if (c.vote == 1) pal.success else pal.muted, modifier = Modifier.size(18.dp))
                        }
                        Text("${c.voteCount}", fontSize = 13.sp, fontWeight = FontWeight.Bold,
                            color = if (c.voteCount > 0) pal.success else if (c.voteCount < 0) pal.danger else pal.muted)
                        IconButton(onClick = { onVote(2) }) {
                            Icon(if (c.vote == 2) Icons.Filled.ThumbDown else Icons.Outlined.ThumbDown, "Не нравится",
                                tint = if (c.vote == 2) pal.danger else pal.muted, modifier = Modifier.size(18.dp))
                        }
                    }
                }
            }
        }
    }
}

private data class ReplyTarget(val parentId: Long, val profileId: Long, val login: String)

/** Отдельная страница комментариев: ветки с ответами, лайки / дизлайки и поле ввода внизу. */
@Composable
fun CommentsScreen(releaseId: Long, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var version by remember { mutableIntStateOf(0) }
    val paged = rememberPaged(releaseId to version) { Api.comments(releaseId, it) }
    val replies = remember { mutableStateMapOf<Long, List<Comment>>() }
    var reply by remember { mutableStateOf<ReplyTarget?>(null) }
    var text by rememberSaveable { mutableStateOf("") }
    var spoiler by rememberSaveable { mutableStateOf(false) }
    var sending by remember { mutableStateOf(false) }

    fun run(block: suspend () -> Unit) = scope.launch {
        try { block() } catch (e: CancellationException) { throw e } catch (e: Exception) { toast(ctx, e.message) }
    }

    fun vote(c: Comment, pressed: Int) {
        if (!Auth.authorized) { toast(ctx, "Войдите в аккаунт"); return }
        run {
            Api.commentVote(c.id, pressed)
            fun weight(v: Int) = when (v) { 1 -> 1; 2 -> -1; else -> 0 }
            // Повторное нажатие снимает голос.
            fun apply(old: Comment): Comment {
                if (old.id != c.id) return old
                val next = if (old.vote == pressed) 0 else pressed
                return old.copy(vote = next, voteCount = old.voteCount - weight(old.vote) + weight(next))
            }
            for (i in paged.items.indices) paged.items[i] = apply(paged.items[i])
            replies.keys.toList().forEach { key -> replies[key] = replies[key].orEmpty().map { apply(it) } }
        }
    }

    fun answer(c: Comment, parent: Long) {
        if (!Auth.authorized) toast(ctx, "Войдите в аккаунт")
        else reply = ReplyTarget(parent, c.profile?.id ?: 0, c.profile?.login.orEmpty())
    }

    fun send() {
        val message = text.trim()
        val target = reply
        sending = true
        scope.launch {
            try {
                Api.replyComment(releaseId, message, spoiler, target?.parentId ?: 0, target?.profileId ?: 0)
                text = ""; spoiler = false; reply = null
                if (target != null) replies[target.parentId] = Api.commentReplies(target.parentId) else version++
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { toast(ctx, e.message) }
            finally { sending = false }
        }
    }

    Column(Modifier.fillMaxSize().imePadding()) {
        ScreenBar("Комментарии", onBack)
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            // Комментарий может повториться на соседней странице: одинаковый ключ уронил бы список.
            items(paged.items.distinctBy { it.id }, key = { it.id }) { c ->
                AniCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        CommentRow(c, onReply = { answer(c, c.id) }, onVote = { vote(c, it) })
                        val list = replies[c.id]
                        val count = maxOf(c.replyCount, list?.size ?: 0)
                        if (count > 0) TextButton(
                            onClick = { if (list != null) replies.remove(c.id) else run { replies[c.id] = Api.commentReplies(c.id) } },
                            modifier = Modifier.padding(start = 40.dp),
                        ) { Text(if (list == null) "Показать ответы ($count)" else "Скрыть ответы", fontSize = 12.sp) }
                        list?.forEach { r ->
                            Box(Modifier.padding(start = 28.dp)) { CommentRow(r, onReply = { answer(r, c.id) }, onVote = { vote(r, it) }) }
                        }
                    }
                }
            }
            item {
                if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                    Text("Комментариев пока нет — будьте первым", Modifier.fillMaxWidth().padding(32.dp), color = pal.muted)
                } else PagedFooter(paged)
            }
        }
        Column(Modifier.fillMaxWidth().background(pal.surface).padding(horizontal = 12.dp, vertical = 8.dp)) {
            if (!Auth.authorized) {
                Text("Войдите в аккаунт, чтобы писать комментарии и голосовать", fontSize = 12.sp, color = pal.muted)
            } else {
                reply?.let {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text("Ответ пользователю ${it.login}", Modifier.weight(1f), fontSize = 12.sp, color = pal.accent)
                        IconButton(onClick = { reply = null }) { Icon(Icons.Filled.Close, "Отменить ответ", tint = pal.muted) }
                    }
                }
                FilterChip(selected = spoiler, onClick = { spoiler = !spoiler }, label = { Text("Спойлер", fontSize = 12.sp) })
                Row(verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        text, { text = it }, Modifier.weight(1f), maxLines = 5,
                        placeholder = { Text(if (reply == null) "Написать комментарий" else "Написать ответ") },
                    )
                    IconButton(enabled = !sending && text.isNotBlank(), onClick = { send() }) {
                        Icon(Icons.AutoMirrored.Filled.Send, "Отправить", tint = if (text.isNotBlank()) pal.accent else pal.muted)
                    }
                }
            }
        }
    }
}

/** Превью на странице релиза: несколько комментариев и переход на отдельную страницу. */
@Composable
fun CommentsPreview(releaseId: Long, count: Int) {
    val navigate = LocalNavigate.current
    var items by remember { mutableStateOf<List<Comment>>(emptyList()) }
    LaunchedEffect(releaseId) {
        try { items = Api.comments(releaseId, 0).items.take(3) }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { }
    }
    AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            items.forEach { CommentRow(it) }
            AniButton(if (count > 0) "Все комментарии ($count)" else "Написать комментарий", Modifier.fillMaxWidth(), primary = false) {
                navigate("comments/$releaseId")
            }
        }
    }
}

// ───────────────────────── Мои комментарии и коллекции ─────────────────────────

@Composable
fun UserCommentsScreen(profileId: Long, onBack: () -> Unit) {
    val navigate = LocalNavigate.current
    var kind by rememberSaveable { mutableStateOf("release") }
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Комментарии", onBack)
        Row(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("release" to "К релизам", "collection" to "К коллекциям", "article" to "К записям").forEach { (k, label) ->
                FilterChip(selected = kind == k, onClick = { kind = k }, label = { Text(label) })
            }
        }
        val paged = rememberPaged(profileId to kind) { Api.profileComments(profileId, kind, it) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            items(paged.items) { c ->
                val target = c.release?.let { it.titleRu.ifBlank { "Релиз" } to "release/${it.id}" }
                    ?: c.collection?.let { it.title.ifBlank { "Коллекция" } to "collection/${it.id}" }
                    ?: c.article?.let { "Открыть запись" to "article/${it.id}" }
                AniCard(Modifier.fillMaxWidth(), target?.let { t -> { navigate(t.second) } }) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        target?.let { Text("${it.first} ›", color = pal.accent, fontWeight = FontWeight.Bold, fontSize = 14.sp) }
                        CommentRow(c)
                    }
                }
            }
            item {
                if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                    Text("Комментариев пока нет", Modifier.fillMaxWidth().padding(32.dp), color = pal.muted)
                } else PagedFooter(paged)
            }
        }
    }
}

@Composable
fun CollectionsScreen(profileId: Long, onBack: () -> Unit) {
    val navigate = LocalNavigate.current
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Коллекции", onBack)
        val paged = rememberPaged(profileId) { Api.profileCollections(profileId, it) }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            items(paged.items) { c ->
                AniCard(Modifier.fillMaxWidth(), { navigate("collection/${c.id}") }) {
                    Column {
                        if (c.image.isNotBlank()) Poster(c.image, Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(12.dp)))
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text(c.title, fontWeight = FontWeight.Bold, fontSize = 16.sp)
                            if (c.description.isNotBlank()) Text(c.description, fontSize = 13.sp, color = pal.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            Text("${c.releaseCount} аниме · ♥ ${c.favoritesCount} · 💬 ${c.commentCount}" + if (c.isPrivate) " · приватная" else "",
                                fontSize = 12.sp, color = pal.muted)
                        }
                    }
                }
            }
            item {
                if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                    Text("Коллекций пока нет", Modifier.fillMaxWidth().padding(32.dp), color = pal.muted)
                } else PagedFooter(paged)
            }
        }
    }
}

@Composable
fun CollectionScreen(id: Long, onBack: () -> Unit, onOpen: (Long) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Коллекция", onBack)
        PagedReleases(id, onOpen) { Api.collectionReleases(id, it) }
    }
}
