@file:OptIn(ExperimentalMaterial3Api::class)

package dev.anilot.app

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Block
import androidx.compose.material.icons.outlined.Cloud
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Movie
import androidx.compose.material.icons.outlined.Palette
import androidx.compose.material.icons.outlined.Person
import androidx.compose.material.icons.outlined.PlayCircle
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material.icons.outlined.SystemUpdate
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Код OAuth из `anilot://shikimori?code=…` (кладёт MainActivity, забирает экран Shikimori). */
object DeepLinks {
    var shikiCode by mutableStateOf<String?>(null)
}

private fun quote(v: String) = "\"" + v.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

/** Хаб настроек: те же группы и пункты, что в «Настройках» desktop-версии. */
@Composable
fun SettingsHub(onNav: (String) -> Unit, onLogin: () -> Unit, onBack: (() -> Unit)? = null) {
    Column(Modifier.fillMaxSize()) {
        if (onBack != null) ScreenBar("Настройки", onBack)
        SettingsHubContent(onNav, onLogin, showTitle = onBack == null)
    }
}

@Composable
private fun SettingsHubContent(onNav: (String) -> Unit, onLogin: () -> Unit, showTitle: Boolean) {
    val s = Prefs.settings
    val scope = rememberCoroutineScope()
    var version by remember { mutableStateOf("") }
    var accounts by remember { mutableStateOf(0) }
    var shiki by remember { mutableStateOf<ShikiState?>(null) }
    LaunchedEffect(Unit) {
        version = runCatching { Api.version() }.getOrDefault("")
        accounts = runCatching { Api.savedAccounts().size }.getOrDefault(0)
        shiki = runCatching { Api.shikiState() }.getOrNull()
    }
    val quality = if (s.preferredQuality == "auto") "авто" else "${s.preferredQuality}p"
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        if (showTitle) item { Text("Настройки", Modifier.padding(16.dp), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold) }
        item {
            AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
                Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Column(Modifier.weight(1f)) {
                        Text(if (Auth.authorized) Auth.info.login.ifBlank { "Аккаунт Anixart" } else "Вы не вошли", fontWeight = FontWeight.Bold)
                        Text(if (Auth.authorized) "Аккаунт Anixart" else "Нужен для закладок, истории и синхронизации", fontSize = 12.sp, color = pal.muted)
                    }
                    if (Auth.authorized) AniButton("Выйти", primary = false) { scope.launch { Api.signOut(); Auth.refresh() } }
                    else AniButton("Войти", onClick = onLogin)
                }
            }
        }
        item { SectionTitle("Основное") }
        item { NavRow(Icons.Outlined.Person, "Аккаунт", if (accounts == 0) "Вход и запомненные пароли" else "Запомнено аккаунтов: $accounts") { onNav("settings/account") } }
        item { NavRow(Icons.Outlined.Palette, "Внешний вид", "${if (s.theme == "Light") "Светлая" else "Тёмная"} тема, свой цвет акцента") { onNav("settings/look") } }
        item { SectionTitle("Просмотр") }
        item { NavRow(Icons.Outlined.Movie, "Плеер", "${playerLabel(s.player)} · качество $quality") { onNav("settings/player") } }
        item { NavRow(Icons.Outlined.PlayCircle, "Воспроизведение", "Источник, AniSkip, следующая серия") { onNav("settings/behavior") } }
        item { SectionTitle("Сервисы") }
        item { NavRow(Icons.Outlined.Cloud, "Shikimori", shiki?.nickname?.let { "Подключён: $it" } ?: "Синхронизация списков") { onNav("settings/shikimori") } }
        item { NavRow(Icons.Outlined.Language, "Сеть и картинки", "Резервный адрес API, прокси для обложек") { onNav("settings/network") } }
        item { SectionTitle("Приложение") }
        item { NavRow(Icons.Outlined.Storage, "Данные и кэш", "Обложки, загрузки, история поиска") { onNav("settings/data") } }
        item { NavRow(Icons.Outlined.SystemUpdate, "Обновления", "Установлена версия $version") { onNav("settings/updates") } }
        item { NavRow(Icons.Outlined.Info, "О приложении", "AniLot $version") { onNav("settings/about") } }
    }
}

private val playerOptions = listOf("Builtin" to "Встроенный (libmpv)", "Mpv" to "mpv-android", "Vlc" to "VLC", "System" to "Системный выбор", "CopyLink" to "Скопировать ссылку")

private fun playerLabel(id: String) = playerOptions.firstOrNull { it.first == id }?.second ?: id

@Composable
private fun SettingsPageScaffold(title: String, onBack: () -> Unit, content: @Composable () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        ScreenBar(title, onBack)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) { content() }
    }
}

@Composable
fun SettingsPage(route: String, onBack: () -> Unit, onLogin: () -> Unit) {
    when (route) {
        "account" -> AccountSettings(onBack, onLogin)
        "look" -> AppearanceSettings(onBack)
        "player" -> PlayerSettings(onBack)
        "behavior" -> BehaviorSettings(onBack)
        "shikimori" -> ShikimoriSettings(onBack)
        "network" -> NetworkSettings(onBack)
        "data" -> DataSettings(onBack)
        "updates" -> UpdateSettings(onBack)
        else -> AboutSettings(onBack)
    }
}

@Composable
private fun setter(): (String, String) -> Unit {
    val scope = rememberCoroutineScope()
    return { key, json -> scope.launch { runCatching { Prefs.set(key, json) } } }
}

@Composable
private fun AccountSettings(onBack: () -> Unit, onLogin: () -> Unit) {
    val s = Prefs.settings
    val set = setter()
    val scope = rememberCoroutineScope()
    var saved by remember { mutableStateOf(emptyList<String>()) }
    LaunchedEffect(Unit) { saved = runCatching { Api.savedAccounts() }.getOrDefault(emptyList()) }
    SettingsPageScaffold("Аккаунт", onBack) {
        AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
            Row(Modifier.padding(14.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Column(Modifier.weight(1f)) {
                    if (Auth.authorized) {
                        Text(Auth.info.login, fontWeight = FontWeight.Bold)
                        Text("Вы вошли в Anixart", fontSize = 13.sp, color = pal.success)
                    } else {
                        Text("Вы не вошли", fontWeight = FontWeight.Bold)
                        Text("Закладки, история и оценки доступны после входа", fontSize = 12.sp, color = pal.muted)
                    }
                }
                if (Auth.authorized) AniButton("Выйти", primary = false) { scope.launch { Api.signOut(); Auth.refresh() } }
                else AniButton("Войти", onClick = onLogin)
            }
        }
        SectionTitle("Запомненный вход")
        SwitchRow("Запоминать пароль на этом устройстве", s.rememberPassword) { set("remember_password", "$it") }
        Note("После выхода можно войти снова одним нажатием: выберите аккаунт на экране входа. Пароль хранится на устройстве в обфусцированном виде — это не шифрование.")
        if (saved.isNotEmpty()) {
            SectionTitle("Сохранённые аккаунты")
            saved.forEach { name ->
                Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(name, Modifier.weight(1f))
                    FilterChip(selected = true, onClick = { scope.launch { runCatching { Auth.info = Api.signInSaved(name) } } }, label = { Text("Войти") })
                    FilterChip(selected = false, onClick = { scope.launch { Api.forgetAccount(name); saved = Api.savedAccounts() } }, label = { Text("Забыть") })
                }
            }
        }
    }
}

private val accents = listOf(0xFF8A1FL, 0xE53935L, 0xEC407AL, 0x8E24AAL, 0x3F51B5L, 0x039BE5L, 0x00ACC1L, 0x43A047L, 0xFFC107L)

@Composable
private fun AppearanceSettings(onBack: () -> Unit) {
    val s = Prefs.settings
    val set = setter()
    var hex by remember(s.accent) { mutableStateOf("%06X".format(s.accent)) }
    SettingsPageScaffold("Внешний вид", onBack) {
        SectionTitle("Тема")
        Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(selected = s.theme != "Light", onClick = { set("theme", quote("Dark")) }, label = { Text("Тёмная") })
            FilterChip(selected = s.theme == "Light", onClick = { set("theme", quote("Light")) }, label = { Text("Светлая") })
        }
        SectionTitle("Цвет акцента")
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            accents.forEach { c ->
                Box(
                    Modifier.size(36.dp).clip(CircleShape).background(Color(0xFF000000 or c))
                        .border(if (s.accent == c) 3.dp else 0.dp, pal.text, CircleShape)
                        .clickable { set("accent", c.toString()) },
                )
            }
        }
        OutlinedTextField(
            value = hex,
            onValueChange = { v ->
                hex = v.filter { it.isLetterOrDigit() }.take(6).uppercase()
                if (hex.length == 6) hex.toLongOrNull(16)?.let { set("accent", it.toString()) }
            },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            label = { Text("Свой цвет (HEX, RRGGBB)") },
            singleLine = true,
        )
        Note("Оранжевый #FF8A1F — основной цвет AniLot.")
    }
}

@Composable
private fun PlayerSettings(onBack: () -> Unit) {
    val s = Prefs.settings
    val set = setter()
    val qualities = listOf("1080", "720", "480", "360", "auto")
    val speeds = listOf(0.75, 1.0, 1.25, 1.5, 2.0)
    SettingsPageScaffold("Плеер", onBack) {
        SectionTitle("Внешний плеер")
        playerOptions.forEach { (id, label) ->
            Row(Modifier.fillMaxWidth().clickable { set("player", quote(id)) }.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                RadioButton(selected = s.player == id, onClick = { set("player", quote(id)) })
                Text(label)
            }
        }
        Note(if (s.player == "Builtin") "Встроенный плеер на libmpv: ASS/SSA, HLS, шейдеры Anime4K, аппаратное декодирование (MediaCodec), AniSkip, PiP. Внешние плееры остаются запасным вариантом." else "Серия открывается во внешнем плеере: mpv-android, VLC или системном.")
        BuiltinPlayerSettings()
        SectionTitle("Предпочитаемое качество")
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            qualities.forEach { q ->
                FilterChip(selected = s.preferredQuality == q, onClick = { set("preferred_quality", quote(q)) }, label = { Text(if (q == "auto") "Авто" else "${q}p") })
            }
        }
        SectionTitle("Скорость воспроизведения")
        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            speeds.forEach { v ->
                FilterChip(selected = s.playbackSpeed == v, onClick = { set("playback_speed", v.toString()) }, label = { Text("${v}×") })
            }
        }
    }
}

@Composable
private fun BehaviorSettings(onBack: () -> Unit) {
    val s = Prefs.settings
    val set = setter()
    SettingsPageScaffold("Воспроизведение", onBack) {
        SectionTitle("Серии")
        SwitchRow("Запоминать озвучку и источник", s.rememberSource) { set("remember_source", "$it") }
        SwitchRow("Искать метки опенингов и эндингов (AniSkip)", s.aniskip) { set("aniskip", "$it") }
        if (s.aniskip) SwitchRow("Пропускать опенинг в начале серии", s.autoSkip) { set("auto_skip", "$it") }
        SectionTitle("Прогресс просмотра")
        SwitchRow("Автоматически запускать следующую серию", s.autoNext) { set("auto_next", "$it") }
        SwitchRow("Запоминать позицию просмотра", s.savePosition) { set("save_position", "$it") }
        SwitchRow("Отмечать серию просмотренной при запуске", s.markWatched) { set("mark_watched", "$it") }
        Note("AniSkip на телефоне: если опенинг начинается в первые секунды серии, плеер запускается сразу после него (mpv-android и VLC). Метки также показываются при выборе качества. Отметка о просмотре ставится при запуске, потому что внешний плеер не сообщает приложению, когда серия закончилась.")
    }
}

@Composable
private fun NetworkSettings(onBack: () -> Unit) {
    val s = Prefs.settings
    val set = setter()
    SettingsPageScaffold("Сеть и картинки", onBack) {
        SectionTitle("Подключение к Anixart")
        SwitchRow("Альтернативное подключение", s.alternativeConnection) { set("alternative_connection", "$it") }
        Note("Использует резервный адрес API. Включите, если приложение не может загрузить ленту или войти.")
        SectionTitle("Обложки")
        SwitchRow("Прокси, если CDN обложек недоступен", s.imageProxyEnabled) { set("image_proxy_enabled", "$it") }
        var proxy by remember(s.imageProxy) { mutableStateOf(s.imageProxy) }
        OutlinedTextField(
            value = proxy, onValueChange = { proxy = it; set("image_proxy", quote(it.trim())) },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
            label = { Text("Свой прокси (https://proxy/?url={url})") }, singleLine = true,
        )
        Note("Обложки загружаются параллельно и сохраняются на устройстве в уменьшенном виде.")
    }
}

@Composable
private fun DataSettings(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val s = Prefs.settings
    val scope = rememberCoroutineScope()
    var cache by remember { mutableStateOf(0L) }
    var dl by remember { mutableStateOf(0L) }
    suspend fun reload() {
        cache = runCatching { Api.imageCacheSize() }.getOrDefault(0L)
        dl = runCatching { Api.downloadsSize() }.getOrDefault(0L)
    }
    LaunchedEffect(Unit) { reload() }
    SettingsPageScaffold("Данные и кэш", onBack) {
        AniCard(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp)) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                StatLine("Кэш обложек", formatSize(cache))
                StatLine("Скачанные серии", formatSize(dl))
                StatLine("Лимит кэша обложек", formatSize(s.maxCacheBytes))
            }
        }
        SectionTitle("Очистка")
        Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AniButton("Очистить кэш обложек", primary = false) {
                scope.launch { val n = Api.clearImageCache(); toast(ctx, "Освобождено ${formatSize(n)}"); reload() }
            }
        }
        Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
            AniButton("Очистить историю поиска", primary = false) {
                scope.launch { Api.clearSearchHistory(); toast(ctx, "История поиска очищена") }
            }
        }
        Note("Скачанные серии удаляются на вкладке «Загрузки».")
    }
}

@Composable
private fun StatLine(label: String, value: String) {
    Row(Modifier.fillMaxWidth()) {
        Text(label, Modifier.weight(1f), color = pal.muted)
        Text(value, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun UpdateSettings(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    var info by remember { mutableStateOf<UpdateInfo?>(null) }
    var busy by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    fun check() {
        busy = true; error = null
        scope.launch {
            try { info = Api.checkUpdate(); Prefs.reload() }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { error = e.message }
            finally { busy = false }
        }
    }
    LaunchedEffect(Unit) { check() }
    SettingsPageScaffold("Обновления", onBack) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            val i = info
            Text("Установлена версия ${i?.current.orEmpty()}", color = pal.muted)
            when {
                error != null -> Text(error.orEmpty(), color = pal.danger)
                i != null && !i.configured -> Text("Проверка обновлений не настроена в этой сборке (ANILOT_UPDATE_REPO).", color = pal.muted, fontSize = 13.sp)
                i != null && i.isNewer -> {
                    Text("Доступна новая версия: ${i.name.ifBlank { i.tag }}", fontWeight = FontWeight.Bold)
                    if (i.notes.isNotBlank()) Text(i.notes, fontSize = 13.sp, color = pal.muted, maxLines = 12)
                    AniButton("Страница релиза", primary = false) { Players.openUrl(ctx, i.pageUrl) }
                    i.assetUrl?.let { url -> AniButton("Скачать ${i.assetName.orEmpty()}") { Players.openUrl(ctx, url) } }
                }
                i != null -> Text("Установлена последняя версия", color = pal.success)
            }
            AniButton(if (busy) "Проверяем…" else "Проверить обновления", primary = false, enabled = !busy) { check() }
            Note("Приложение только сообщает о новой версии и даёт ссылку — установка выполняется вручную.")
        }
    }
}

@Composable
private fun AboutSettings(onBack: () -> Unit) {
    val ctx = LocalContext.current
    var version by remember { mutableStateOf("") }
    LaunchedEffect(Unit) { version = runCatching { Api.version() }.getOrDefault("") }
    SettingsPageScaffold("О приложении", onBack) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Text("AniLot", style = MaterialTheme.typography.headlineMedium, fontWeight = FontWeight.Bold, color = pal.accent)
            Text("Версия $version", color = pal.muted)
            Text("Неофициальный клиент Anixart. Не связан с командами Anixart и Shikimori.", fontSize = 14.sp)
            Text("Ядро на Rust (anilot-core) общее для desktop, Android и iOS. Видео открывается во внешних плеерах.", fontSize = 13.sp, color = pal.muted)
            AniButton("Исходный код", primary = false) { Players.openUrl(ctx, "https://github.com/vilefex/AniLot-rewrite") }
            AniButton("Сообщить о проблеме", primary = false) { Players.openUrl(ctx, "https://github.com/vilefex/AniLot-rewrite/issues") }
            Note("Иконки интерфейса — Lucide (ISC). Лицензия проекта — MIT.")
        }
    }
}

// ───────────────────────── Shikimori ─────────────────────────

@Composable
private fun ShikimoriSettings(onBack: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val set = setter()
    var state by remember { mutableStateOf(ShikiState()) }
    var status by remember { mutableStateOf(SyncStatus()) }
    var clientId by remember { mutableStateOf("") }
    var clientSecret by remember { mutableStateOf("") }
    var code by remember { mutableStateOf("") }
    var nickname by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }

    suspend fun reload() {
        val st = Api.shikiState()
        state = st
    }
    LaunchedEffect(Unit) {
        runCatching { reload() }
        clientId = state.clientId; clientSecret = state.clientSecret; nickname = state.lastImportNickname
        status = runCatching { Api.shikiStatus() }.getOrDefault(SyncStatus())
    }
    fun exchange(input: String) {
        busy = true
        scope.launch {
            try {
                val nick = Api.shikiExchangeCode(input)
                toast(ctx, "Подключён Shikimori: $nick")
                code = ""
                reload()
            } catch (e: CancellationException) { throw e }
            catch (e: Exception) { toast(ctx, e.message) }
            finally { busy = false }
        }
    }
    // Возврат из браузера по ссылке anilot://shikimori?code=…
    LaunchedEffect(DeepLinks.shikiCode) {
        DeepLinks.shikiCode?.let { exchange(it); DeepLinks.shikiCode = null }
    }
    // Пока идёт синхронизация — опрашиваем прогресс.
    LaunchedEffect(status.running) {
        while (status.running) {
            delay(500)
            status = runCatching { Api.shikiStatus() }.getOrDefault(status)
        }
    }

    fun start(block: suspend () -> Unit) {
        scope.launch {
            try { block(); status = Api.shikiStatus().copy(running = true) }
            catch (e: CancellationException) { throw e }
            catch (e: Exception) { toast(ctx, e.message) }
        }
    }

    SettingsPageScaffold("Shikimori", onBack) {
        SectionTitle("Приложение Shikimori (OAuth)")
        Note("1. Откройте shikimori.io/oauth/applications и создайте приложение с названием «AniLot».\n2. В поле Redirect URI вставьте оба адреса ниже (каждый на своей строке): один и тот же Client ID будет работать и на телефоне, и на ПК. Кнопка «Копировать оба адреса» копирует ровно то, что нужно.\n3. Скопируйте Client ID (и Client Secret, если он есть) в поля ниже.")
        val redirectUris = state.redirectUris.ifEmpty { listOf("http://127.0.0.1:53682/callback", "anilot://shikimori") }
        val redirectBlock = state.redirectBlock.ifBlank { redirectUris.joinToString("\n") }
        redirectUris.forEach { uri ->
            Row(Modifier.padding(horizontal = 16.dp, vertical = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                SelectionContainer(Modifier.weight(1f)) { Text(uri, fontSize = 13.sp, fontFamily = FontFamily.Monospace) }
                AniButton("Копировать", primary = false) { Players.copy(ctx, uri, "Redirect URI скопирован") }
            }
        }
        Note("Первый адрес принимает AniLot на ПК, второй (anilot://shikimori) открывает это приложение на Android и iPhone.")
        AniButton("Копировать оба адреса", modifier = Modifier.padding(horizontal = 16.dp)) {
            Players.copy(ctx, redirectBlock, "Оба Redirect URI скопированы — вставьте их в приложение Shikimori")
        }
        AniButton("Открыть страницу приложений", primary = false, modifier = Modifier.padding(16.dp, 8.dp)) {
            Players.openUrl(ctx, "https://shikimori.io/oauth/applications")
        }
        OutlinedTextField(clientId, { clientId = it }, Modifier.fillMaxWidth().padding(16.dp, 8.dp), label = { Text("Client ID") }, singleLine = true)
        OutlinedTextField(
            clientSecret, { clientSecret = it }, Modifier.fillMaxWidth().padding(16.dp, 0.dp),
            label = { Text("Client Secret (если есть)") }, singleLine = true, visualTransformation = PasswordVisualTransformation(),
        )
        Row(Modifier.padding(16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AniButton("Сохранить", primary = false) {
                scope.launch {
                    runCatching {
                        Prefs.set("shikimori_client_id", quote(clientId.trim()))
                        Prefs.set("shikimori_client_secret", quote(clientSecret.trim()))
                        reload()
                    }
                    toast(ctx, "Сохранено")
                }
            }
            if (state.authorized) {
                AniButton("Отключить", primary = false) { scope.launch { Api.shikiSignOut(); reload() } }
            } else {
                AniButton("Войти через Shikimori", enabled = !busy) {
                    scope.launch {
                        busy = true
                        try {
                            Prefs.set("shikimori_client_id", quote(clientId.trim()))
                            Prefs.set("shikimori_client_secret", quote(clientSecret.trim()))
                            // Проверка зеркал может занять несколько секунд — кнопка блокируется.
                            Players.openUrl(ctx, Api.shikiAuthorizeUrl())
                        } catch (e: CancellationException) { throw e }
                        catch (e: Exception) { toast(ctx, e.message) }
                        finally { busy = false }
                    }
                }
            }
        }
        if (state.authorized) Text("Подключён: ${state.nickname.orEmpty()}", Modifier.padding(horizontal = 16.dp), color = pal.success, fontWeight = FontWeight.SemiBold)
        else {
            OutlinedTextField(
                code, { code = it }, Modifier.fillMaxWidth().padding(16.dp, 0.dp),
                label = { Text("Код или ссылка из адресной строки") }, singleLine = true,
            )
            Note("После подтверждения доступа AniLot откроется сам. Если этого не произошло, скопируйте адрес из адресной строки браузера (или код со страницы) и вставьте сюда.")
            AniButton("Подтвердить код", primary = false, enabled = code.isNotBlank() && !busy, modifier = Modifier.padding(16.dp, 4.dp)) { exchange(code) }
        }

        SectionTitle("Синхронизация")
        SwitchRow("Переносить прогресс просмотра", state.syncProgress) { v ->
            set("sync_progress", "$v"); state = state.copy(syncProgress = v)
        }
        OutlinedTextField(
            nickname, { nickname = it }, Modifier.fillMaxWidth().padding(16.dp, 8.dp),
            label = { Text("Ник на Shikimori (публичный список)") }, singleLine = true,
        )
        Row(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AniButton("Импорт → Anixart", enabled = !status.running && nickname.isNotBlank()) { start { Api.shikiImport(nickname) } }
            AniButton("Экспорт → Shikimori", primary = false, enabled = !status.running && state.authorized) { start { Api.shikiExport() } }
        }
        Note("Импорт публичного списка не требует входа в Shikimori, но нужен вход в Anixart. Экспорт требует авторизации в обоих сервисах.")
        if (status.running || status.report != null) {
            AniCard(Modifier.fillMaxWidth().padding(16.dp)) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (status.running) {
                        Text("${status.step} · ${(status.progress * 100).toInt()}%", fontWeight = FontWeight.SemiBold)
                        LinearProgressIndicator(progress = { status.progress.toFloat() }, modifier = Modifier.fillMaxWidth())
                        TextButton(onClick = { scope.launch { Api.shikiCancel() } }) { Text("Остановить") }
                    } else {
                        Text(status.report.orEmpty(), fontSize = 13.sp, color = if (status.failed) pal.danger else pal.text)
                    }
                }
            }
        }
    }
}
