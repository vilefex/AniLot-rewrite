@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File

@Composable
fun AniLotTheme(content: @Composable () -> Unit) {
    val s = Prefs.settings
    val accent = Color(0xFF000000 or s.accent)
    val scheme = if (s.theme == "Light") {
        lightColorScheme(primary = accent, onPrimary = Color.White)
    } else {
        darkColorScheme(
            primary = accent,
            onPrimary = Color.Black,
            background = Color(0xFF101014),
            surface = Color(0xFF17171C),
            surfaceVariant = Color(0xFF24242C),
            surfaceContainer = Color(0xFF17171C),
        )
    }
    MaterialTheme(colorScheme = scheme, content = content)
}

sealed interface Ui<out T> {
    data object Loading : Ui<Nothing>
    data class Ok<T>(val v: T) : Ui<T>
    data class Err(val msg: String) : Ui<Nothing>
}

@Composable
fun <T> Loader(
    key: Any?,
    load: suspend () -> T,
    modifier: Modifier = Modifier.fillMaxSize(),
    content: @Composable (T) -> Unit,
) {
    var attempt by remember { mutableIntStateOf(0) }
    val state by produceState<Ui<T>>(Ui.Loading, key, attempt) {
        value = Ui.Loading
        value = try {
            Ui.Ok(load())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Ui.Err(e.message ?: "Ошибка")
        }
    }
    when (val s = state) {
        Ui.Loading -> Box(modifier, contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        is Ui.Err -> Box(modifier, contentAlignment = Alignment.Center) {
            ErrorBox(s.msg) { attempt++ }
        }
        is Ui.Ok -> content(s.v)
    }
}

@Composable
fun ErrorBox(message: String, onRetry: () -> Unit) {
    Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(message, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.error, fontSize = 14.sp, maxLines = 6)
        TextButton(onClick = onRetry) { Text("Повторить") }
    }
}

@Composable
fun EmptyState(text: String, action: String? = null, onAction: () -> Unit = {}) {
    Column(Modifier.fillMaxSize().padding(32.dp), verticalArrangement = Arrangement.Center, horizontalAlignment = Alignment.CenterHorizontally) {
        Text(text, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (action != null) Button(onClick = onAction, modifier = Modifier.padding(top = 16.dp)) { Text(action) }
    }
}

@Composable
fun ScreenBar(title: String, onBack: () -> Unit) {
    TopAppBar(
        title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        navigationIcon = {
            IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Назад") }
        },
        windowInsets = WindowInsets(0, 0, 0, 0),
    )
}

@Composable
fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(text, style = MaterialTheme.typography.titleMedium, modifier = modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 8.dp))
}

/** Обложка: файл из кэша ядра, показывается через Coil. */
@Composable
fun Poster(url: String, modifier: Modifier = Modifier, thumb: Boolean = true) {
    val path by produceState<String?>(null, url) {
        value = if (url.isBlank()) null else Api.imagePath(url, thumb)
    }
    Box(modifier.background(MaterialTheme.colorScheme.surfaceVariant)) {
        path?.let {
            AsyncImage(model = File(it), contentDescription = null, contentScale = ContentScale.Crop, modifier = Modifier.fillMaxSize())
        }
    }
}

@Composable
fun Badge(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        color = Color.White,
        fontSize = 11.sp,
        modifier = modifier
            .padding(6.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(Color(0xCC000000))
            .padding(horizontal = 6.dp, vertical = 2.dp),
    )
}

@Composable
fun ReleaseCard(r: Release, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Column(modifier.clip(RoundedCornerShape(12.dp)).clickable(onClick = onClick)) {
        Box {
            Poster(r.image, Modifier.fillMaxWidth().aspectRatio(2f / 3f).clip(RoundedCornerShape(12.dp)))
            if (r.episodesText.isNotEmpty()) Badge(r.episodesText, Modifier.align(Alignment.BottomStart))
            if (r.grade > 0) Badge("★ %.1f".format(r.grade), Modifier.align(Alignment.TopEnd))
        }
        Text(
            r.title,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            fontSize = 13.sp,
            lineHeight = 16.sp,
            modifier = Modifier.padding(top = 6.dp, start = 2.dp, end = 2.dp),
        )
    }
}

/** Постраничная загрузка: следующая страница подгружается, когда дошли до конца списка. */
class Paged<T>(private val scope: CoroutineScope, private val load: suspend (Int) -> Page<T>) {
    val items = mutableStateListOf<T>()
    var hasNext by mutableStateOf(true)
    var loading by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
    private var page = 0

    fun more() {
        if (loading || !hasNext) return
        loading = true
        error = null
        scope.launch {
            try {
                val p = load(page)
                items.addAll(p.items)
                hasNext = p.hasNext
                page++
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                error = e.message ?: "Ошибка"
            } finally {
                loading = false
            }
        }
    }
}

@Composable
fun <T> rememberPaged(key: Any?, load: suspend (Int) -> Page<T>): Paged<T> {
    val scope = rememberCoroutineScope()
    val paged = remember(key) { Paged(scope, load) }
    LaunchedEffect(paged) { paged.more() }
    return paged
}

@Composable
fun PagedFooter(p: Paged<*>) {
    val err = p.error
    when {
        err != null -> ErrorBox(err) { p.more() }
        p.hasNext -> {
            LaunchedEffect(p.items.size) { p.more() }
            Box(Modifier.fillMaxWidth().padding(16.dp), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        }
        p.items.isEmpty() -> Text("Ничего не найдено", Modifier.fillMaxWidth().padding(32.dp), textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun PagedReleases(key: Any?, onOpen: (Long) -> Unit, load: suspend (Int) -> Page<Release>) {
    val paged = rememberPaged(key, load)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(112.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(12.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(paged.items) { r -> ReleaseCard(r) { onOpen(r.id) } }
        item(span = { GridItemSpan(maxLineSpan) }) { PagedFooter(paged) }
    }
}
