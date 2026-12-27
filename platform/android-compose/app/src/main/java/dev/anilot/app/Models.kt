package dev.anilot.app

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNamingStrategy

/** Модели `anilot-core` приходят из Rust в snake_case; поля с значениями по умолчанию — «мягкий» разбор. */
@OptIn(ExperimentalSerializationApi::class)
val AppJson = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
    isLenient = true
    namingStrategy = JsonNamingStrategy.SnakeCase
}

@Serializable data class Named(val id: Long = 0, val name: String = "")

@Serializable
data class Release(
    val id: Long = 0,
    val titleRu: String = "",
    val titleOriginal: String = "",
    val titleAlt: String = "",
    val image: String = "",
    val description: String = "",
    val year: String = "",
    val episodesTotal: Int = 0,
    val episodesReleased: Int = 0,
    val genres: String = "",
    val country: String = "",
    val studio: String = "",
    val director: String = "",
    val duration: Int = 0,
    val ageRating: Int = 0,
    val grade: Double = 0.0,
    val voteCount: Int = 0,
    val myVote: Int = 0,
    val commentCount: Int = 0,
    val favoriteCount: Int = 0,
    val profileListStatus: Int = 0,
    val isFavorite: Boolean = false,
    val status: Named? = null,
    val category: Named? = null,
    val screenshotImages: List<String> = emptyList(),
    val relatedReleases: List<Release> = emptyList(),
    val recommendedReleases: List<Release> = emptyList(),
    val source: String = "",
    val isPlayDisabled: Boolean = false,
    val watchingCount: Int = 0,
    val planCount: Int = 0,
    val completedCount: Int = 0,
    val holdOnCount: Int = 0,
    val droppedCount: Int = 0,
    @SerialName("vote_1_count") val vote1Count: Int = 0,
    @SerialName("vote_2_count") val vote2Count: Int = 0,
    @SerialName("vote_3_count") val vote3Count: Int = 0,
    @SerialName("vote_4_count") val vote4Count: Int = 0,
    @SerialName("vote_5_count") val vote5Count: Int = 0,
) {
    val title: String get() = titleRu.ifBlank { titleOriginal }.ifBlank { titleAlt }
    val episodesText: String
        get() = when {
            episodesTotal > 0 && episodesReleased > 0 -> "$episodesReleased / $episodesTotal эп."
            episodesTotal > 0 -> "$episodesTotal эп."
            episodesReleased > 0 -> "$episodesReleased эп."
            else -> ""
        }
}

@Serializable
data class Page<T>(
    val items: List<T> = emptyList(),
    val page: Int = 0,
    val totalPages: Int = 0,
    val totalCount: Long = 0,
    val hasNext: Boolean = false,
)

@Serializable data class ScheduleDay(val label: String = "", val items: List<Release> = emptyList())

@Serializable
data class Dubber(
    val id: Long = 0,
    val name: String = "",
    /** URL логотипа озвучки/студии (как в Anixart). */
    val icon: String = "",
    val isSub: Boolean = false,
    val episodesCount: Int = 0,
    /** Сколько раз смотрели с этой озвучкой. */
    val viewCount: Int = 0,
)

@Serializable data class Source(val id: Long = 0, val name: String = "", val episodesCount: Int = 0)

@Serializable
data class Episode(
    val id: Long = 0,
    val position: Int = 0,
    val name: String = "",
    val url: String = "",
    val isFiller: Boolean = false,
    val isWatched: Boolean = false,
) {
    val displayName: String get() = name.ifBlank { "$position серия" }
}

@Serializable
data class Profile(
    val id: Long = 0,
    val login: String = "",
    val avatar: String = "",
    val status: String = "",
    val watchingCount: Int = 0,
    val planCount: Int = 0,
    val completedCount: Int = 0,
    val holdOnCount: Int = 0,
    val droppedCount: Int = 0,
    val friendCount: Int = 0,
    val commentCount: Int = 0,
    val watchedEpisodeCount: Int = 0,
    val watchedTime: Long = 0,
    val isMe: Boolean = false,
    val isOnline: Boolean = false,
    val registerDate: Long = 0,
    val lastActivityTime: Long = 0,
    val collectionCount: Int = 0,
    val favoriteCount: Int = 0,
    /** null — никаких отношений, 0 — заявку отправил я, 1 — прислал этот человек, 2 — друзья. */
    val friendStatus: Int? = null,
    val vkPage: String = "",
    val tgPage: String = "",
    val instPage: String = "",
    val ttPage: String = "",
    val discordPage: String = "",
    val isBlocked: Boolean = false,
    val isMeBlocked: Boolean = false,
    val isBanned: Boolean = false,
    val history: List<Release> = emptyList(),
    val friendsPreview: List<Profile> = emptyList(),
) {
    val socials: List<Pair<String, String>>
        get() = listOf("VK" to vkPage, "Telegram" to tgPage, "Instagram" to instPage, "TikTok" to ttPage, "Discord" to discordPage)
            .filter { it.second.isNotBlank() }
}

@Serializable
data class Comment(
    val id: Long = 0,
    val message: String = "",
    val timestamp: Long = 0,
    /** Мой голос: 0, 1 (лайк) или 2 (дизлайк). */
    val vote: Int = 0,
    val replyCount: Int = 0,
    val isSpoiler: Boolean = false,
    val isDeleted: Boolean = false,
    val profile: Profile? = null,
    val isEdited: Boolean = false,
    val voteCount: Long = 0,
    val release: CommentTarget? = null,
    val collection: CommentTarget? = null,
    val article: CommentTarget? = null,
)

@Serializable data class CommentTarget(val id: Long = 0, val titleRu: String = "", val title: String = "")

@Serializable
data class UserCollection(
    val id: Long = 0,
    val title: String = "",
    val description: String = "",
    val image: String = "",
    val releaseCount: Int = 0,
    val favoritesCount: Int = 0,
    val commentCount: Int = 0,
    val isPrivate: Boolean = false,
    val creator: Profile? = null,
    val creationDate: Long = 0,
    val lastUpdateDate: Long = 0,
    val isFavorite: Boolean = false,
    /** Своя картинка или постер первого релиза (считает ядро). */
    val cover: String = "",
    val isMine: Boolean = false,
)

@Serializable
data class Channel(
    val id: Long = 0,
    val title: String = "",
    val description: String = "",
    val avatar: String = "",
    val cover: String = "",
    val subscriberCount: Int = 0,
    val articleCount: Int = 0,
    val blogProfileId: Long = 0,
    val isSubscribed: Boolean = false,
    val isVerified: Boolean = false,
    val isBlog: Boolean = false,
)

@Serializable
data class Block(
    val type: String = "",
    val text: String = "",
    val caption: String = "",
    val level: Int = 2,
    val ordered: Boolean = false,
    val items: List<String> = emptyList(),
    val urls: List<String> = emptyList(),
    val url: String = "",
    val title: String = "",
)

@Serializable
data class Article(
    val id: Long = 0,
    val author: Profile? = null,
    val channel: Channel? = null,
    val commentCount: Int = 0,
    val creationDate: Long = 0,
    val voteCount: Int = 0,
    /** Мой голос: 1 — «за», 2 — «против», 0 — нет. */
    val vote: Int = 0,
    val preview: String = "",
    val firstImage: String? = null,
    val blocks: List<Block> = emptyList(),
)

@Serializable data class StreamVariant(val label: String = "", val url: String = "")
@Serializable data class HeaderPair(val name: String = "", val value: String = "")
@Serializable data class SubTrack(val label: String = "", val url: String = "")

@Serializable
data class ResolvedMedia(
    val provider: String = "",
    val variants: List<StreamVariant> = emptyList(),
    val headers: List<HeaderPair> = emptyList(),
    val subtitles: List<SubTrack> = emptyList(),
    val picked: String? = null,
)

@Serializable data class RememberedSource(val typeId: Long = 0, val sourceId: Long = 0)

@Serializable data class SessionInfo(val authorized: Boolean = false, val profileId: Long = 0, val login: String = "")

@Serializable
data class AppSettings(
    val theme: String = "Dark",
    val accent: Long = 0xFF8A1F,
    val player: String = "Mpv",
    val preferredQuality: String = "1080",
    /** `ask` — спрашивать при каждой загрузке, иначе `auto` или число (`2160`, `1080`…). */
    val downloadQuality: String = "ask",
    /** Открывать скачанные серии плеером, выбранным в системе по умолчанию. */
    val openDownloadsInSystemPlayer: Boolean = true,
    val playbackSpeed: Double = 1.0,
    val autoNext: Boolean = true,
    val rememberSource: Boolean = true,
    val aniskip: Boolean = true,
    val autoSkip: Boolean = true,
    val savePosition: Boolean = true,
    val markWatched: Boolean = true,
    val syncProgress: Boolean = true,
    val rememberPassword: Boolean = true,
    val maxCacheBytes: Long = 512L * 1024 * 1024,
    val alternativeConnection: Boolean = false,
    val imageProxyEnabled: Boolean = true,
    val imageProxy: String = "",
    val lastImportNickname: String = "",
    val lastUpdateCheck: Double = 0.0,
)

@Serializable
data class Interesting(
    val id: Long = 0,
    @SerialName("type") val kind: Int = 0,
    val title: String = "",
    val description: String = "",
    val image: String = "",
    val action: String = "",
)

@Serializable
data class Video(
    val id: Long = 0,
    val title: String = "",
    val image: String = "",
    val url: String = "",
    val playerUrl: String = "",
    val category: Named? = null,
    val hosting: Named? = null,
)

@Serializable data class VideoBlock(val category: Named? = null, val videos: List<Video> = emptyList())

// ───── Загрузки ─────

@Serializable
data class DownloadJob(
    val id: Long = 0,
    val releaseId: Long = 0,
    val releaseTitle: String = "",
    val image: String = "",
    val sourceId: Long = 0,
    val position: Int = 0,
    val episodeName: String = "",
    /** queued / preparing / downloading / done / failed / cancelled */
    val phase: String = "queued",
    val progress: Double = 0.0,
    val error: String = "",
) {
    val active: Boolean get() = phase == "queued" || phase == "preparing" || phase == "downloading"
    val phaseText: String
        get() = when (phase) {
            "queued" -> "В очереди"
            "preparing" -> "Подготовка…"
            "downloading" -> "Загрузка ${(progress * 100).toInt()}%"
            "done" -> "Готово"
            "cancelled" -> "Отменено"
            else -> "Ошибка: $error"
        }
}

@Serializable
data class DownloadedEpisode(
    val releaseId: Long = 0,
    val releaseTitle: String = "",
    val image: String = "",
    val sourceId: Long = 0,
    val position: Int = 0,
    val episodeName: String = "",
    val path: String = "",
    val size: Long = 0,
    val savedAt: Double = 0.0,
    val malId: Long? = null,
)

@Serializable data class DownloadGroup(val title: String = "", val items: List<DownloadedEpisode> = emptyList())

// ───── AniSkip, Shikimori, обновления ─────

@Serializable
data class SkipMarkers(
    val malId: Long = 0,
    val opening: List<Double>? = null,
    val ending: List<Double>? = null,
    val recap: List<Double>? = null,
) {
    val isEmpty: Boolean get() = opening == null && ending == null && recap == null

    /** Если [pos] внутри интервала — секунда, куда нужно перейти (как `SkipMarkers::skip_target` в ядре). */
    fun skipTarget(pos: Double): Double? {
        for (span in listOf(recap, opening, ending)) {
            if (span != null && span.size == 2 && pos >= span[0] - 0.25 && pos < span[1] - 0.5) return span[1]
        }
        return null
    }

    fun describe(): String = listOfNotNull(
        recap?.let { "рекап ${clock(it[0])}–${clock(it[1])}" },
        opening?.let { "опенинг ${clock(it[0])}–${clock(it[1])}" },
        ending?.let { "эндинг ${clock(it[0])}–${clock(it[1])}" },
    ).joinToString(" · ")
}

fun clock(sec: Double): String {
    val t = sec.toInt().coerceAtLeast(0)
    return "%d:%02d".format(t / 60, t % 60)
}

@Serializable
data class ShikiState(
    val authorized: Boolean = false,
    val nickname: String? = null,
    val clientId: String = "",
    val clientSecret: String = "",
    val redirectUri: String = "",
    /** Оба Redirect URI (ПК и телефон), которые нужно вписать в приложение Shikimori. */
    val redirectUris: List<String> = emptyList(),
    /** Те же адреса одним текстом — по одному на строку (для буфера обмена). */
    val redirectBlock: String = "",
    val lastImportNickname: String = "",
    val syncProgress: Boolean = true,
)

@Serializable
data class SyncStatus(
    val running: Boolean = false,
    val kind: String = "",
    val step: String = "",
    val progress: Double = 0.0,
    val report: String? = null,
    val failed: Boolean = false,
)

@Serializable
data class UpdateInfo(
    val configured: Boolean = false,
    val current: String = "",
    val isNewer: Boolean = false,
    val tag: String = "",
    val name: String = "",
    val notes: String = "",
    val pageUrl: String = "",
    val assetUrl: String? = null,
    val assetName: String? = null,
)

// ───── Качество ─────

/** Качества для настроек, от лучшего к худшему; «auto» — лучшее из доступных. */
val QUALITIES = listOf("2160", "1440", "1080", "720", "480", "360", "auto")

fun qualityLabel(q: String): String = when (val n = q.trim().trimEnd('p')) {
    "auto", "" -> "Авто"
    "ask" -> "Спрашивать"
    "2160" -> "2160p (4K)"
    "1440" -> "1440p (2K)"
    else -> "${n}p"
}

/** Качества, которые реально есть у серии, для окна выбора качества загрузки. */
fun downloadQualityOptions(media: ResolvedMedia): List<String> =
    media.variants.map { it.label }.filter { it != "auto" && it != "file" }.distinct()
        .sortedByDescending { it.trimEnd('p').toIntOrNull() ?: 0 } + "auto"
