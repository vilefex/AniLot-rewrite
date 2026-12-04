package dev.anilot.app

import android.app.PictureInPictureParams
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Bundle
import android.util.Rational
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.anilot_ffi.PlayerHeader
import uniffi.anilot_ffi.PlayerHandle
import uniffi.anilot_ffi.PlayerSessionRequest
import uniffi.anilot_ffi.PlayerQualitySource
import uniffi.anilot_ffi.PlayerSkipSpan
import uniffi.anilot_ffi.PlayerSubtitleSource
import java.io.File

/** Всё, что нужно встроенному плееру для серии (заголовки не попадают в Intent и логи). */
data class PlayerLaunchRequest(
    val media: ResolvedMedia, val url: String, val title: String, val markers: SkipMarkers?,
    val releaseId: Long, val sourceId: Long, val position: Long, val index: Int, val count: Int,
    val releaseTitle: String, val episodeName: String,
)

/** Передача данных в `PlayerActivity` в памяти процесса: заголовки и ссылки не сериализуются в Intent. */
object PlayerLaunch {
    var request: PlayerLaunchRequest? = null
    var step: (suspend (Int) -> PlayerLaunchRequest?)? = null
    var onWatched: ((Long) -> Unit)? = null

    fun start(ctx: Context, req: PlayerLaunchRequest, step: (suspend (Int) -> PlayerLaunchRequest?)?, onWatched: ((Long) -> Unit)?) {
        request = req; this.step = step; this.onWatched = onWatched
        ctx.startActivity(Intent(ctx, PlayerActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}

fun PlayerLaunchRequest.toFfi(startSecs: Double): PlayerSessionRequest {
    fun span(l: List<Double>?) = l?.takeIf { it.size == 2 }?.let { PlayerSkipSpan(it[0], it[1]) }
    return PlayerSessionRequest(
        url = url, title = title,
        headers = media.headers.map { PlayerHeader(it.name, it.value) },
        startSecs = startSecs,
        subtitles = media.subtitles.map { PlayerSubtitleSource(it.url, it.label, "") },
        variants = media.variants.map { PlayerQualitySource(it.label, it.url) },
        quality = media.variants.firstOrNull { it.url == url }?.label ?: "",
        opening = span(markers?.opening), ending = span(markers?.ending), recap = span(markers?.recap),
        releaseId = releaseId, sourceId = sourceId, position = position,
        index = index.toUInt(), count = count.toUInt(), releaseTitle = releaseTitle, episodeName = episodeName,
    )
}

class PlayerActivity : ComponentActivity() {
    private var handle: PlayerHandle? = null
    private var pipAllowed = true
    val pipActive = mutableStateOf(false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Api.init(applicationContext)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val req = PlayerLaunch.request
        if (req == null || !PlayerNative.available) { finish(); return }
        // Один PlayerHandle на экран: поворот не пересоздаёт активность (configChanges), состояние сохраняется.
        // Шейдеры Anime4K лежат в assets/shaders; ядру нужен обычный каталог.
        val shaderDir = File(filesDir, "shaders").apply { mkdirs() }
        runCatching {
            assets.list("shaders")?.forEach { name ->
                val out = File(shaderDir, name)
                if (!out.exists()) assets.open("shaders/$name").use { i -> out.outputStream().use { o -> i.copyTo(o) } }
            }
        }
        val h = Api.newPlayer(shaderDir.absolutePath)
        handle = h
        h.setPipSupported(Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && packageManager.hasSystemFeature("android.software.picture_in_picture"))
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(primary = Color(0xFFFF8A1F), background = Color.Black, surface = Color(0xFF111111))) {
                PlayerScreen(h, req, this)
            }
        }
    }

    fun enterPip() {
        if (!pipAllowed || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        runCatching {
            enterPictureInPictureMode(PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9)).build())
        }
    }

    fun setImmersive(on: Boolean) {
        val c = WindowInsetsControllerCompat(window, window.decorView)
        if (on) { c.hide(WindowInsetsCompat.Type.systemBars()); c.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE }
        else c.show(WindowInsetsCompat.Type.systemBars())
    }

    override fun onUserLeaveHint() {
        // Кнопка «Домой» во время воспроизведения → окно PiP.
        if (handle != null) enterPip()
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: android.content.res.Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        pipActive.value = isInPictureInPictureMode
        handle?.setPipActive(isInPictureInPictureMode)
    }

    override fun onStop() {
        super.onStop()
        // Свернули без PiP — ставим на паузу (позиция сохраняется ядром); в PiP воспроизведение продолжается.
        if (!pipActive.value && !isFinishing) runCatching { handle?.pause() }
    }

    override fun onDestroy() {
        super.onDestroy()
        val h = handle ?: return
        handle = null
        // Остановка потоков и mpv_terminate_destroy — вне главного потока.
        Thread({ runCatching { h.close() } }, "anilot-player-close").start()
        PlayerLaunch.request = null; PlayerLaunch.step = null; PlayerLaunch.onWatched = null
    }
}

@Composable
private fun PlayerScreen(h: PlayerHandle, first: PlayerLaunchRequest, activity: PlayerActivity) {
    val scope = rememberCoroutineScope()
    var snap by remember { mutableStateOf(PSnapshot()) }
    var current by remember { mutableStateOf(first) }
    var controls by remember { mutableStateOf(true) }
    var lastTouch by remember { mutableStateOf(System.nanoTime()) }
    var panel by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }
    var seeking by remember { mutableStateOf<Float?>(null) }
    var profiles by remember { mutableStateOf(emptyList<PShaderProfile>()) }
    val pip by activity.pipActive
    val id = remember { h.idValue().toLong() }

    fun poke() { controls = true; lastTouch = System.nanoTime() }

    suspend fun open(req: PlayerLaunchRequest) {
        current = req
        withContext(Dispatchers.IO) { runCatching { h.open(req.toFfi(0.0)) }.onFailure { message = it.message } }
    }

    LaunchedEffect(Unit) {
        open(first)
        profiles = withContext(Dispatchers.IO) { runCatching { PlayerJson.profiles(h.shaderProfiles()) }.getOrDefault(emptyList()) }
        // События приходят из Rust-потока; здесь — опрос очереди 10 раз в секунду (не опрос libmpv).
        while (isActive) {
            val batch = withContext(Dispatchers.IO) { runCatching { PlayerJson.events(h.pollEvents()) }.getOrDefault(emptyList()) }
            for (e in batch) when (e) {
                is PlayerEventUi.Snapshot -> snap = e.s
                is PlayerEventUi.Error -> if (!e.willRetry) message = e.message
                is PlayerEventUi.Watched -> PlayerLaunch.onWatched?.invoke(current.position)
                is PlayerEventUi.ShaderError -> message = e.message
                is PlayerEventUi.Ended -> if (e.nextEpisode) PlayerLaunch.step?.let { step ->
                    runCatching { step(1) }.getOrNull()?.let { open(it) }
                }
            }
            if (controls && snap.playing && System.nanoTime() - lastTouch > 3_500_000_000L && panel.isEmpty()) controls = false
            delay(100)
        }
    }
    LaunchedEffect(controls, pip) { activity.setImmersive(!controls || pip) }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        // Нативная видеоповерхность: SurfaceView → Surface передаётся Rust-рендереру через JNI.
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                SurfaceView(ctx).apply {
                    holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) {
                            val surface = holder.surface
                            // attach создаёт mpv (dlopen + initialize) — не в главном потоке.
                            Thread({ if (!PlayerNative.nativeAttachSurface(id, surface)) message = "Не удалось запустить libmpv" }, "anilot-player-attach").start()
                        }
                        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = PlayerNative.nativeSurfaceChanged(id, width, height)
                        override fun surfaceDestroyed(holder: SurfaceHolder) = PlayerNative.nativeDetachSurface(id)
                    })
                }
            },
        )
        // Жесты: двойной тап — ±10 с, вертикальный свайп справа — громкость, слева — яркость.
        Row(Modifier.fillMaxSize()) {
            for (side in 0..1) {
                Box(
                    Modifier.weight(1f).fillMaxHeight()
                        .pointerInput(side) {
                            detectTapGestures(
                                onTap = { if (controls) controls = false else poke() },
                                onDoubleTap = { scope.launch(Dispatchers.IO) { runCatching { h.seekRelative(if (side == 0) -10.0 else 10.0, "default") } }; poke() },
                            )
                        }
                        .pointerInput(side) {
                            detectVerticalDragGestures { _, dy ->
                                val d = -dy / 600f
                                if (side == 1) scope.launch(Dispatchers.IO) { runCatching { h.setVolume((snap.volume + d * 100).coerceIn(0.0, 130.0)) } }
                                else {
                                    val lp = activity.window.attributes
                                    val cur = if (lp.screenBrightness < 0) 0.5f else lp.screenBrightness
                                    lp.screenBrightness = (cur + d).coerceIn(0.02f, 1f)
                                    activity.window.attributes = lp
                                }
                                poke()
                            }
                        },
                )
            }
        }
        if (snap.state == "Loading" || snap.state == "Buffering") CircularProgressIndicator(Modifier.align(Alignment.Center), color = MaterialTheme.colorScheme.primary)
        val err = message ?: snap.error
        if (err != null && !pip) Text(err, color = Color(0xFFFF6B6B), modifier = Modifier.align(Alignment.Center).background(Color(0xCC000000)).padding(12.dp))

        if (controls && !pip) Controls(h, snap, current, profiles, panel, { panel = if (panel == it) "" else it }, seeking, { seeking = it }, ::poke, activity, scope) { delta ->
            PlayerLaunch.step?.let { step -> scope.launch { runCatching { step(delta) }.getOrNull()?.let { open(it) } ?: run { message = "Нет такой серии" } } }
        }
    }
}

@Composable
private fun Controls(
    h: PlayerHandle, s: PSnapshot, req: PlayerLaunchRequest, profiles: List<PShaderProfile>, panel: String, togglePanel: (String) -> Unit,
    seeking: Float?, setSeeking: (Float?) -> Unit, poke: () -> Unit, activity: PlayerActivity,
    scope: kotlinx.coroutines.CoroutineScope, stepEpisode: (Int) -> Unit,
) {
    fun io(block: () -> Unit) { poke(); scope.launch(Dispatchers.IO) { runCatching(block) } }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().background(Color(0x99000000)).padding(8.dp), verticalAlignment = Alignment.CenterVertically) {
            TextButton(onClick = { activity.finish() }) { Text("‹ Назад") }
            Text(req.title, Modifier.weight(1f), maxLines = 1, fontSize = 14.sp)
            if (s.hwdec.isHardware) Text("HW ${s.hwdec.active}", fontSize = 11.sp, color = MaterialTheme.colorScheme.primary)
            else if (s.state != "Idle" && s.state != "Loading") Text("SW", fontSize = 11.sp, color = Color.Gray)
            if (s.pip.supported) TextButton(onClick = { activity.enterPip() }) { Text("PiP") }
        }
        Spacer(Modifier.weight(1f))
        s.skip.active?.let { seg ->
            Button(onClick = { io { h.skipCurrent() } }, modifier = Modifier.align(Alignment.End).padding(12.dp)) {
                Text(when (seg.kind) { "Opening" -> "Пропустить опенинг"; "Ending" -> "Пропустить эндинг"; else -> "Пропустить рекап" })
            }
        }
        if (panel.isNotEmpty()) Panel(h, s, profiles, panel, ::io)
        Column(Modifier.fillMaxWidth().background(Color(0xB3000000)).padding(horizontal = 12.dp, vertical = 6.dp)) {
            val value = seeking ?: s.progress
            Slider(
                value = value, onValueChange = { setSeeking(it); poke() },
                onValueChangeFinished = { seeking?.let { f -> io { h.seek(f * s.duration, "default") } }; setSeeking(null) },
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("${fmt(s.position)} / ${fmt(s.duration)}", fontSize = 12.sp)
                if (s.state == "Buffering") Text("  буфер ${s.bufferingPercent.toInt()}%", fontSize = 12.sp, color = Color.Gray)
                Spacer(Modifier.weight(1f))
                TextButton(onClick = { io { h.frameStep(false) } }) { Text("◂|") }
                TextButton(onClick = { io { h.frameStep(true) } }) { Text("|▸") }
            }
            Row(Modifier.horizontalScroll(rememberScrollState()), verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = { poke(); stepEpisode(-1) }) { Text("‹ Серия") }
                TextButton(onClick = { io { h.seekRelative(-10.0, "default") } }) { Text("−10") }
                Button(onClick = { io { h.togglePause() } }) { Text(if (s.playing) "❚❚" else "▶") }
                TextButton(onClick = { io { h.seekRelative(10.0, "default") } }) { Text("+10") }
                TextButton(onClick = { poke(); stepEpisode(1) }) { Text("Серия ›") }
                for ((id, label) in listOf("speed" to "${s.speed}×", "audio" to "Аудио", "subs" to "Субтитры", "quality" to "Качество", "shaders" to "Шейдеры", "info" to "Инфо")) {
                    FilterChip(selected = panel == id, onClick = { poke(); togglePanel(id) }, label = { Text(label, fontSize = 12.sp) }, modifier = Modifier.padding(horizontal = 2.dp))
                }
            }
        }
    }
}

@Composable
private fun Panel(h: PlayerHandle, s: PSnapshot, profiles: List<PShaderProfile>, panel: String, io: (() -> Unit) -> Unit) {
    Column(Modifier.fillMaxWidth().background(Color(0xE6101010)).padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        fun name(t: PTrack) = listOf(t.title, t.lang).filter { it.isNotBlank() }.joinToString(" · ").ifBlank { "Дорожка ${t.id}" }
        when (panel) {
            "speed" -> Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf(0.5, 0.75, 1.0, 1.25, 1.5, 2.0).forEach { v -> FilterChip(selected = s.speed == v, onClick = { io { h.setSpeed(v) } }, label = { Text("$v×") }) }
            }
            "audio" -> Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                s.audioTracks.forEach { t -> FilterChip(selected = s.activeAudio == t.id, onClick = { io { h.selectAudio(t.id) } }, label = { Text(name(t)) }) }
                if (s.audioTracks.isEmpty()) Text("Дорожки появятся после загрузки", color = Color.Gray)
            }
            "subs" -> {
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    FilterChip(selected = s.activeSubtitle == null, onClick = { io { h.selectSubtitle(null) } }, label = { Text("Выкл") })
                    s.subtitleTracks.forEach { t -> FilterChip(selected = s.activeSubtitle == t.id, onClick = { io { h.selectSubtitle(t.id) } }, label = { Text(name(t) + if (t.codec == "ass" || t.codec == "ssa") " · ASS" else "") }) }
                }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Задержка ${"%+.1f".format(s.subDelay)}с")
                    OutlinedButton(onClick = { io { h.setSubtitleDelay(s.subDelay - 0.5) } }) { Text("−0.5") }
                    OutlinedButton(onClick = { io { h.setSubtitleDelay(s.subDelay + 0.5) } }) { Text("+0.5") }
                    OutlinedButton(onClick = { io { h.setSubtitleScale(0.9) } }) { Text("A−") }
                    OutlinedButton(onClick = { io { h.setSubtitleScale(1.2) } }) { Text("A+") }
                }
            }
            "quality" -> Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                s.qualityVariants.forEach { q -> FilterChip(selected = s.activeQuality == q.label, onClick = { io { h.selectQuality(q.label) } }, label = { Text(if (q.label.all { it.isDigit() }) "${q.label}p" else q.label) }) }
                if (s.videoTracks.size > 1) {
                    FilterChip(selected = false, onClick = { io { h.selectVideoTrack(null) } }, label = { Text("HLS: авто") })
                    s.videoTracks.forEach { t -> FilterChip(selected = s.activeVideo == t.id, onClick = { io { h.selectVideoTrack(t.id) } }, label = { Text(if (t.height > 0) "${t.height}p" else "Видео ${t.id}") }) }
                }
            }
            "shaders" -> {
                Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    FilterChip(selected = s.shaderProfile == null, onClick = { io { h.setShaderProfile(null) } }, label = { Text("Выкл") })
                    profiles.forEach { p -> FilterChip(selected = s.shaderProfile == p.id, onClick = { io { h.setShaderProfile(p.id) } }, label = { Text(p.name.removePrefix("Anime4K · ")) }) }
                }
                if (profiles.any { it.id == s.shaderProfile && it.weight == "Heavy" }) Text("Тяжёлый профиль: на телефоне возможны пропуски кадров — выберите «Fast».", fontSize = 12.sp, color = Color(0xFFFFB066))
                s.shaderErrors.take(3).forEach { Text(it, fontSize = 12.sp, color = Color(0xFFFF6B6B)) }
            }
            "info" -> {
                Text("Видео: ${s.video.width}×${s.video.height} ${s.video.codec} ${"%.2f".format(s.video.fps)} к/с", fontSize = 12.sp)
                Text("Видеовыход: ${s.video.vo} ${s.video.gpuApi}", fontSize = 12.sp)
                Text("Декодирование: " + if (s.hwdec.isHardware) "аппаратное (${s.hwdec.active})" else "программное" + (s.hwdec.fallbackReason?.let { " — $it" } ?: ""), fontSize = 12.sp)
            }
        }
    }
}

private fun fmt(sec: Double): String {
    val t = sec.coerceAtLeast(0.0).toLong()
    return if (t >= 3600) "%d:%02d:%02d".format(t / 3600, t / 60 % 60, t % 60) else "%d:%02d".format(t / 60, t % 60)
}

/** Раздел «Встроенный плеер» в настройках: меняет общую Rust-модель `PlayerSettings`. */
@Composable
fun BuiltinPlayerSettings() {
    val scope = rememberCoroutineScope()
    var json by remember { mutableStateOf<kotlinx.serialization.json.JsonObject?>(null) }
    LaunchedEffect(Unit) { json = withContext(Dispatchers.IO) { runCatching { PlayerJson.json.parseToJsonElement(Api.playerSettingsJson()) as kotlinx.serialization.json.JsonObject }.getOrNull() } }
    val cur = json ?: return
    fun update(key: String, value: kotlinx.serialization.json.JsonElement) {
        val next = kotlinx.serialization.json.JsonObject(cur + (key to value))
        json = next
        scope.launch(Dispatchers.IO) { runCatching { Api.savePlayerSettingsJson(next.toString()) } }
    }
    fun str(k: String) = cur[k]?.let { (it as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull }
    fun num(k: String) = cur[k]?.let { (it as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull?.toDoubleOrNull() }
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text("Аппаратное декодирование", fontSize = 14.sp)
        val hw = cur["hwdec"]
        val hwName = when { hw is kotlinx.serialization.json.JsonPrimitive -> hw.content; hw is kotlinx.serialization.json.JsonObject -> hw.keys.firstOrNull() ?: "Auto"; else -> "Auto" }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = hwName == "Auto", onClick = { update("hwdec", kotlinx.serialization.json.JsonPrimitive("Auto")) }, label = { Text("Авто (MediaCodec)") })
            FilterChip(selected = hwName == "Off", onClick = { update("hwdec", kotlinx.serialization.json.JsonPrimitive("Off")) }, label = { Text("Выкл") })
        }
        Text("Размер субтитров", fontSize = 14.sp)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf(0.8, 1.0, 1.2, 1.5).forEach { v -> FilterChip(selected = num("sub_scale") == v, onClick = { update("sub_scale", kotlinx.serialization.json.JsonPrimitive(v)) }, label = { Text("${(v * 100).toInt()}%") }) }
        }
        Text("При ошибке воспроизведения", fontSize = 14.sp)
        Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            listOf("Stay" to "Показать ошибку", "Retry" to "Повторить", "Close" to "Закрыть").forEach { (k, l) -> FilterChip(selected = str("on_error") == k, onClick = { update("on_error", kotlinx.serialization.json.JsonPrimitive(k)) }, label = { Text(l) }) }
        }
        Note2("Профили Anime4K выбираются прямо в плеере (кнопка «Шейдеры»). Файлы шейдеров кладутся в каталог shaders приложения при сборке.")
    }
}

@Composable private fun Note2(text: String) = Text(text, fontSize = 12.sp, color = Color.Gray)
