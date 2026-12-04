@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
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
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Casino
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.DateRange
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

fun toast(ctx: android.content.Context, msg: String?) {
    Toast.makeText(ctx, msg ?: "Ошибка", Toast.LENGTH_LONG).show()
}

// ───────────────────────── Главная ─────────────────────────

@Composable
fun HomeScreen(onOpen: (Long) -> Unit, onSchedule: () -> Unit) {
    val scope = rememberCoroutineScope()
    val ctx = LocalContext.current
    val sections = listOf(
        "ongoing" to "Онгоинги", "announced" to "Анонсы", "popular" to "Популярное",
        "finished" to "Вышедшее", "movies" to "Фильмы", "ova" to "OVA",
    )
    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
        item {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("AniLot", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
                Spacer(Modifier.weight(1f))
                IconButton(onClick = onSchedule) { Icon(Icons.Filled.DateRange, "Расписание") }
                IconButton(onClick = {
                    scope.launch {
                        try { onOpen(Api.randomRelease().id) }
                        catch (e: CancellationException) { throw e }
                        catch (e: Exception) { toast(ctx, e.message) }
                    }
                }) { Icon(Icons.Filled.Casino, "Случайное") }
            }
        }
        if (Auth.authorized) item { ReleaseRow("Рекомендации", "rec", onOpen) { Api.recommendations().items } }
        items(sections) { (kind, label) -> ReleaseRow(label, kind, onOpen) { Api.catalog(kind).items } }
    }
}

@Composable
fun ReleaseRow(title: String, key: Any, onOpen: (Long) -> Unit, load: suspend () -> List<Release>) {
    Column {
        SectionTitle(title)
        Loader(key, load, Modifier.fillMaxWidth().height(230.dp)) { list -> ReleaseStrip(list, onOpen) }
    }
}

@Composable
fun ReleaseStrip(list: List<Release>, onOpen: (Long) -> Unit) {
    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
        items(list) { r -> ReleaseCard(r, Modifier.width(120.dp)) { onOpen(r.id) } }
    }
}

@Composable
fun ScheduleScreen(onBack: () -> Unit, onOpen: (Long) -> Unit) {
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Расписание", onBack)
        Loader("schedule", { Api.schedule() }) { days ->
            var sel by rememberSaveable { mutableIntStateOf(0) }
            Column {
                ScrollableTabRow(selectedTabIndex = sel, edgePadding = 8.dp) {
                    days.forEachIndexed { i, d -> Tab(selected = sel == i, onClick = { sel = i }, text = { Text(d.label) }) }
                }
                val dayItems = days.getOrNull(sel)?.items.orEmpty()
                LazyVerticalGrid(
                    columns = GridCells.Adaptive(112.dp),
                    contentPadding = PaddingValues(12.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    items(dayItems.size) { i -> ReleaseCard(dayItems[i]) { onOpen(dayItems[i].id) } }
                }
            }
        }
    }
}

// ───────────────────────── Поиск ─────────────────────────

@Composable
fun SearchScreen(onOpen: (Long) -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    var submitted by rememberSaveable { mutableStateOf("") }
    var history by remember { mutableStateOf(emptyList<String>()) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(submitted) { history = runCatching { Api.searchHistory() }.getOrDefault(emptyList()) }

    Column(Modifier.fillMaxSize()) {
        OutlinedTextField(
            value = text,
            onValueChange = { text = it },
            modifier = Modifier.fillMaxWidth().padding(12.dp),
            placeholder = { Text("Поиск аниме") },
            singleLine = true,
            leadingIcon = { Icon(Icons.Filled.Search, null) },
            trailingIcon = {
                if (text.isNotEmpty()) IconButton(onClick = { text = ""; submitted = "" }) { Icon(Icons.Filled.Clear, "Очистить") }
            },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { submitted = text.trim() }),
            shape = RoundedCornerShape(14.dp),
        )
        if (submitted.isBlank()) {
            LazyColumn {
                if (history.isNotEmpty()) item {
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("История", style = MaterialTheme.typography.titleSmall)
                        Spacer(Modifier.weight(1f))
                        TextButton(onClick = { scope.launch { Api.clearSearchHistory(); history = emptyList() } }) { Text("Очистить") }
                    }
                }
                items(history) { q ->
                    Text(q, Modifier.fillMaxWidth().clickable { text = q; submitted = q }.padding(horizontal = 16.dp, vertical = 12.dp))
                    HorizontalDivider()
                }
            }
        } else {
            PagedReleases(submitted, onOpen) { Api.search(submitted, it) }
        }
    }
}

// ───────────────────────── Закладки ─────────────────────────

@Composable
fun BookmarksScreen(onOpen: (Long) -> Unit, onLogin: () -> Unit) {
    if (!Auth.authorized) {
        EmptyState("Войдите в аккаунт Anixart, чтобы увидеть списки, избранное и историю", "Войти", onLogin)
        return
    }
    val tabs = listOf(1 to "Смотрю", 2 to "В планах", 3 to "Просмотрено", 4 to "Отложено", 5 to "Брошено", 6 to "Избранное", 7 to "История")
    var sel by rememberSaveable { mutableIntStateOf(1) }
    Column(Modifier.fillMaxSize()) {
        ScrollableTabRow(selectedTabIndex = sel - 1, edgePadding = 8.dp) {
            tabs.forEach { (id, label) -> Tab(selected = sel == id, onClick = { sel = id }, text = { Text(label) }) }
        }
        PagedReleases(sel, onOpen) { p ->
            when (sel) {
                in 1..5 -> Api.myList(sel, p)
                6 -> Api.favorites(p)
                else -> Api.history(p)
            }
        }
    }
}

// ───────────────────────── Лента ─────────────────────────

@Composable
fun FeedScreen(onOpenArticle: (Long) -> Unit) {
    var latest by rememberSaveable { mutableStateOf(!Auth.authorized) }
    val paged = rememberPaged(latest) { Api.feed(it, latest) }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 12.dp)) {
        item {
            Row(Modifier.padding(horizontal = 12.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = !latest, onClick = { latest = false }, label = { Text("Подписки") })
                FilterChip(selected = latest, onClick = { latest = true }, label = { Text("Свежее") })
            }
        }
        items(paged.items) { a -> ArticleCard(a) { onOpenArticle(a.id) } }
        item { PagedFooter(paged) }
    }
}

@Composable
fun ArticleCard(a: Article, onClick: () -> Unit) {
    Card(onClick = onClick, modifier = Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)) {
        Column {
            a.firstImage?.let { Poster(it, Modifier.fillMaxWidth().aspectRatio(16f / 9f)) }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val who = listOfNotNull(a.channel?.title?.ifBlank { null }, a.author?.login?.ifBlank { null }).joinToString(" · ")
                if (who.isNotEmpty()) Text(who, fontSize = 12.sp, color = MaterialTheme.colorScheme.primary)
                Text(a.preview, maxLines = 6, overflow = TextOverflow.Ellipsis, fontSize = 14.sp)
                Text("▲ ${a.voteCount}   💬 ${a.commentCount}", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
}

@Composable
fun ArticleScreen(id: Long, onBack: () -> Unit) {
    val ctx = LocalContext.current
    Column(Modifier.fillMaxSize()) {
        ScreenBar("Статья", onBack)
        Loader(id, { Api.article(id) }) { a ->
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                items(a.blocks) { b ->
                    when (b.type) {
                        "header" -> Text(b.text, style = if (b.level <= 2) MaterialTheme.typography.titleLarge else MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
                        "quote" -> Column(Modifier.border(BorderStroke(0.dp, Color.Transparent)).padding(start = 12.dp)) {
                            Text(b.text, fontStyle = androidx.compose.ui.text.font.FontStyle.Italic)
                            if (b.caption.isNotBlank()) Text("— ${b.caption}", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
            }
        }
    }
}

// ───────────────────────── Профиль и вход ─────────────────────────

@Composable
fun ProfileScreen(id: Long?, onBack: (() -> Unit)?) {
    if (id == null && !Auth.authorized) {
        LoginScreen()
        return
    }
    val pid = id ?: Auth.info.profileId
    val scope = rememberCoroutineScope()
    Column(Modifier.fillMaxSize()) {
        if (onBack != null) ScreenBar("Профиль", onBack)
        Loader(pid, { Api.profile(pid) }) { p ->
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                item {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                        Poster(p.avatar, Modifier.size(84.dp).clip(CircleShape))
                        Column {
                            Text(p.login, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                            if (p.status.isNotBlank()) Text(p.status, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 3)
                        }
                    }
                }
                item {
                    val stats = listOf(
                        "Смотрю" to p.watchingCount, "В планах" to p.planCount, "Просмотрено" to p.completedCount,
                        "Отложено" to p.holdOnCount, "Брошено" to p.droppedCount, "Друзья" to p.friendCount,
                    )
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        stats.chunked(3).forEach { row ->
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                row.forEach { (label, n) ->
                                    Card(Modifier.weight(1f)) {
                                        Column(Modifier.padding(12.dp).fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                                            Text("$n", style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                                            Text(label, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                item {
                    val hours = p.watchedTime / 3600
                    Text("Просмотрено серий: ${p.watchedEpisodeCount} · Время: $hours ч · Комментариев: ${p.commentCount}", color = MaterialTheme.colorScheme.onSurfaceVariant, fontSize = 13.sp)
                }
                if (id == null) item {
                    OutlinedButton(onClick = { scope.launch { Api.signOut(); Auth.refresh() } }, modifier = Modifier.fillMaxWidth()) { Text("Выйти") }
                }
            }
        }
    }
}

@Composable
fun LoginScreen() {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var login by rememberSaveable { mutableStateOf("") }
    var pass by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    var saved by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(Unit) { saved = runCatching { Api.savedAccounts() }.getOrDefault(emptyList()) }

    fun submit(block: suspend () -> SessionInfo) {
        busy = true; error = null
        scope.launch {
            try { Auth.info = block() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = e.message ?: "Не удалось войти" }
            finally { busy = false }
        }
    }

    Column(
        Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
    ) {
        Text("AniLot", style = MaterialTheme.typography.displaySmall, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
        Text("Вход в аккаунт Anixart", color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (saved.isNotEmpty()) {
            Text("Сохранённые аккаунты", style = MaterialTheme.typography.labelLarge)
            Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                saved.forEach { name ->
                    FilterChip(selected = false, enabled = !busy, onClick = { submit { Api.signInSaved(name) } }, label = { Text(name) })
                }
            }
        }
        OutlinedTextField(login, { login = it }, Modifier.fillMaxWidth(), label = { Text("Логин или e-mail") }, singleLine = true)
        OutlinedTextField(
            pass, { pass = it }, Modifier.fillMaxWidth(), label = { Text("Пароль") }, singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
        )
        error?.let { Text(it, color = MaterialTheme.colorScheme.error, fontSize = 13.sp) }
        Button(
            onClick = { submit { Api.signIn(login, pass) } },
            enabled = !busy && login.isNotBlank() && pass.isNotBlank(),
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) { Text(if (busy) "Входим…" else "Войти") }
        Text("Без входа доступны каталог, поиск и просмотр.", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

// ───────────────────────── Настройки ─────────────────────────

@Composable
fun SettingsScreen() {
    val s = Prefs.settings
    val scope = rememberCoroutineScope()
    val ctx = LocalContext.current
    var version by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { version = runCatching { Api.version() }.getOrDefault("") }
    fun set(key: String, json: String) { scope.launch { runCatching { Prefs.set(key, json) } } }

    val accents = listOf(0xFF8A1FL, 0xE53935L, 0xEC407AL, 0x8E24AAL, 0x3F51B5L, 0x039BE5L, 0x00ACC1L, 0x43A047L)
    val players = listOf("Mpv" to "mpv-android", "Vlc" to "VLC", "System" to "Системный выбор", "CopyLink" to "Скопировать ссылку")
    val qualities = listOf("1080", "720", "480", "360", "auto")

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item { Text("Настройки", Modifier.padding(16.dp), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold) }

        item { SectionTitle("Оформление") }
        item {
            Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                FilterChip(selected = s.theme != "Light", onClick = { set("theme", "\"Dark\"") }, label = { Text("Тёмная") })
                FilterChip(selected = s.theme == "Light", onClick = { set("theme", "\"Light\"") }, label = { Text("Светлая") })
            }
        }
        item {
            Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                accents.forEach { c ->
                    Box(
                        Modifier.size(34.dp).clip(CircleShape).background(Color(0xFF000000 or c))
                            .border(if (s.accent == c) 3.dp else 0.dp, MaterialTheme.colorScheme.onSurface, CircleShape)
                            .clickable { set("accent", c.toString()) },
                    )
                }
            }
        }

        item { SectionTitle("Видеоплеер") }
        items(players) { (id, label) ->
            Row(Modifier.fillMaxWidth().clickable { set("player", "\"$id\"") }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                RadioButton(selected = s.player == id, onClick = { set("player", "\"$id\"") })
                Text(label)
            }
        }
        item { SectionTitle("Предпочитаемое качество") }
        item {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                qualities.forEach { q ->
                    FilterChip(selected = s.preferredQuality == q, onClick = { set("preferred_quality", "\"$q\"") }, label = { Text(if (q == "auto") "Авто" else "${q}p") })
                }
            }
        }

        item { SectionTitle("Поведение") }
        item { SwitchRow("Отмечать серии просмотренными", s.markWatched) { set("mark_watched", "$it") } }
        item { SwitchRow("Запоминать озвучку и источник", s.rememberSource) { set("remember_source", "$it") } }
        item { SwitchRow("Запоминать логин и пароль", s.rememberPassword) { set("remember_password", "$it") } }

        item { SectionTitle("Сеть") }
        item { SwitchRow("Альтернативное подключение к API", s.alternativeConnection) { set("alternative_connection", "$it") } }
        item { SwitchRow("Прокси для обложек (если CDN недоступен)", s.imageProxyEnabled) { set("image_proxy_enabled", "$it") } }
        item {
            OutlinedButton(
                onClick = { scope.launch { val n = Api.clearImageCache(); Toast.makeText(ctx, "Освобождено: ${n / 1024 / 1024} МБ", Toast.LENGTH_SHORT).show() } },
                modifier = Modifier.padding(16.dp),
            ) { Text("Очистить кэш изображений") }
        }

        item {
            Text("AniLot ${version} · неофициальный клиент Anixart", Modifier.padding(16.dp), fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
fun SwitchRow(title: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
