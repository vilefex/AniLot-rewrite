package dev.anilot.app

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** Предел автоматической догрузки списка друзей при поиске (как на desktop). */
private const val MAX_FRIEND_PAGES = 40

/**
 * Друзья с поиском: список фильтруется по мере набора, а кнопка «Найти» ищет по всем пользователям.
 */
@Composable
fun FriendsScreen(id: Long, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val focus = LocalFocusManager.current
    var input by rememberSaveable { mutableStateOf("") }
    // Запрос, отправленный в поиск по всем пользователям, и номер отправки (повторное «Найти» обновляет выдачу).
    var submitted by rememberSaveable { mutableStateOf("") }
    var attempt by rememberSaveable { mutableIntStateOf(0) }
    val query = input.trim()
    val searching = query.isNotEmpty()

    fun search() {
        if (query.isEmpty()) return
        if (!Auth.authorized) {
            toast(ctx, "Войдите в аккаунт, чтобы искать пользователей")
            return
        }
        focus.clearFocus()
        submitted = query
        attempt++
    }

    Column(Modifier.fillMaxSize().imePadding()) {
        ScreenBar("Друзья", onBack)
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            OutlinedTextField(
                input, { input = it }, Modifier.weight(1f), singleLine = true,
                placeholder = { Text("Поиск друзей по нику", maxLines = 1) },
                leadingIcon = { Icon(Icons.Filled.Search, contentDescription = null) },
                trailingIcon = if (input.isEmpty()) null else {
                    { IconButton(onClick = { input = "" }) { Icon(Icons.Filled.Close, contentDescription = "Очистить") } }
                },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { search() }),
            )
            AniButton("Найти", enabled = searching) { search() }
        }

        val friends = rememberPaged(id) { Api.friends(id, it) }
        val people = if (searching && submitted == query) rememberPaged(submitted to attempt) { Api.searchProfiles(query, it) } else null
        val canLoadAll = friends.hasNext && friends.error == null && friends.page < MAX_FRIEND_PAGES
        // Фильтр должен видеть всех друзей, а не только загруженную страницу: догружаем остальные.
        LaunchedEffect(friends, searching, friends.page, friends.loading) {
            if (searching && canLoadAll && !friends.loading) friends.more()
        }
        val shown = if (searching) friends.items.filter { it.login.contains(query, ignoreCase = true) } else friends.items

        LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(bottom = 12.dp)) {
            if (searching) item { SectionTitle("В списке друзей") }
            items(shown) { PersonRow(it) }
            item {
                val error = friends.error
                when {
                    !searching && friends.items.isEmpty() && !friends.hasNext && error == null -> Hint("Друзей пока нет")
                    !searching -> PagedFooter(friends)
                    error != null -> ErrorBox(error) { friends.more() }
                    canLoadAll -> {
                        if (shown.isEmpty()) Hint("Ищем среди друзей…")
                        Spinner()
                    }
                    shown.isEmpty() -> Hint("Среди друзей никого не нашлось")
                }
            }
            if (searching) {
                item { SectionTitle("Все пользователи") }
                if (people == null) {
                    item { Hint("Нажмите «Найти», чтобы искать среди всех пользователей") }
                } else {
                    items(people.items) { PersonRow(it) }
                    item {
                        if (people.items.isEmpty() && !people.hasNext && people.error == null) Hint("Пользователи не найдены")
                        else PagedFooter(people)
                    }
                }
            }
        }
    }
}

/** Строка пользователя (список друзей и результаты поиска). */
@Composable
private fun PersonRow(u: Profile) {
    val openProfile = LocalOpenProfile.current
    AniCard(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp), { openProfile(u.id) }) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box { Poster(u.avatar, Modifier.size(44.dp).clip(CircleShape)) }
            Column(Modifier.weight(1f)) {
                Text(u.login, fontWeight = FontWeight.SemiBold)
                if (u.status.isNotBlank()) Text(u.status, fontSize = 12.sp, color = pal.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (u.isOnline) Box(Modifier.size(8.dp).clip(CircleShape).background(pal.success))
        }
    }
}

@Composable
private fun Hint(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp), color = pal.muted)
}

@Composable
private fun Spinner() {
    Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
}
