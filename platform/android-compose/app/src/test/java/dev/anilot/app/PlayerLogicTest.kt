package dev.anilot.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * JVM-тесты чистой логики плеера (не требуют устройства). Жизненный цикл Surface/PiP проверяется на устройстве по чек-листу
 * `docs/NATIVE_MOBILE.md`; Rust-часть (attach/detach/close, PiP до создания контроллера) — тестами `platform/ffi`.
 */
class PlayerLogicTest {
    private val list = listOf(1, 2, 3, 4)

    @Test fun stepIsRelativeToTheEpisodeThatIsPlayingNow() {
        // Открыли серию 2, перешли вперёд на 3 и снова вперёд: должна открыться 4, а не опять 3.
        var playing = 2L
        playing = list[stepIndex(list, playing, 1)!!].toLong()
        assertEquals(3L, playing)
        playing = list[stepIndex(list, playing, 1)!!].toLong()
        assertEquals(4L, playing)
        assertNull(stepIndex(list, playing, 1))
        playing = list[stepIndex(list, playing, -1)!!].toLong()
        assertEquals(3L, playing)
    }

    @Test fun unknownCurrentEpisodeDoesNotJump() {
        assertNull(stepIndex(list, 99L, 1))
        assertNull(stepIndex(list, 1L, -1))
        assertEquals(0, stepIndex(list, 2L, -1))
    }

    @Test fun watchedEventCarriesEpisodeNumberNotPlaybackSeconds() {
        val json = """[{"type":"watched","episode":{"release_id":5,"source_id":6,"position":7,"index":6,"count":12},"position":1290.5,"duration":1400.0}]"""
        val e = PlayerJson.events(json).single() as PlayerEventUi.Watched
        assertEquals(7L, e.episodePosition)
        assertEquals(5L, e.releaseId)
        assertEquals(6L, e.sourceId)
        assertEquals(1290.5, e.position, 0.0)
    }

    @Test fun endedEventCarriesEpisodeAndWatchedWithoutEpisodeIsIgnoredByIdentity() {
        val ended = PlayerJson.events("""[{"type":"ended","episode":{"position":3},"next_episode":true}]""").single() as PlayerEventUi.Ended
        assertTrue(ended.nextEpisode)
        assertEquals(3L, ended.episodePosition)
        val w = PlayerJson.events("""[{"type":"watched","episode":null,"position":10.0,"duration":100.0}]""").single() as PlayerEventUi.Watched
        assertNull(w.episodePosition)
    }
}
