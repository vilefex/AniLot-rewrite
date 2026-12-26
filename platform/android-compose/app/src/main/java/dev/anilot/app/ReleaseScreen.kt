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
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.LazyRow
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
    var showVideos by remember { mutableStateOf(false) }
    var avatar by remember { mutableStateOf("") }
    val navigate = LocalNavigate.current
    LaunchedEffect(Auth.info.profileId) {
        if (!Auth.authorized) return@LaunchedEffect
        try { avatar = Api.profile(Auth.info.profileId).avatar }
        catch (e: CancellationException) { throw e }
        catch (_: Exception) { }
    }
    var galleryIndex by remember { mutableStateOf<Int?>(null) }

    fun requireAuth(block: () -> Unit) {
        if (Auth.authorized) block() else toast(ctx, "Войдите в аккаунт на вкладке «Профиль»")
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
                    if (r.grade > 0) Text("★ %.1f".format(r.grade), fontSize = 16.sp, fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
                    facts.forEach { (label, value) ->
                        Text("$label: $value", fontSize = 13.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
            }
        }
        item {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (r.isPlayDisabled) {
                    Text("Просмотр этого релиза недоступен", Modifier.padding(horizontal = 16.dp), fontSize = 13.sp, color = pal.muted)
                } else {
                    AniButton("▶  Смотреть", Modifier.fillMaxWidth().padding(horizontal = 16.dp)) { navigate("voiceovers/${r.id}") }
                }
                if (Auth.authorized) {
                    DropdownRow("Мой список", listStatus, listStatuses) { next ->
                        val old = listStatus
                        scope.launch {
                            try { Api.setListStatus(r.id, old, next); listStatus = next }
                            catch (e: CancellationException) { throw e }
                            catch (e: Exception) { toast(ctx, e.message) }
                        }
                    }
                }
                FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(selected = false, onClick = { navigate("comments/${r.id}") }, label = { Text("💬 ${r.commentCount}") })
                    FilterChip(selected = showVideos, onClick = { showVideos = !showVideos }, label = { Text("🎞 Видео") })
                    if (Auth.authorized) {
                        FilterChip(
                            selected = favorite,
                            onClick = {
                                val next = !favorite
                                scope.launch {
                                    try { Api.setFavorite(r.id, next); favorite = next }
                                    catch (e: CancellationException) { throw e }
                                    catch (e: Exception) { toast(ctx, e.message) }
                                }
                            },
                            label = { Text(if (favorite) "♥ В избранном" else "♡ В избранное") },
                        )
                    }
                }
            }
        }
        if (showVideos) item { Box(Modifier.padding(top = 12.dp)) { VideosSection(r.id) } }

        if (r.description.isNotBlank()) {
            item { SectionTitle("Описание") }
            item { Text(r.description, Modifier.fillMaxWidth().padding(horizontal = 16.dp), fontSize = 14.sp) }
        }

        item { SectionTitle("Рейтинг") }
        item {
            RatingBlock(r, myVote, avatar) { next ->
                requireAuth {
                    scope.launch {
                        try { Api.vote(r.id, next); myVote = next }
                        catch (e: CancellationException) { throw e }
                        catch (e: Exception) { toast(ctx, e.message) }
                    }
                }
            }
        }
        item { SectionTitle("В списках") }
        item { ListStatsBlock(r, listStatus) }

        if (r.screenshotImages.isNotEmpty()) {
            item { SectionTitle("Кадры") }
            item {
                // Лента кадров листается слева направо; нажатие открывает галерею.
                LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    itemsIndexed(r.screenshotImages) { i, u ->
                        Poster(u, Modifier.width(260.dp).height(146.dp).clip(RoundedCornerShape(10.dp)).clickable { galleryIndex = i })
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
        item { SectionTitle("Комментарии") }
        item { CommentsPreview(r.id, r.commentCount) }
    }
}

/** 1234 → «1,2 тыс.», 2 500 000 → «2,5 млн» — как счётчики просмотров в Anixart. */
internal fun compactCount(n: Int): String = when {
    n >= 1_000_000 -> "%.1f млн".format(java.util.Locale("ru"), n / 1_000_000.0).replace(",0 ", " ")
    n >= 10_000 -> "${n / 1000} тыс."
    n >= 1_000 -> "%.1f тыс.".format(java.util.Locale("ru"), n / 1000.0).replace(",0 ", " ")
    else -> n.toString()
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
