@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// Вкладка «Коллекции» — перенос `crates/anilot-app/src/collections.rs`:
// общий список с сортировкой и поиском, «Мои» и «Избранные», страница коллекции, создание и редактирование.

/** Растёт после создания, правки и удаления коллекции — открытые списки перечитываются. */
object CollectionsEvents {
    var version by mutableIntStateOf(0)
}

private val SORTS = listOf(1 to "Популярные", 2 to "За год", 3 to "За сезон", 4 to "За неделю", 5 to "Новые", 6 to "Случайные")
private val SECTIONS = listOf("all" to "Все", "mine" to "Мои", "favorites" to "Избранные")

private fun UserCollection.meta(): String =
    "$releaseCount аниме · ♥ $favoritesCount · 💬 $commentCount" + if (isPrivate) " · 🔒 приватная" else ""

private fun CoroutineScope.safely(onError: (String) -> Unit, block: suspend () -> Unit) = launch {
    try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        onError(e.message ?: "Ошибка")
    }
}

// ───────────────────────── Карточка ─────────────────────────

/** Карточка коллекции в списке: обложка, название, автор, описание и счётчики. */
@Composable
fun CollectionCard(c: UserCollection, onClick: () -> Unit) {
    AniCard(Modifier.fillMaxWidth(), onClick) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Poster(c.cover, Modifier.width(120.dp).aspectRatio(16f / 9f).clip(RoundedCornerShape(10.dp)))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                Text(c.title, fontWeight = FontWeight.Bold, fontSize = 15.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                val author = c.creator?.login.orEmpty()
                if (author.isNotEmpty()) Text("Автор: $author", fontSize = 12.sp, color = pal.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (c.description.isNotBlank()) {
                    Text(c.description.trim(), fontSize = 12.sp, color = pal.muted, maxLines = 2, overflow = TextOverflow.Ellipsis)
                }
                Text(c.meta(), fontSize = 12.sp, color = pal.muted)
            }
        }
    }
}

// ───────────────────────── Список ─────────────────────────

class CollectionsHubModel : ViewModel() {
    var section by mutableStateOf("all")
    var sort by mutableIntStateOf(1)
    /** Текст в поле поиска и отправленный запрос. */
    var input by mutableStateOf("")
    var query by mutableStateOf("")

    private var key: Any? = null
    private var paged: Paged<UserCollection>? = null
    var listState = LazyListState()
        private set

    /** Список для текущих фильтров; пока они не менялись, страницы и прокрутка сохраняются. */
    fun list(newKey: Any): Paged<UserCollection> {
        paged?.let { if (key == newKey) return it }
        val (s, order, q) = Triple(section, sort, query)
        key = newKey
        listState = LazyListState()
        return Paged(viewModelScope) { page ->
            when {
                s == "mine" -> Api.myCollections(page)
                s == "favorites" -> Api.favoriteCollections(page)
                q.isNotEmpty() -> Api.searchCollections(q, page)
                else -> Api.collections(order, page)
            }
        }.also { paged = it }
    }

    fun search() {
        section = "all"
        query = input.trim()
    }
}

@Composable
fun CollectionsHubScreen(onBack: () -> Unit) {
    val navigate = LocalNavigate.current
    val ctx = LocalContext.current
    val model = viewModel { CollectionsHubModel() }
    val key = listOf(model.section, model.sort, model.query, Auth.authorized, Auth.info.profileId, CollectionsEvents.version)
    val paged = remember(key) { model.list(key) }
    LaunchedEffect(paged) { if (paged.page == 0) paged.more() }

    Column(Modifier.fillMaxSize().imePadding()) {
        ScreenBar("Коллекции", onBack)
        LazyColumn(
            Modifier.fillMaxSize(),
            state = model.listState,
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item(key = "header") {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        SECTIONS.forEach { (id, label) ->
                            FilterChip(selected = model.section == id, onClick = { model.section = id }, label = { Text(label) })
                        }
                    }
                    AniButton("＋ Создать", Modifier.fillMaxWidth()) {
                        if (Auth.authorized) navigate("collection-editor/0")
                        else toast(ctx, "Войдите в аккаунт, чтобы создавать коллекции")
                    }
                    if (model.section == "all") {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedTextField(
                                model.input, { model.input = it }, Modifier.weight(1f), singleLine = true,
                                placeholder = { Text("Поиск коллекций") },
                                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                                keyboardActions = KeyboardActions(onSearch = { model.search() }),
                            )
                            AniButton("Найти", primary = false) { model.search() }
                        }
                        @OptIn(ExperimentalLayoutApi::class)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            SORTS.forEach { (id, label) ->
                                FilterChip(
                                    selected = model.query.isEmpty() && model.sort == id,
                                    onClick = { model.sort = id; model.query = ""; model.input = "" },
                                    label = { Text(label) },
                                )
                            }
                        }
                    } else if (!Auth.authorized) {
                        Text("Войдите в аккаунт, чтобы видеть свои и избранные коллекции", fontSize = 13.sp, color = pal.muted)
                    }
                }
            }
            items(paged.items.distinctBy { it.id }, key = { it.id }) { c ->
                CollectionCard(c) { navigate("collection/${c.id}") }
            }
            item(key = "footer") {
                if (paged.items.isEmpty() && !paged.hasNext && paged.error == null) {
                    val empty = when {
                        model.section == "all" -> "Коллекции не найдены"
                        !Auth.authorized -> null
                        model.section == "mine" -> "У вас пока нет коллекций — создайте первую"
                        else -> "В избранном пока пусто"
                    }
                    if (empty != null) Text(empty, Modifier.fillMaxWidth().padding(32.dp), color = pal.muted)
                } else PagedFooter(paged)
            }
        }
    }
}

// ───────────────────────── Страница коллекции ─────────────────────────

class CollectionModel(private val id: Long) : ViewModel() {
    var detail by mutableStateOf<UserCollection?>(null)
    var error by mutableStateOf<String?>(null)
    var releases by mutableStateOf(newReleases())
    var preview by mutableStateOf<List<Comment>>(emptyList())
    var message by mutableStateOf<String?>(null)
    var deleted by mutableStateOf(false)
    private var busy = false
    private var version = CollectionsEvents.version

    private fun newReleases() = Paged<Release>(viewModelScope) { Api.collectionReleases(id, it) }

    /** Вызывается при каждом показе экрана: свежие счётчики и комментарии, релизы — только после правки. */
    fun refresh() {
        if (deleted) return
        if (version != CollectionsEvents.version) {
            version = CollectionsEvents.version
            releases = newReleases()
        }
        if (releases.page == 0) releases.more()
        error = null
        viewModelScope.safely({ if (detail == null) error = it else message = it }) { detail = Api.collection(id) }
        viewModelScope.safely({ }) { preview = Api.collectionComments(id, 0).items.take(3) }
    }

    fun toggleFavorite() {
        val c = detail ?: return
        if (!Auth.authorized) { message = "Войдите в аккаунт"; return }
        if (busy) return
        busy = true
        val add = !c.isFavorite
        detail = c.copy(isFavorite = add, favoritesCount = (c.favoritesCount + if (add) 1 else -1).coerceAtLeast(0))
        viewModelScope.launch {
            try {
                Api.setCollectionFavorite(id, add)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                detail = c
                message = e.message ?: "Ошибка"
            } finally {
                busy = false
            }
        }
    }

    fun delete() {
        viewModelScope.safely({ message = it }) {
            Api.deleteCollection(id)
            deleted = true
            message = "Коллекция удалена"
            CollectionsEvents.version++
        }
    }
}

@Composable
fun CollectionScreen(id: Long, onBack: () -> Unit, onOpen: (Long) -> Unit) {
    val navigate = LocalNavigate.current
    val openProfile = LocalOpenProfile.current
    val ctx = LocalContext.current
    val model = viewModel { CollectionModel(id) }
    var confirmDelete by remember { mutableStateOf(false) }
    LaunchedEffect(model) { model.refresh() }
    LaunchedEffect(model.message) { model.message?.let { toast(ctx, it); model.message = null } }
    // Отдельный эффект: сброс сообщения не должен вызывать «назад» второй раз.
    LaunchedEffect(model.deleted) { if (model.deleted) onBack() }

    if (confirmDelete) AlertDialog(
        onDismissRequest = { confirmDelete = false },
        title = { Text("Удалить коллекцию?") },
        confirmButton = { TextButton(onClick = { confirmDelete = false; model.delete() }) { Text("Да, удалить", color = pal.danger) } },
        dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Отмена") } },
    )

    Column(Modifier.fillMaxSize()) {
        ScreenBar("Коллекция", onBack)
        val c = model.detail
        if (c == null) {
            Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                val error = model.error
                if (error != null) ErrorBox(error) { model.refresh() }
                else CircularProgressIndicator(Modifier.padding(32.dp))
            }
            return@Column
        }
        val releases = model.releases
        val full: androidx.compose.foundation.lazy.grid.LazyGridItemSpanScope.() -> GridItemSpan = { GridItemSpan(maxLineSpan) }
        LazyVerticalGrid(
            columns = GridCells.Adaptive(112.dp),
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(12.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item(span = full) {
                AniCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        Poster(c.cover, Modifier.fillMaxWidth().aspectRatio(16f / 9f).clip(RoundedCornerShape(12.dp)), thumb = false)
                        Text(c.title, fontWeight = FontWeight.Bold, fontSize = 20.sp)
                        c.creator?.takeIf { it.id > 0 }?.let { author ->
                            Row(
                                Modifier.clickable { openProfile(author.id) },
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Poster(author.avatar, Modifier.size(28.dp).clip(CircleShape))
                                Text(author.login, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                            }
                        }
                        if (c.description.isNotBlank()) Text(c.description.trim(), fontSize = 14.sp)
                        val updated = if (c.lastUpdateDate > 0) c.lastUpdateDate else c.creationDate
                        Text(
                            c.meta() + if (updated > 0) " · обновлена ${agoText(updated)}" else "",
                            fontSize = 12.sp, color = pal.muted,
                        )
                        if (!c.isMine) {
                            FilterChip(
                                selected = c.isFavorite,
                                onClick = { model.toggleFavorite() },
                                label = { Text(if (c.isFavorite) "♥ В избранном" else "♡ В избранное") },
                            )
                        } else {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                AniButton("✎ Редактировать", primary = false) { navigate("collection-editor/$id") }
                                AniButton("🗑 Удалить", primary = false) { confirmDelete = true }
                            }
                        }
                    }
                }
            }
            item(span = full) { Text("Аниме в коллекции", color = pal.accent, fontWeight = FontWeight.SemiBold) }
            items(releases.items) { r -> ReleaseCard(r) { onOpen(r.id) } }
            item(span = full) {
                val error = releases.error
                when {
                    error != null -> ErrorBox(error) { releases.more() }
                    releases.loading -> Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) { CircularProgressIndicator() }
                    releases.items.isEmpty() -> Text("В коллекции пока пусто", color = pal.muted)
                    releases.hasNext -> AniButton("Показать ещё", Modifier.fillMaxWidth(), primary = false) { releases.more() }
                }
            }
            item(span = full) { Text("Комментарии (${c.commentCount})", color = pal.accent, fontWeight = FontWeight.SemiBold) }
            items(model.preview, span = { GridItemSpan(maxLineSpan) }) { comment ->
                AniCard(Modifier.fillMaxWidth()) { Column(Modifier.padding(12.dp)) { CommentRow(comment) } }
            }
            item(span = full) {
                AniButton(
                    if (c.commentCount > 0) "Все комментарии (${c.commentCount})" else "Написать комментарий",
                    Modifier.fillMaxWidth(),
                    primary = c.commentCount == 0,
                ) { navigate("collection-comments/$id") }
            }
        }
    }
}

// ───────────────────────── Создание и редактирование ─────────────────────────

/** `id = 0` — новая коллекция. Черновик переживает пересоздание экрана. */
class CollectionEditorModel(val id: Long) : ViewModel() {
    var title by mutableStateOf("")
    var description by mutableStateOf("")
    var isPrivate by mutableStateOf(false)
    val releases = mutableStateListOf<Release>()
    /** Пока правимая коллекция не загружена целиком, сохранять нельзя: иначе затрётся список релизов. */
    var loaded by mutableStateOf(id == 0L)
    var loadError by mutableStateOf<String?>(null)
    var query by mutableStateOf("")
    var results by mutableStateOf<List<Release>?>(null)
    var searching by mutableStateOf(false)
    var searchError by mutableStateOf<String?>(null)
    var saving by mutableStateOf(false)
    var savedId by mutableStateOf<Long?>(null)
    var message by mutableStateOf<String?>(null)
    private var searchNumber = 0

    init { load() }

    fun load() {
        if (loaded) return
        loadError = null
        viewModelScope.safely({ loadError = it }) {
            val c = Api.collection(id)
            val list = Api.myCollectionReleases(id)
            title = c.title
            description = c.description
            isPrivate = c.isPrivate
            releases.clear()
            releases.addAll(list)
            loaded = true
        }
    }

    fun search() {
        val q = query.trim()
        if (q.isEmpty()) return
        val number = ++searchNumber
        searching = true
        searchError = null
        results = null
        viewModelScope.safely({ if (number == searchNumber) { searchError = it; searching = false } }) {
            val found = Api.searchCollectionReleases(q).items
            if (number == searchNumber) { results = found; searching = false }
        }
    }

    fun save() {
        if (saving || !loaded) return
        if (title.isBlank()) { message = "Введите название коллекции"; return }
        if (releases.isEmpty()) { message = "Добавьте в коллекцию хотя бы одно аниме"; return }
        saving = true
        viewModelScope.safely({ message = it; saving = false }) {
            val saved = Api.saveCollection(id, title.trim(), description.trim(), isPrivate, releases.map { it.id })
            message = if (id > 0) "Коллекция сохранена" else "Коллекция создана"
            CollectionsEvents.version++
            savedId = saved
        }
    }
}

/** Строка релиза (постер, название, год и жанры) с кнопкой справа. */
@Composable
private fun ReleaseLine(r: Release, action: String, enabled: Boolean = true, onClick: () -> Unit) {
    AniCard(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(10.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Poster(r.image, Modifier.width(44.dp).height(62.dp).clip(RoundedCornerShape(8.dp)))
            Column(Modifier.weight(1f)) {
                Text(r.title, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Text(
                    listOf(r.year, r.genres).filter { it.isNotBlank() }.joinToString(" · "),
                    fontSize = 11.sp, color = pal.muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
            }
            TextButton(onClick = onClick, enabled = enabled) { Text(action, fontSize = 12.sp) }
        }
    }
}

@Composable
fun CollectionEditorScreen(id: Long, onBack: () -> Unit, onSaved: (Long) -> Unit) {
    val ctx = LocalContext.current
    val model = viewModel { CollectionEditorModel(id) }
    LaunchedEffect(model.message) { model.message?.let { toast(ctx, it); model.message = null } }
    LaunchedEffect(model.savedId) { model.savedId?.let { model.savedId = null; onSaved(it) } }

    Column(Modifier.fillMaxSize().imePadding()) {
        ScreenBar(if (id > 0) "Редактирование коллекции" else "Новая коллекция", onBack)
        if (!model.loaded) {
            Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                val error = model.loadError
                if (error != null) ErrorBox(error) { model.load() }
                else CircularProgressIndicator(Modifier.padding(32.dp))
            }
            return@Column
        }
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(model.title, { model.title = it }, Modifier.fillMaxWidth(), singleLine = true, label = { Text("Название коллекции") })
                    OutlinedTextField(model.description, { model.description = it }, Modifier.fillMaxWidth(), maxLines = 6, label = { Text("Описание (необязательно)") })
                    FilterChip(
                        selected = model.isPrivate,
                        onClick = { model.isPrivate = !model.isPrivate },
                        label = { Text(if (model.isPrivate) "🔒 Приватная" else "🌐 Публичная") },
                    )
                    Text("Приватную коллекцию видите только вы", fontSize = 12.sp, color = pal.muted)
                    Text("Аниме в коллекции (${model.releases.size})", color = pal.accent, fontWeight = FontWeight.SemiBold)
                    if (model.releases.isEmpty()) Text("Пока ничего не добавлено — найдите аниме ниже", fontSize = 13.sp, color = pal.muted)
                }
            }
            items(model.releases) { r -> ReleaseLine(r, "✕ Убрать") { model.releases.removeAll { it.id == r.id } } }
            item {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Добавить аниме", color = pal.accent, fontWeight = FontWeight.SemiBold)
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedTextField(
                            model.query, { model.query = it }, Modifier.weight(1f), singleLine = true,
                            placeholder = { Text("Найти аниме, чтобы добавить") },
                            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                            keyboardActions = KeyboardActions(onSearch = { model.search() }),
                        )
                        AniButton("Найти", primary = false) { model.search() }
                    }
                    if (model.searching) CircularProgressIndicator(Modifier.align(Alignment.CenterHorizontally))
                    model.searchError?.let { error -> ErrorBox(error) { model.search() } }
                    if (model.results?.isEmpty() == true) Text("Ничего не найдено", color = pal.muted)
                }
            }
            items(model.results.orEmpty().take(20)) { r ->
                val added = model.releases.any { it.id == r.id }
                ReleaseLine(r, if (added) "✓ Добавлено" else "＋ Добавить", enabled = !added) {
                    if (model.releases.none { it.id == r.id }) model.releases.add(r)
                }
            }
        }
        AniButton(
            when { model.saving -> "Сохранение…"; id > 0 -> "Сохранить"; else -> "Создать коллекцию" },
            Modifier.fillMaxWidth().padding(12.dp),
            enabled = !model.saving,
        ) { model.save() }
    }
}
