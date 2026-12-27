@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import android.widget.Toast
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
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
import androidx.compose.material.icons.outlined.CollectionsBookmark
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
import androidx.compose.ui.input.pointer.pointerInput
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
fun HomeScreen(onOpen: (Long) -> Unit, onSchedule: () -> Unit, onCatalog: (String) -> Unit, onLogin: () -> Unit) {
    val scope = rememberCoroutineScope()
    val ctx = LocalContext.current
    // Порядок блоков — как на главной desktop-версии.
    LazyColumn(contentPadding = PaddingValues(bottom = 16.dp)) {
        item {
            Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("AniLot", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, color = pal.accent)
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
        item { InterestingRow(onOpen) }
        item {
            val navigate = LocalNavigate.current
            NavRow(Icons.Outlined.CollectionsBookmark, "Коллекции", "Подборки аниме: все, мои и избранные") { navigate("collections-hub") }
        }
        if (Auth.authorized) {
            item { ReleaseRow("Рекомендовано", "rec", onOpen) { Api.recommendations().items } }
        } else {
            item {
                AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Text("Войдите в аккаунт Anixart, чтобы видеть персональные рекомендации", Modifier.weight(1f), color = pal.muted, fontSize = 13.sp)
                        AniButton("Войти", onClick = onLogin)
                    }
                }
            }
        }
        item { ReleaseRow("Онгоинги", "ongoing", onOpen, { onCatalog("ongoing") }) { Api.catalog("ongoing").items } }
        item { ReleaseRow("Сегодня в эфире", "today", onOpen, onSchedule) { Api.schedule().firstOrNull()?.items.orEmpty() } }
        item { ReleaseRow("Анонсы", "announced", onOpen, { onCatalog("announced") }) { Api.catalog("announced").items } }
        item { ReleaseRow("Вышедшее", "finished", onOpen, { onCatalog("finished") }) { Api.catalog("finished").items } }
        item { ReleaseRow("Популярное", "popular", onOpen, { onCatalog("popular") }) { Api.catalog("popular").items } }
        item { ReleaseRow("Фильмы", "movies", onOpen, { onCatalog("movies") }) { Api.catalog("movies").items } }
        item { ReleaseRow("OVA", "ova", onOpen, { onCatalog("ova") }) { Api.catalog("ova").items } }
        item { ReleaseRow("Обсуждаемое", "discussing", onOpen) { Api.discussing().items } }
        item { ReleaseRow("Сейчас смотрят", "watching", onOpen) { Api.watching().items } }
    }
}

/** Баннеры «Интересное» (блок «Обзор» на главной). */
@Composable
fun InterestingRow(onOpen: (Long) -> Unit) {
    val ctx = LocalContext.current
    Loader("interesting", { Api.interesting() }, Modifier.fillMaxWidth()) { list ->
        if (list.isNotEmpty()) Column {
            SectionTitle("Обзор")
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(list) { b ->
                    Box(
                        Modifier.width(280.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(16.dp)).clickable {
                            when (b.kind) {
                                1 -> onOpen(b.id)
                                2 -> if (b.action.isNotBlank()) Players.openUrl(ctx, b.action)
                                else -> {}
                            }
                        },
                    ) {
                        Poster(b.image, Modifier.fillMaxSize(), thumb = false)
                        Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Color(0xB8000000)).padding(10.dp)) {
                            Text(b.title, color = Color.White, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (b.description.isNotBlank()) Text(b.description, color = Color(0xCCFFFFFF), fontSize = 12.sp, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun ReleaseRow(title: String, key: Any, onOpen: (Long) -> Unit, onMore: (() -> Unit)? = null, load: suspend () -> List<Release>) {
    Column {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            SectionTitle(title, Modifier.weight(1f))
            if (onMore != null) TextButton(onClick = onMore) { Text("Все ›") }
        }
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
    // Сколько аниме в каждой закладке.
    var counts by remember { mutableStateOf(emptyMap<Int, Long>()) }
    LaunchedEffect(sel, Auth.info.profileId) {
        suspend fun <T> safe(block: suspend () -> T): T? =
            try { block() } catch (e: kotlin.coroutines.cancellation.CancellationException) { throw e } catch (_: Exception) { null }
        val next = counts.toMutableMap()
        safe { Api.profile(Auth.info.profileId) }?.let { p ->
            listOf(p.watchingCount, p.planCount, p.completedCount, p.holdOnCount, p.droppedCount)
                .forEachIndexed { i, n -> next[i + 1] = n.toLong() }
        }
        safe { Api.favorites(0) }?.let { next[6] = it.totalCount }
        safe { Api.history(0) }?.let { next[7] = it.totalCount }
        counts = next
    }
    Column(Modifier.fillMaxSize()) {
        ScrollableTabRow(selectedTabIndex = sel - 1, edgePadding = 8.dp) {
            tabs.forEach { (id, label) -> Tab(selected = sel == id, onClick = { sel = id }, text = { Text(counts[id]?.let { "$label · $it" } ?: label) }) }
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
fun ArticleCard(a: Article, composer: ArticleComposer, onSent: () -> Unit, onClick: () -> Unit) {
    AniCard(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), onClick) {
        Column {
            a.firstImage?.let { Poster(it, Modifier.fillMaxWidth().aspectRatio(16f / 9f)) }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val who = listOfNotNull(a.channel?.title?.ifBlank { null }, a.author?.login?.ifBlank { null }).joinToString(" · ")
                if (who.isNotEmpty()) Text(who, fontSize = 12.sp, color = MaterialTheme.colorScheme.primary)
                Text(a.preview, maxLines = 6, overflow = TextOverflow.Ellipsis, fontSize = 14.sp)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("▲ ${a.voteCount}", fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    TextButton(onClick = { composer.toggle(a.id) }) { Text("💬 ${a.commentCount} · Комментировать", fontSize = 12.sp) }
                }
                // Тап по пустому месту формы не должен открывать статью.
                if (composer.openId == a.id) Box(Modifier.pointerInput(Unit) { detectTapGestures {} }) {
                    ArticleCommentForm(composer, a.id, onSent)
                }
            }
        }
    }
}

// ───────────────────────── Профиль и вход ─────────────────────────

@Composable
fun LoginScreen(onDone: (() -> Unit)? = null) {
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
            try { Auth.info = block(); onDone?.invoke() }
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
        if (onDone != null) TextButton(onClick = onDone) { Text("← Назад") }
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

@Composable
fun SwitchRow(title: String, checked: Boolean, onChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().clickable { onChange(!checked) }.padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
