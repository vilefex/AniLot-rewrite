package dev.anilot.app

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import kotlinx.serialization.decodeFromString
import uniffi.anilot_ffi.Engine
import java.io.File

/** Единственная точка доступа к Rust-ядру. Все вызовы уходят на Dispatchers.IO. */
object Api {
    private lateinit var engine: Engine
    private val imageGate = Semaphore(4)

    fun init(ctx: Context) {
        if (!::engine.isInitialized) engine = Engine(File(ctx.filesDir, "anilot").absolutePath)
    }

    private suspend inline fun <reified T> get(crossinline f: (Engine) -> String): T =
        withContext(Dispatchers.IO) { AppJson.decodeFromString<T>(f(engine)) }

    private suspend inline fun run(crossinline f: (Engine) -> Unit) = withContext(Dispatchers.IO) { f(engine) }

    // Аккаунт
    suspend fun session(): SessionInfo = get { it.sessionInfo() }
    suspend fun signIn(login: String, password: String): SessionInfo = get { it.signIn(login, password) }
    suspend fun signInSaved(login: String): SessionInfo = get { it.signInSaved(login) }
    suspend fun savedAccounts(): List<String> = get { it.savedAccounts() }
    suspend fun signOut() = run { it.signOut() }

    // Каталог
    suspend fun catalog(kind: String, page: Int = 0): Page<Release> = get { it.catalog(kind, page) }
    suspend fun recommendations(page: Int = 0): Page<Release> = get { it.recommendations(page, 0) }
    suspend fun schedule(): List<ScheduleDay> = get { it.schedule() }
    suspend fun search(query: String, page: Int): Page<Release> = get { it.search(query, page) }
    suspend fun searchHistory(): List<String> = get { it.searchHistory() }
    suspend fun clearSearchHistory() = run { it.clearSearchHistory() }

    // Релиз
    suspend fun release(id: Long): Release = get { it.release(id) }
    suspend fun randomRelease(): Release = get { it.randomRelease() }
    suspend fun comments(id: Long, page: Int): Page<Comment> = get { it.releaseComments(id, page) }
    suspend fun addComment(id: Long, message: String, spoiler: Boolean) = run { it.addComment(id, message, spoiler) }
    suspend fun vote(id: Long, stars: Int) = run { it.vote(id, stars) }
    suspend fun setListStatus(id: Long, old: Int, status: Int) = run { it.setListStatus(id, old, status) }
    suspend fun setFavorite(id: Long, on: Boolean) = run { it.setFavorite(id, on) }

    // Серии
    suspend fun dubbers(releaseId: Long): List<Dubber> = get { it.episodeTypes(releaseId) }
    suspend fun sources(releaseId: Long, typeId: Long): List<Source> = get { it.episodeSources(releaseId, typeId) }
    suspend fun episodes(releaseId: Long, typeId: Long, sourceId: Long): List<Episode> =
        get { it.episodes(releaseId, typeId, sourceId) }
    suspend fun episodeTarget(releaseId: Long, sourceId: Long, position: Int): Episode =
        get { it.episodeTarget(releaseId, sourceId, position) }
    suspend fun resolve(url: String): ResolvedMedia = get { it.resolve(url) }
    suspend fun markWatched(releaseId: Long, sourceId: Long, position: Int) = run { it.markWatched(releaseId, sourceId, position) }
    suspend fun rememberedSource(releaseId: Long): RememberedSource? = get { it.rememberedSource(releaseId) }
    suspend fun rememberSource(releaseId: Long, d: Dubber, s: Source) =
        run { it.rememberSource(releaseId, d.id, d.name, s.id, s.name) }

    // Списки и профиль
    suspend fun myList(status: Int, page: Int): Page<Release> = get { it.myList(status, page) }
    suspend fun favorites(page: Int): Page<Release> = get { it.favorites(page) }
    suspend fun history(page: Int): Page<Release> = get { it.history(page) }
    suspend fun profile(id: Long): Profile = get { it.profile(id) }

    // Лента
    suspend fun feed(page: Int, latest: Boolean): Page<Article> = get { it.feed(page, latest) }
    suspend fun article(id: Long): Article = get { it.article(id) }

    // Настройки и кэш
    suspend fun settings(): AppSettings = get { it.settings() }
    suspend fun setSetting(key: String, valueJson: String): AppSettings = get { it.setSetting(key, valueJson) }
    suspend fun clearImageCache(): Long = withContext(Dispatchers.IO) { engine.clearImageCache().toLong() }
    suspend fun version(): String = withContext(Dispatchers.IO) { engine.version() }

    /** Путь к файлу обложки в кэше ядра (HTTPS-апгрейд → альтернативное подключение → прокси). */
    suspend fun imagePath(url: String, thumb: Boolean): String? = imageGate.withPermit {
        withContext(Dispatchers.IO) { runCatching { engine.imagePath(url, thumb) }.getOrNull() }
    }
}

object Auth {
    var info by mutableStateOf(SessionInfo())
    val authorized: Boolean get() = info.authorized
    suspend fun refresh() { info = Api.session() }
}

object Prefs {
    var settings by mutableStateOf(AppSettings())
    suspend fun reload() { settings = Api.settings() }
    suspend fun set(key: String, jsonValue: String) { settings = Api.setSetting(key, jsonValue) }
}
