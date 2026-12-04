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

    @Test fun sessionIdIsParsedFromEventsAndSnapshots() {
        val e = PlayerJson.events("""[{"type":"ended","session_id":7,"episode":{"release_id":5,"source_id":6,"position":3},"next_episode":true}]""").single() as PlayerEventUi.Ended
        assertEquals(7L, e.sessionId)
        assertEquals(5L, e.releaseId)
        val w = PlayerJson.events("""[{"type":"watched","session_id":9,"episode":{"release_id":5,"source_id":6,"position":3},"position":1.0,"duration":2.0}]""").single() as PlayerEventUi.Watched
        assertEquals(9L, w.sessionId)
        assertEquals(12L, PlayerJson.snapshot("""{"state":"Playing","session_id":12}""").sessionId)
        assertEquals(0L, PlayerJson.snapshot("""{"state":"Idle"}""").sessionId)
    }

    @Test fun watchedIsSentOncePerEpisodeAndToTheHandlerOfItsOwnRelease() {
        val a = mutableListOf<Long>()
        val b = mutableListOf<Long>()
        val t = WatchedTracker()
        t.register(1L, 10L) { a += it }
        assertTrue(t.dispatch(1L, 10L, 3L))
        assertTrue(!t.dispatch(1L, 10L, 3L)) // повтор
        // onNewIntent: открыт другой релиз, затем приходит запоздавшее событие старого — оно уходит в обработчик СТАРОГО релиза.
        t.register(2L, 20L) { b += it }
        assertTrue(t.dispatch(1L, 10L, 4L))
        assertTrue(t.dispatch(2L, 20L, 4L))
        assertEquals(listOf(3L, 4L), a)
        assertEquals(listOf(4L), b)
        // Тот же эпизод, открытый повторно (новая сессия), второй раз не отмечается.
        t.register(1L, 10L) { a += it }
        assertTrue(!t.dispatch(1L, 10L, 3L))
        // Нет обработчика — отметка не теряется и не считается отправленной.
        assertTrue(!t.dispatch(99L, 1L, 1L))
    }

    @Test fun autoNextHappensOncePerPlaybackSession() {
        val g = AutoNextGuard()
        assertTrue(!g.accept(0L, 0L))
        assertTrue(!g.accept(5L, 0L))
        assertTrue(!g.accept(4L, 5L)) // событие предыдущего поколения
        assertTrue(g.accept(5L, 5L))
        assertTrue(!g.accept(5L, 5L))
        assertTrue(g.accept(6L, 6L))
        assertTrue(!g.accept(0L, 6L))
    }
}
