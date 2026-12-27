package dev.anilot.app

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.decodeFromString
import uniffi.anilot_ffi.Engine
import java.io.File

/** Единственная точка доступа к Rust-ядру. Все вызовы уходят на Dispatchers.IO. */
object Api {
    private lateinit var engine: Engine

    // ── Встроенный плеер (libmpv). Один PlayerHandle — один экземпляр mpv. ──
    fun newPlayer(shaderDir: String): uniffi.anilot_ffi.PlayerHandle = engine.playerCreate(shaderDir)
    fun playerSettingsJson(): String = engine.playerSettings()
    fun savePlayerSettingsJson(json: String) = engine.playerSaveSettings(json)

    fun init(ctx: Context) {
        if (!::engine.isInitialized) engine = Engine(File(ctx.filesDir, "anilot").absolutePath)
    }

    /**
     * Любой запрос: если сервер ответил «Сессия истекла (код 401)», ядро тихо входит заново по
     * сохранённому паролю и запрос повторяется один раз. Раньше этот код просто показывался на каждом экране.
     */
    private suspend inline fun <reified T> get(crossinline f: (Engine) -> String): T =
        try {
            withContext(Dispatchers.IO) { AppJson.decodeFromString<T>(f(engine)) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (!isSessionExpired(e) || !recover()) throw e
            withContext(Dispatchers.IO) { AppJson.decodeFromString<T>(f(engine)) }
        }

    private suspend inline fun run(crossinline f: (Engine) -> Unit) =
        try {
            withContext(Dispatchers.IO) { f(engine) }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (!isSessionExpired(e) || !recover()) throw e
            withContext(Dispatchers.IO) { f(engine) }
        }

    private fun isSessionExpired(e: Exception): Boolean = e.message?.contains("(код 401)") == true

    /** `true` — сессия жива (токен обновлён); `false` — войти заново нечем, будет показана форма входа. */
    private suspend fun recover(): Boolean {
        val info = try { recoverSession() } catch (e: CancellationException) { throw e } catch (e: Exception) { null }
        Auth.info = info ?: Auth.info.copy(authorized = false)
        return info?.authorized == true
    }

    /** Проверка сохранённой сессии при запуске (с тихим повторным входом при необходимости). */
    suspend fun recoverSession(): SessionInfo =
        withContext(Dispatchers.IO) { AppJson.decodeFromString<SessionInfo>(engine.recoverSession()) }

    // Аккаунт
    suspend fun session(): SessionInfo = get { it.sessionInfo() }
    suspend fun signIn(login: String, password: String): SessionInfo = get { it.signIn(login, password) }
    suspend fun signInSaved(login: String): SessionInfo = get { it.signInSaved(login) }
    suspend fun savedAccounts(): List<String> = get { it.savedAccounts() }
    suspend fun signOut() = run { it.signOut() }
    suspend fun forgetAccount(login: String) = run { it.forgetAccount(login) }

    // Каталог
    suspend fun catalog(kind: String, page: Int = 0): Page<Release> = get<Page<Release>> { it.catalog(kind, page) }.prefetched()
    suspend fun recommendations(page: Int = 0): Page<Release> = get<Page<Release>> { it.recommendations(page, 0) }.prefetched()
    suspend fun schedule(): List<ScheduleDay> = get { it.schedule() }
    suspend fun search(query: String, page: Int): Page<Release> = get<Page<Release>> { it.search(query, page) }.prefetched()
    suspend fun searchHistory(): List<String> = get { it.searchHistory() }
    suspend fun clearSearchHistory() = run { it.clearSearchHistory() }

    // Релиз
    suspend fun release(id: Long): Release = get { it.release(id) }
    suspend fun randomRelease(): Release = get { it.randomRelease() }
    suspend fun comments(id: Long, page: Int): Page<Comment> = get { it.releaseComments(id, page) }
    suspend fun replyComment(id: Long, message: String, spoiler: Boolean, parentId: Long, replyTo: Long) =
        run { it.replyComment(id, message, spoiler, parentId, replyTo) }
    suspend fun commentReplies(id: Long): List<Comment> = get { it.commentReplies(id) }
    suspend fun commentVote(id: Long, vote: Int) = run { it.commentVote(id, vote) }
    suspend fun profileComments(profileId: Long, kind: String, page: Int): Page<Comment> = get { it.profileComments(profileId, kind, page) }
    suspend fun profileCollections(profileId: Long, page: Int): Page<UserCollection> = get { it.profileCollections(profileId, page) }
    suspend fun collectionReleases(id: Long, page: Int): Page<Release> = get<Page<Release>> { it.collectionReleases(id, page) }.prefetched()
    // Вкладка «Коллекции»
    suspend fun collections(sort: Int, page: Int): Page<UserCollection> = get { it.collections(sort, page) }
    suspend fun searchCollections(query: String, page: Int): Page<UserCollection> = get { it.searchCollections(query, page) }
    suspend fun myCollections(page: Int): Page<UserCollection> = get { it.myCollections(page) }
    suspend fun favoriteCollections(page: Int): Page<UserCollection> = get { it.favoriteCollections(page) }
    suspend fun collection(id: Long): UserCollection = get { it.collection(id) }
    suspend fun setCollectionFavorite(id: Long, on: Boolean) = run { it.setCollectionFavorite(id, on) }
    suspend fun deleteCollection(id: Long) = run { it.deleteCollection(id) }
    suspend fun myCollectionReleases(id: Long): List<Release> = get { it.myCollectionReleases(id) }
    suspend fun searchCollectionReleases(query: String): Page<Release> = get<Page<Release>> { it.searchCollectionReleases(query) }.prefetched()
    suspend fun saveCollection(id: Long, title: String, description: String, isPrivate: Boolean, releaseIds: List<Long>): Long {
        var saved = 0L
        run { saved = it.saveCollection(id, title, description, isPrivate, releaseIds) }
        return saved
    }
    suspend fun collectionComments(id: Long, page: Int): Page<Comment> = get { it.collectionComments(id, page) }
    suspend fun replyCollectionComment(id: Long, message: String, spoiler: Boolean, parentId: Long, replyTo: Long) =
        run { it.replyCollectionComment(id, message, spoiler, parentId, replyTo) }
    suspend fun collectionCommentReplies(id: Long): List<Comment> = get { it.collectionCommentReplies(id) }
    suspend fun collectionCommentVote(id: Long, vote: Int) = run { it.collectionCommentVote(id, vote) }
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
    suspend fun markAllWatched(releaseId: Long, sourceId: Long) = run { it.markAllWatched(releaseId, sourceId) }
    suspend fun unmarkWatched(releaseId: Long, sourceId: Long, position: Int) = run { it.unmarkWatched(releaseId, sourceId, position) }
    suspend fun markWatched(releaseId: Long, sourceId: Long, position: Int) = run { it.markWatched(releaseId, sourceId, position) }
    suspend fun rememberedSource(releaseId: Long): RememberedSource? = get { it.rememberedSource(releaseId) }
    suspend fun rememberSource(releaseId: Long, d: Dubber, s: Source) =
        run { it.rememberSource(releaseId, d.id, d.name, s.id, s.name) }

    // Списки и профиль
    suspend fun myList(status: Int, page: Int): Page<Release> = get<Page<Release>> { it.myList(status, page) }.prefetched()
    suspend fun favorites(page: Int): Page<Release> = get<Page<Release>> { it.favorites(page) }.prefetched()
    suspend fun history(page: Int): Page<Release> = get<Page<Release>> { it.history(page) }.prefetched()
    suspend fun profile(id: Long): Profile = get { it.profile(id) }

    // Лента
    suspend fun feed(page: Int, latest: Boolean): Page<Article> = get { it.feed(page, latest) }
    suspend fun article(id: Long): Article = get { it.article(id) }

    suspend fun articleVote(id: Long, vote: Int) = run { it.articleVote(id, vote) }
    suspend fun articleComments(id: Long, page: Int): Page<Comment> = get { it.articleComments(id, page) }
    suspend fun addArticleComment(id: Long, message: String) = run { it.addArticleComment(id, message) }
    suspend fun channel(id: Long): Channel = get { it.channel(id) }
    suspend fun channelArticles(id: Long, page: Int): Page<Article> = get { it.channelArticles(id, page) }
    suspend fun channelSubscribe(id: Long, on: Boolean) = run { it.channelSubscribe(id, on) }
    suspend fun channelsSubscribed(page: Int): Page<Channel> = get { it.channelsSubscribed(page) }
    suspend fun channelsRecommended(page: Int): Page<Channel> = get { it.channelsRecommended(page) }

    // Главная
    suspend fun interesting(): List<Interesting> = get { it.interesting() }
    suspend fun watching(page: Int = 0): Page<Release> = get<Page<Release>> { it.discoverWatching(page) }.prefetched()
    suspend fun discussing(): Page<Release> = get<Page<Release>> { it.discoverDiscussing() }.prefetched()
    suspend fun releaseVideos(id: Long): List<VideoBlock> = get { it.releaseVideos(id) }

    // Профили и друзья
    suspend fun profileList(profileId: Long, status: Int, page: Int): Page<Release> = get<Page<Release>> { it.profileList(profileId, status, page) }.prefetched()
    suspend fun profileVotes(profileId: Long, page: Int): Page<Release> = get<Page<Release>> { it.profileVotes(profileId, page) }.prefetched()
    suspend fun friends(profileId: Long, page: Int): Page<Profile> = get { it.friends(profileId, page) }
    suspend fun searchProfiles(query: String, page: Int): Page<Profile> = get { it.searchProfiles(query, page) }
    /** Новый статус дружбы (null — никаких отношений). */
    suspend fun friendRequest(profileId: Long, send: Boolean): Int? =
        withContext(Dispatchers.IO) { engine.friendRequest(profileId, send).takeIf { it >= 0 } }

    // Загрузки
    suspend fun downloadEnqueue(r: Release, source: Source, ep: Episode, quality: String = ""): Boolean = withContext(Dispatchers.IO) {
        engine.downloadEnqueue(r.id, r.title, r.image, source.id, ep.position, ep.displayName, ep.url, quality) != 0UL
    }
    suspend fun downloadJobs(): List<DownloadJob> = get { it.downloadJobs() }
    suspend fun downloadCancel(id: Long) = run { it.downloadCancel(id.toULong()) }
    suspend fun downloadRetry(id: Long) = run { it.downloadRetry(id.toULong()) }
    suspend fun downloadClearFinished() = run { it.downloadClearFinished() }
    suspend fun downloads(): List<DownloadGroup> = get { it.downloads() }
    suspend fun downloadedPath(releaseId: Long, sourceId: Long, position: Int): String? =
        withContext(Dispatchers.IO) { engine.downloadedPath(releaseId, sourceId, position) }
    suspend fun downloadRemove(path: String) = run { it.downloadRemove(path) }
    suspend fun downloadsSize(): Long = withContext(Dispatchers.IO) { engine.downloadsSize().toLong() }
    suspend fun imageCacheSize(): Long = withContext(Dispatchers.IO) { engine.imageCacheSize().toLong() }

    // AniSkip (null — выключен, MAL ID не найден или меток нет)
    suspend fun aniskip(releaseId: Long, episode: Int): SkipMarkers? =
        withContext(Dispatchers.IO) { AppJson.decodeFromString<SkipMarkers?>(engine.aniskip(releaseId, episode)) }

    // Shikimori
    suspend fun shikiState(): ShikiState = get { it.shikiState() }
    suspend fun shikiAuthorizeUrl(): String = withContext(Dispatchers.IO) { engine.shikiAuthorizeUrl() }
    suspend fun shikiExchangeCode(input: String): String = withContext(Dispatchers.IO) { engine.shikiExchangeCode(input) }
    suspend fun shikiSignOut() = run { it.shikiSignOut() }
    suspend fun shikiImport(nickname: String) = run { it.shikiImport(nickname) }
    suspend fun shikiExport() = run { it.shikiExport() }
    suspend fun shikiStatus(): SyncStatus = get { it.shikiStatus() }
    suspend fun shikiCancel() = run { it.shikiCancel() }

    // Обновления
    suspend fun checkUpdate(): UpdateInfo = get { it.checkUpdate() }

    // Настройки и кэш
    suspend fun settings(): AppSettings = get { it.settings() }
    suspend fun setSetting(key: String, valueJson: String): AppSettings = get { it.setSetting(key, valueJson) }
    suspend fun clearImageCache(): Long = withContext(Dispatchers.IO) { engine.clearImageCache().toLong() }.also { ImageStore.clear() }
    suspend fun version(): String = withContext(Dispatchers.IO) { engine.version() }

    // Обложки: вызовы блокирующие, очередями и кэшем путей управляет [ImageStore].
    fun cachedImagePath(url: String, thumb: Boolean): String? = runCatching { engine.cachedImagePath(url, thumb) }.getOrNull()

    /** Скачивает в кэш ядра (HTTPS-апгрейд → альтернативное подключение → прокси). */
    fun downloadImage(url: String, thumb: Boolean): String? = runCatching { engine.imagePath(url, thumb) }.getOrNull()

    private fun Page<Release>.prefetched() = also { page -> ImageStore.prefetch(page.items.map { it.image }) }
}

object Auth {
    var info by mutableStateOf(SessionInfo())
    val authorized: Boolean get() = info.authorized
    suspend fun refresh() {
        info = Api.session()
        // Токен мог истечь, пока приложение было закрыто: проверяем и при необходимости входим заново.
        if (info.authorized) info = try { Api.recoverSession() } catch (e: CancellationException) { throw e } catch (e: Exception) { info }
    }
}

object Prefs {
    var settings by mutableStateOf(AppSettings())
    suspend fun reload() { settings = Api.settings() }
    suspend fun set(key: String, jsonValue: String) { settings = Api.setSetting(key, jsonValue) }
}
