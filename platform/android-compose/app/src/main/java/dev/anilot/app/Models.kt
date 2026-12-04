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

@Serializable data class Dubber(val id: Long = 0, val name: String = "", val isSub: Boolean = false, val episodesCount: Int = 0)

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
)

@Serializable
data class Comment(
    val id: Long = 0,
    val message: String = "",
    val timestamp: Long = 0,
    val vote: Long = 0,
    val replyCount: Int = 0,
    val isSpoiler: Boolean = false,
    val isDeleted: Boolean = false,
    val profile: Profile? = null,
)

@Serializable data class Channel(val id: Long = 0, val title: String = "", val avatar: String = "")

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
    val markWatched: Boolean = true,
    val rememberSource: Boolean = true,
    val rememberPassword: Boolean = true,
    val alternativeConnection: Boolean = false,
    val imageProxyEnabled: Boolean = true,
)
