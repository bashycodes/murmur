package dev.murmur.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What a model's button says and brings, and the words of its download. */
class ServerModelPagesTest {
    private val dirs = tempDirs().second

    @Test fun theButtonAndTheSizeFollowWhatIsHere() {
        val w = model("w", ModelKind.STT, "whisper", listOf(f("a.bin", 4_000_000)))
        val p = ServerSlots.plan(w, dirs).getOrThrow()
        fun said() = Triple(ServerModelPages.action(p), ServerModelPages.size(p), ServerModelPages.ownAction(p, false))
        assertEquals(Triple("Get", "4 MB", "Get 4 MB"), said())
        val file = p.fetches.single()
        file.part.apply { parentFile!!.mkdirs(); writeBytes(ByteArray(1_000_000)) }
        assertEquals(Triple("Resume", "3 MB left of 4 MB", "Resume 3 MB"), said())
        file.dest.writeBytes(ByteArray(4_000_000))
        assertEquals(Triple("Use", "4 MB", "Use"), said())
        assertNull(ServerModelPages.ownAction(p, true))
    }

    @Test fun downloadWords() {
        assertEquals("Downloading x… 1 / 4 MB (25 %)", ServerModelPages.progress("x", 1_000_000, 4_000_000))
        assertEquals("1 / 4 MB (25 %)", ServerModelPages.progress(1_000_000, 4_000_000))
        assertTrue(ServerModelPages.failed(LibraryFailure("network", "gone"), resumable = true).contains("tap Resume"))
        assertTrue(ServerModelPages.failed(LibraryFailure("mismatch", "differs"), resumable = false).startsWith("Download failed"))
    }
}
