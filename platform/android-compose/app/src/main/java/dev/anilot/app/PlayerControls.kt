package dev.anilot.app

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.ChevronRight
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Forward10
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Replay10
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.SkipNext
import androidx.compose.material.icons.filled.SkipPrevious
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import uniffi.anilot_ffi.PlayerHandle

/*
 * Управление встроенным плеером (телефон).
 *
 * На экране — только то, что нужно каждую секунду: «назад», название, шестерёнка «Настройки», перемотка, пауза,
 * соседние серии и полоса прогресса. Всё остальное (скорость, аудио, субтитры, качество, шейдеры, покадровый
 * просмотр, PiP, информация) спрятано в панель «Настройки», которая выезжает справа по нажатию на шестерёнку.
 *
 * `panel` — какая страница настроек открыта: "" — панель закрыта, "menu" — список разделов, остальное — раздел.
 */

private val Scrim = Color(0x66000000)
private val PanelBg = Color(0xF2121212)

@Composable
internal fun Controls(
    h: PlayerHandle, s: PSnapshot, req: PlayerLaunchRequest, profiles: List<PShaderProfile>,
    panel: String, setPanel: (String) -> Unit,
    seeking: Float?, setSeeking: (Float?) -> Unit, poke: () -> Unit, activity: PlayerActivity,
    scope: CoroutineScope, stepEpisode: (Int) -> Unit,
) {
    fun io(block: () -> Unit) { poke(); scope.launch(Dispatchers.IO) { runCatching(block) } }
    val settingsOpen = panel.isNotEmpty()
    val loading = s.state == "Loading" || s.state == "Buffering"

    Box(Modifier.fillMaxSize()) {
        Column(Modifier.fillMaxSize().safeDrawingPadding()) {
            // Верх: назад · название · настройки
            Row(
                Modifier.fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color(0xB3000000), Color.Transparent)))
                    .padding(horizontal = 4.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(onClick = { activity.finish() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Назад", tint = Color.White) }
                Text(req.title, Modifier.weight(1f).padding(horizontal = 4.dp), maxLines = 1, fontSize = 15.sp, color = Color.White)
                if (s.hwdec.isHardware) Text("HW", fontSize = 11.sp, color = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(end = 4.dp))
                IconButton(onClick = { poke(); setPanel(if (settingsOpen) "" else "menu") }) {
                    Icon(Icons.Default.Settings, "Настройки", tint = if (settingsOpen) MaterialTheme.colorScheme.primary else Color.White)
                }
            }
            Spacer(Modifier.weight(1f))
            // Низ: время · полоса прогресса · длительность
            Row(
                Modifier.fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xB3000000))))
                    .padding(horizontal = 16.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                val value = seeking ?: s.progress
                Text(fmt(if (seeking != null) seeking * s.duration else s.position), fontSize = 12.sp, color = Color.White)
                Slider(
                    value = value, onValueChange = { setSeeking(it); poke() },
                    onValueChangeFinished = { seeking?.let { f -> io { h.seek(f * s.duration, "default") } }; setSeeking(null) },
                    modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
                )
                Text(fmt(s.duration), fontSize = 12.sp, color = Color.White)
            }
        }

        // Центр: предыдущая серия · −10 · пауза · +10 · следующая серия
        if (!loading) {
            Row(Modifier.align(Alignment.Center), horizontalArrangement = Arrangement.spacedBy(20.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onClick = { poke(); stepEpisode(-1) }, modifier = Modifier.size(48.dp)) { Icon(Icons.Default.SkipPrevious, "Предыдущая серия", tint = Color.White, modifier = Modifier.size(30.dp)) }
                IconButton(onClick = { io { h.seekRelative(-10.0, "default") } }, modifier = Modifier.size(48.dp)) { Icon(Icons.Default.Replay10, "−10 с", tint = Color.White, modifier = Modifier.size(34.dp)) }
                IconButton(onClick = { io { h.togglePause() } }, modifier = Modifier.size(68.dp)) {
                    Icon(if (s.playing) Icons.Default.Pause else Icons.Default.PlayArrow, if (s.playing) "Пауза" else "Играть", tint = Color.White, modifier = Modifier.size(52.dp))
                }
                IconButton(onClick = { io { h.seekRelative(10.0, "default") } }, modifier = Modifier.size(48.dp)) { Icon(Icons.Default.Forward10, "+10 с", tint = Color.White, modifier = Modifier.size(34.dp)) }
                IconButton(onClick = { poke(); stepEpisode(1) }, modifier = Modifier.size(48.dp)) { Icon(Icons.Default.SkipNext, "Следующая серия", tint = Color.White, modifier = Modifier.size(30.dp)) }
            }
        }

        // Панель «Настройки»
        if (settingsOpen) {
            Box(
                Modifier.fillMaxSize().background(Scrim)
                    .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) { setPanel("") },
            )
            SettingsPanel(h, s, profiles, panel, setPanel, activity, ::io, Modifier.align(Alignment.CenterEnd))
        }
    }
}

@Composable
private fun SettingsPanel(
    h: PlayerHandle, s: PSnapshot, profiles: List<PShaderProfile>, page: String, setPage: (String) -> Unit,
    activity: PlayerActivity, io: (() -> Unit) -> Unit, modifier: Modifier,
) {
    fun name(t: PTrack) = listOf(t.title, t.lang).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "Дорожка ${t.id}" }
    val title = when (page) {
        "speed" -> "Скорость"; "audio" -> "Аудио"; "subs" -> "Субтитры"; "quality" -> "Качество"
        "shaders" -> "Шейдеры"; "info" -> "Информация"; else -> "Настройки"
    }
    // Ширина как в iOS: 60% экрана, но не уже 280 и не шире 360 dp. Прежняя цепочка `widthIn(max).fillMaxWidth(0.55f)
    // .widthIn(min)` считала долю от уже ограниченных 360 dp (≈200 dp) и в итоге всегда давала узкие 260 dp.
    val panelWidth = (LocalConfiguration.current.screenWidthDp * 0.6f).coerceIn(280f, 360f).dp
    Column(
        modifier.fillMaxHeight().width(panelWidth)
            .background(PanelBg).safeDrawingPadding()
            // Нажатия по самой панели не должны закрывать её (скрим лежит под ней).
            .clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {},
    ) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            if (page != "menu") IconButton(onClick = { setPage("menu") }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "К списку", tint = Color.White) }
            else Spacer(Modifier.width(12.dp))
            Text(title, Modifier.weight(1f), fontSize = 17.sp, color = Color.White)
            IconButton(onClick = { setPage("") }) { Icon(Icons.Default.Close, "Закрыть", tint = Color.White) }
        }
        HorizontalDivider(color = Color(0x26FFFFFF))
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {
            when (page) {
                "speed" -> listOf(0.5, 0.75, 1.0, 1.25, 1.5, 2.0).forEach { v ->
                    OptionRow("$v×", kotlin.math.abs(s.speed - v) < 0.01) { io { h.setSpeed(v) } }
                }
                "audio" -> {
                    s.audioTracks.forEach { t -> OptionRow(name(t), s.activeAudio == t.id) { io { h.selectAudio(t.id) } } }
                    if (s.audioTracks.isEmpty()) Hint("Дорожки появятся после загрузки")
                }
                "subs" -> {
                    OptionRow("Выкл", s.activeSubtitle == null) { io { h.selectSubtitle(null) } }
                    s.subtitleTracks.forEach { t ->
                        OptionRow(name(t) + if (t.codec == "ass" || t.codec == "ssa") " · ASS" else "", s.activeSubtitle == t.id) { io { h.selectSubtitle(t.id) } }
                    }
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Задержка ${"%+.1f".format(s.subDelay)} с", Modifier.weight(1f), fontSize = 14.sp, color = Color.White)
                        OutlinedButton(onClick = { io { h.setSubtitleDelay(s.subDelay - 0.5) } }) { Text("−0.5") }
                        OutlinedButton(onClick = { io { h.setSubtitleDelay(s.subDelay + 0.5) } }) { Text("+0.5") }
                    }
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Размер", Modifier.weight(1f), fontSize = 14.sp, color = Color.White)
                        OutlinedButton(onClick = { io { h.setSubtitleScale(0.9) } }) { Text("A−") }
                        OutlinedButton(onClick = { io { h.setSubtitleScale(1.2) } }) { Text("A+") }
                    }
                }
                "quality" -> {
                    s.qualityVariants.forEach { q ->
                        OptionRow(if (q.label.all { it.isDigit() }) "${q.label}p" else q.label, s.activeQuality == q.label) { io { h.selectQuality(q.label) } }
                    }
                    if (s.videoTracks.size > 1) {
                        OptionRow("HLS: авто", s.activeVideo == null) { io { h.selectVideoTrack(null) } }
                        s.videoTracks.forEach { t -> OptionRow(if (t.height > 0) "${t.height}p" else "Видео ${t.id}", s.activeVideo == t.id) { io { h.selectVideoTrack(t.id) } } }
                    }
                    if (s.qualityVariants.isEmpty() && s.videoTracks.size <= 1) Hint("Других вариантов качества нет")
                }
                "shaders" -> {
                    OptionRow("Выкл", s.shaderProfile == null) { io { h.setShaderProfile(null) } }
                    profiles.forEach { p -> OptionRow(p.name.removePrefix("Anime4K · "), s.shaderProfile == p.id) { io { h.setShaderProfile(p.id) } } }
                    if (profiles.any { it.id == s.shaderProfile && it.weight == "Heavy" }) Hint("Тяжёлый профиль: на телефоне возможны пропуски кадров — выберите «Fast».", Color(0xFFFFB066))
                    s.shaderErrors.take(3).forEach { Hint(it, Color(0xFFFF6B6B)) }
                }
                "info" -> {
                    Hint("Видео: ${s.video.width}×${s.video.height} ${s.video.codec} ${"%.2f".format(s.video.fps)} к/с")
                    Hint("Видеовыход: ${s.video.vo} ${s.video.gpuApi}")
                    Hint("Декодирование: " + if (s.hwdec.isHardware) "аппаратное (${s.hwdec.active})" else "программное" + (s.hwdec.fallbackReason?.let { " — $it" } ?: ""))
                }
                else -> {
                    fun active(tracks: List<PTrack>, id: Long?) = tracks.firstOrNull { it.id == id }?.let { name(it) } ?: "Выкл"
                    MenuRow("Скорость", "${s.speed}×") { setPage("speed") }
                    MenuRow("Аудио", active(s.audioTracks, s.activeAudio)) { setPage("audio") }
                    MenuRow("Субтитры", active(s.subtitleTracks, s.activeSubtitle)) { setPage("subs") }
                    MenuRow("Качество", s.activeQuality.ifBlank { "Авто" }.let { if (it.all { c -> c.isDigit() }) "${it}p" else it }) { setPage("quality") }
                    MenuRow("Шейдеры", profiles.firstOrNull { it.id == s.shaderProfile }?.name?.removePrefix("Anime4K · ") ?: "Выкл") { setPage("shaders") }
                    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Покадрово", Modifier.weight(1f), fontSize = 15.sp, color = Color.White)
                        OutlinedButton(onClick = { io { h.frameStep(false) } }) { Text("◂|") }
                        OutlinedButton(onClick = { io { h.frameStep(true) } }) { Text("|▸") }
                    }
                    if (s.pip.supported) MenuRow("Картинка в картинке", "") { setPage(""); activity.enterPip() }
                    MenuRow("Информация", if (s.hwdec.isHardware) "HW ${s.hwdec.active}" else "SW") { setPage("info") }
                }
            }
        }
    }
}

@Composable
private fun MenuRow(title: String, value: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), fontSize = 15.sp, color = Color.White)
        if (value.isNotEmpty()) Text(value, fontSize = 13.sp, color = Color.Gray, maxLines = 1, modifier = Modifier.padding(start = 8.dp, end = 4.dp).widthIn(max = 140.dp))
        Icon(Icons.Default.ChevronRight, null, tint = Color.Gray)
    }
}

@Composable
private fun OptionRow(label: String, selected: Boolean, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, Modifier.weight(1f), fontSize = 15.sp, color = if (selected) MaterialTheme.colorScheme.primary else Color.White)
        if (selected) Icon(Icons.Default.Check, null, tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun Hint(text: String, color: Color = Color.Gray) {
    Text(text, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), fontSize = 13.sp, color = color)
}
