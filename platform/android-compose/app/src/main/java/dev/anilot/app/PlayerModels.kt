package dev.anilot.app

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.booleanOrNull

/** Снимок состояния плеера (JSON `PlayerSnapshot` из Rust-ядра). Поля — только те, что нужны интерфейсу. */
@Serializable data class PTrack(
    val id: Long = 0, val title: String = "", val lang: String = "", val codec: String = "",
    val selected: Boolean = false, val external: Boolean = false, val height: Long = 0,
)
@Serializable data class PQuality(val label: String = "", val url: String = "")
@Serializable data class PSkip(val kind: String = "", val start: Double = 0.0, val end: Double = 0.0)
@Serializable data class PSkipStatus(val active: PSkip? = null)
@Serializable data class PHw(val requested: String = "", val active: String = "", @SerialName("is_hardware") val isHardware: Boolean = false, @SerialName("fallback_reason") val fallbackReason: String? = null)
@Serializable data class PVideo(val width: Long = 0, val height: Long = 0, val codec: String = "", val fps: Double = 0.0, val vo: String = "", @SerialName("gpu_api") val gpuApi: String = "")
@Serializable data class PPip(val supported: Boolean = false, val active: Boolean = false)

@Serializable data class PSnapshot(
    val state: String = "Idle",
    /** Поколение воспроизведения (`session_id` Rust-ядра): растёт при каждом open / повторе / смене качества. */
    @SerialName("session_id") val sessionId: Long = 0,
    val title: String = "",
    val position: Double = 0.0,
    val duration: Double = 0.0,
    @SerialName("buffering_percent") val bufferingPercent: Double = 0.0,
    @SerialName("buffered_ahead") val bufferedAhead: Double = 0.0,
    val speed: Double = 1.0,
    val volume: Double = 100.0,
    val muted: Boolean = false,
    @SerialName("audio_tracks") val audioTracks: List<PTrack> = emptyList(),
    @SerialName("active_audio") val activeAudio: Long? = null,
    @SerialName("subtitle_tracks") val subtitleTracks: List<PTrack> = emptyList(),
    @SerialName("active_subtitle") val activeSubtitle: Long? = null,
    @SerialName("video_tracks") val videoTracks: List<PTrack> = emptyList(),
    @SerialName("active_video") val activeVideo: Long? = null,
    @SerialName("quality_variants") val qualityVariants: List<PQuality> = emptyList(),
    @SerialName("active_quality") val activeQuality: String = "",
    val video: PVideo = PVideo(),
    val hwdec: PHw = PHw(),
    @SerialName("sub_delay") val subDelay: Double = 0.0,
    val shaders: List<String> = emptyList(),
    @SerialName("shader_profile") val shaderProfile: String? = null,
    @SerialName("shader_errors") val shaderErrors: List<String> = emptyList(),
    val skip: PSkipStatus = PSkipStatus(),
    val pip: PPip = PPip(),
    val error: String? = null,
) {
    val playing get() = state == "Playing"
    val progress get() = if (duration > 0) (position / duration).coerceIn(0.0, 1.0).toFloat() else 0f
}

@Serializable data class PShaderProfile(val id: String = "", val name: String = "", val weight: String = "")

sealed interface PlayerEventUi {
    data class Snapshot(val s: PSnapshot) : PlayerEventUi
    data class Error(val message: String, val willRetry: Boolean, val close: Boolean, val sessionId: Long = 0) : PlayerEventUi
    /**
     * [position] — секунды воспроизведения; [episodePosition] — номер серии, для которой событие возникло (не «текущая на экране»);
     * [sessionId] — поколение воспроизведения (`0` — неизвестно).
     */
    data class Watched(val position: Double, val episodePosition: Long?, val releaseId: Long?, val sourceId: Long?, val sessionId: Long = 0) : PlayerEventUi
    data class Ended(val nextEpisode: Boolean, val episodePosition: Long?, val releaseId: Long? = null, val sourceId: Long? = null, val sessionId: Long = 0) : PlayerEventUi
    data class ShaderError(val message: String) : PlayerEventUi
}

object PlayerJson {
    val json = Json { ignoreUnknownKeys = true; coerceInputValues = true; isLenient = true }

    fun snapshot(text: String): PSnapshot = json.decodeFromString(PSnapshot.serializer(), text)

    fun profiles(text: String): List<PShaderProfile> = json.decodeFromString(kotlinx.serialization.builtins.ListSerializer(PShaderProfile.serializer()), text)

    /** Пакет событий (`PlayerHandle.pollEvents`). */
    fun events(text: String): List<PlayerEventUi> {
        val arr = json.parseToJsonElement(text) as? JsonArray ?: return emptyList()
        return arr.mapNotNull { el ->
            val o = el as? JsonObject ?: return@mapNotNull null
            fun str(k: String) = o[k]?.jsonPrimitive?.contentOrNull ?: ""
            fun flag(k: String) = o[k]?.jsonPrimitive?.booleanOrNull ?: false
            val ep = o["episode"] as? JsonObject
            fun epLong(k: String) = ep?.get(k)?.jsonPrimitive?.contentOrNull?.toLongOrNull()
            fun sid() = o["session_id"]?.jsonPrimitive?.contentOrNull?.toLongOrNull() ?: 0L
            when (str("type")) {
                "snapshot" -> PlayerEventUi.Snapshot(json.decodeFromJsonElement(PSnapshot.serializer(), o["snapshot"]!!))
                "error" -> PlayerEventUi.Error(str("message"), flag("will_retry"), flag("close"), sid())
                "watched" -> PlayerEventUi.Watched(
                    o["position"]?.jsonPrimitive?.contentOrNull?.toDoubleOrNull() ?: 0.0,
                    epLong("position"), epLong("release_id"), epLong("source_id"), sid(),
                )
                "ended" -> PlayerEventUi.Ended(flag("next_episode"), epLong("position"), epLong("release_id"), epLong("source_id"), sid())
                "shader_error" -> PlayerEventUi.ShaderError(str("message"))
                else -> null
            }
        }
    }
}
