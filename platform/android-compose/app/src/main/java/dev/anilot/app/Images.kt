package dev.anilot.app

import android.util.LruCache
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext

/**
 * Пути обложек. Порядок поиска: память → файл на диске → загрузка ядром.
 *
 * Только загрузка из сети стоит в очереди: уже скачанные обложки не ждут медленные и показываются
 * с первого кадра. Одновременные запросы одной картинки объединяет Rust-ядро.
 */
object ImageStore {
    /** Одновременные загрузки для экрана (на desktop — 12, но у телефона меньше ядер и памяти). */
    private const val PARALLEL = 8

    /** Отдельная очередь предзагрузки, чтобы она не занимала места видимых обложек. */
    private const val PREFETCH_PARALLEL = 4

    /** Сколько первых обложек списка скачивать заранее. */
    private const val PREFETCH_PER_LIST = 12

    private val paths = LruCache<String, String>(2000)
    private val gate = Semaphore(PARALLEL)
    private val prefetchGate = Semaphore(PREFETCH_PARALLEL)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private fun key(url: String, thumb: Boolean) = if (thumb) "s|$url" else "o|$url"

    /** Мгновенный ответ из памяти — без потоков и обращения к диску. */
    fun peek(url: String, thumb: Boolean): String? = paths.get(key(url, thumb))

    suspend fun load(url: String, thumb: Boolean): String? {
        if (url.isBlank()) return null
        peek(url, thumb)?.let { return it }
        val path = withContext(Dispatchers.IO) { Api.cachedImagePath(url, thumb) }
            ?: gate.withPermit { withContext(Dispatchers.IO) { Api.downloadImage(url, thumb) } }
        path?.let { paths.put(key(url, thumb), it) }
        return path
    }

    /** Заранее кладёт в кэш миниатюры начала списка, включая ещё не показанные на экране. */
    fun prefetch(urls: List<String>) {
        urls.asSequence()
            .filter { it.isNotBlank() && peek(it, true) == null }
            .take(PREFETCH_PER_LIST)
            .forEach { url ->
                scope.launch {
                    prefetchGate.withPermit {
                        val path = Api.cachedImagePath(url, true) ?: Api.downloadImage(url, true)
                        path?.let { paths.put(key(url, true), it) }
                    }
                }
            }
    }

    /** После очистки кэша на диске пути в памяти больше не действительны. */
    fun clear() = paths.evictAll()
}
