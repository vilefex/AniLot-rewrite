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
import androidx.compose.foundation.layout.height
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
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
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
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import coil.compose.AsyncImage
import kotlinx.coroutines.delay
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.io.File

/** Палитра desktop-версии (`crates/anilot-app/src/theme.rs`) — 1:1, включая светлую тему и любой акцент. */
@Immutable
data class Palette(
    val bg: Color, val surface: Color, val surface2: Color, val border: Color,
    val text: Color, val muted: Color, val accent: Color, val onAccent: Color,
    val danger: Color, val success: Color,
)

/** Цвет текста на акценте: акцентом может быть любой цвет, поэтому подбираем по яркости. */
fun onAccentFor(accent: Color): Color = if (accent.luminance() > 0.22f) Color(0xFF111111) else Color.White

private fun darkPalette(accent: Color) = Palette(
    bg = Color(0xFF0B0B0D), surface = Color(0xFF16161A), surface2 = Color(0xFF22222A), border = Color(0xFF2E2E38),
    text = Color(0xFFF2F2F5), muted = Color(0xFF9A9AA6), accent = accent, onAccent = onAccentFor(accent),
    danger = Color(0xFFFF5A5F), success = Color(0xFF4CD38A),
)

private fun lightPalette(accent: Color) = Palette(
    bg = Color(0xFFF4F4F7), surface = Color(0xFFFFFFFF), surface2 = Color(0xFFEBEBF0), border = Color(0xFFD9D9E0),
    text = Color(0xFF16161A), muted = Color(0xFF6B6B78), accent = accent, onAccent = onAccentFor(accent),
    danger = Color(0xFFD93644), success = Color(0xFF1E9E62),
)

val LocalPalette = staticCompositionLocalOf { darkPalette(Color(0xFFFF8A1F)) }

val pal: Palette @Composable get() = LocalPalette.current

@Composable
fun AniLotTheme(content: @Composable () -> Unit) {
    val s = Prefs.settings
    val accent = Color(0xFF000000 or s.accent)
    val light = s.theme == "Light"
    val p = if (light) lightPalette(accent) else darkPalette(accent)
    val scheme = run {
        if (light) {
            lightColorScheme(
                primary = p.accent, onPrimary = p.onAccent, background = p.bg, onBackground = p.text,
                surface = p.surface, onSurface = p.text, surfaceVariant = p.surface2, onSurfaceVariant = p.muted,
                surfaceContainer = p.surface, surfaceContainerHigh = p.surface2, outline = p.border, outlineVariant = p.border,
                error = p.danger, secondaryContainer = p.surface2, onSecondaryContainer = p.text,
            )
        } else {
            darkColorScheme(
                primary = p.accent, onPrimary = p.onAccent, background = p.bg, onBackground = p.text,
                surface = p.surface, onSurface = p.text, surfaceVariant = p.surface2, onSurfaceVariant = p.muted,
                surfaceContainer = p.surface, surfaceContainerHigh = p.surface2, outline = p.border, outlineVariant = p.border,
                error = p.danger, secondaryContainer = p.surface2, onSecondaryContainer = p.text,
            )
        }
    }
    val shapes = Shapes(
        small = RoundedCornerShape(8.dp), medium = RoundedCornerShape(12.dp), large = RoundedCornerShape(16.dp),
    )
    CompositionLocalProvider(LocalPalette provides p) {
        MaterialTheme(colorScheme = scheme, shapes = shapes, content = content)
    }
}

/** Карточка desktop-стиля: surface, скругление 16, рамка 1dp цвета border. */
@Composable
fun AniCard(modifier: Modifier = Modifier, onClick: (() -> Unit)? = null, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(16.dp)
    val base = modifier.clip(shape).background(pal.surface).border(1.dp, pal.border, shape)
    Column(if (onClick != null) base.clickable(onClick = onClick) else base, content = content)
}

/** Кнопка desktop-стиля (`theme::button`): основная — акцентом, вторичная — surface2. */
@Composable
fun AniButton(text: String, modifier: Modifier = Modifier, primary: Boolean = true, enabled: Boolean = true, onClick: () -> Unit) {
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.height(44.dp),
        shape = RoundedCornerShape(10.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = if (primary) pal.accent else pal.surface2,
            contentColor = if (primary) pal.onAccent else pal.text,
            disabledContainerColor = pal.surface2,
            disabledContentColor = pal.muted,
        ),
    ) { Text(text, fontWeight = FontWeight.SemiBold, fontSize = 14.sp, maxLines = 1) }
}

/** Строка меню «иконка · заголовок · подзаголовок · ›» (`nav_row` на desktop). */
@Composable
fun NavRow(icon: ImageVector, title: String, subtitle: String, onClick: () -> Unit) {
    AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), onClick) {
        Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Icon(icon, null, tint = pal.accent)
            Column(Modifier.weight(1f)) {
                Text(title, fontWeight = FontWeight.SemiBold, color = pal.text)
                if (subtitle.isNotBlank()) Text(subtitle, fontSize = 12.sp, color = pal.muted, maxLines = 2)
            }
            Text("›", color = pal.muted, fontSize = 20.sp)
        }
    }
}

@Composable
fun Note(text: String) {
    Text(text, Modifier.padding(horizontal = 16.dp, vertical = 4.dp), fontSize = 12.sp, color = pal.muted)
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
    Text(text, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = pal.accent, modifier = modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 8.dp))
}

/** Обложка: файл из кэша ядра, показывается через Coil. */
@Composable
fun Poster(url: String, modifier: Modifier = Modifier, thumb: Boolean = true) {
    // Значение из памяти берётся сразу: при прокрутке назад заглушка не мигает.
    var path by remember(url, thumb) { mutableStateOf(ImageStore.peek(url, thumb)) }
    LaunchedEffect(url, thumb) {
        var pause = 2_000L
        // Сбой сети не оставляет пустую карточку навсегда: ещё три попытки с растущей паузой.
        for (attempt in 1..4) {
            if (path != null || url.isBlank()) break
            path = ImageStore.load(url, thumb)
            if (path == null && attempt < 4) {
                delay(pause)
                pause *= 3
            }
        }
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
        fontWeight = FontWeight.SemiBold,
        modifier = modifier
            .padding(6.dp)
            .clip(RoundedCornerShape(6.dp))
            .background(Color(0xB8000000))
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
    /** Сколько страниц уже загружено. */
    var page = 0
        private set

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
