package dev.murmur.calls

import dev.murmur.core.MeetingSegment
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File
import java.nio.ByteBuffer
import java.nio.file.Files

/** D197: a transcript into a Samsung call recording and back out. Made-up bytes and text; no real recording. */
class SamsungSendTest {
    private val root: File = Files.createTempDirectory("samsung").toFile()
    private val calls = File(root, "Call").apply { mkdirs() }
    private val dir = File(root, "app")
    private val file = File(calls, "Call sample_one.m4a")
    private val hidden = File(file.path + SamsungSend.HIDDEN)
    private val said = listOf(
        MeetingSegment(1_000, 4_000, " blue folder  please "), MeetingSegment(5_000, 6_000, "", error = "engine failed"),
        MeetingSegment(6_000, 7_000, "  "), MeetingSegment(8_000, 9_000, "תיק כחול"),
    )
    private val words = listOf(
        TimedWord("blue", 1_000, 1_000), TimedWord("folder", 2_000, 1_000), TimedWord("please", 3_000, 1_000),
        TimedWord("תיק", 8_000, 500), TimedWord("כחול", 8_500, 500),
    )

    @After fun cleanup() { root.deleteRecursively() }

    // ---- a synthetic m4a ----

    private fun box(type: String, vararg parts: ByteArray): ByteArray {
        val body = parts.fold(ByteArray(0)) { a, b -> a + b }
        return ByteBuffer.allocate(8 + body.size).putInt(8 + body.size).put(type.toByteArray()).put(body).array()
    }
    private val ftyp = box("ftyp", "M4A ".toByteArray(), ByteArray(4))
    private val audio = ByteArray(200_000) { (it * 31).toByte() }
    /** A 64-bit size header, as Samsung writes it. */
    private val mdat = ByteBuffer.allocate(16 + audio.size).putInt(1).put("mdat".toByteArray()).putLong(16L + audio.size).put(audio).array()
    private val sdln = box("SDLN", "SEQ_TEST".toByteArray())
    private fun smta(mode: Int) = box(
        "smta", ByteArray(4), box("saut", ByteBuffer.allocate(6).putInt(1).putShort(mode.toShort()).array()), box("mdln", "MODEL-X".toByteArray()),
    )
    private val trak = box("trak", ByteArray(300) { 7 })
    private val mvhd = box("mvhd", ByteArray(100))
    private fun udta(mode: Int = 100, extra: ByteArray = ByteArray(0)) = box("udta", sdln, smta(mode), extra)
    private val prefix = ftyp + mdat
    private fun m4a(moov: ByteArray = box("moov", mvhd, udta(), trak)) = prefix + moov

    // ---- the phone ----

    private inner class FakePhone : SamsungSend.Phone {
        val log = ArrayList<String>()
        var failAt: String? = null
        var muteWorks = true
        var onShow = {}
        private fun step(s: String) { log += s; if (failAt == s) error("$s failed") }
        override var hasAccess = true
        override var blocker: String? = null
        var cantIndex: String? = null
        override fun index(file: File): Long? { log += "index " + file.extension; return if (file.isFile && file.extension != cantIndex) 42 else null }
        override fun mute(): Boolean { step("mute"); muted = muteWorks; return muteWorks }
        override fun showRecorder() { step("show"); assertFalse("off the list while it syncs", file.exists()); onShow() }
        override fun openRecording(id: Long) { assertTrue(file.exists()); step("open $id") }
        override fun stopPlayback() = step("stop")
        @Volatile var stuck = 0
        @Volatile var muted = false
        override fun unmute(): Boolean { log += "unmute"; if (stuck > 0) { stuck--; return false }; muted = false; return true }
    }
    private val phone = FakePhone()
    private var pause: (Long) -> Unit = {}
    private val send = SamsungSend(dir, phone) { pause(it) }

    private fun put(bytes: ByteArray = m4a()): ByteArray {
        file.writeBytes(bytes)
        file.setLastModified(1_700_000_000_000)
        return bytes
    }

    private fun assertOriginal(bytes: ByteArray, f: File = file) {
        assertArrayEquals(bytes, f.readBytes())
        assertEquals("modification time", 1_700_000_000_000, f.lastModified())
        assertFalse(hidden.exists())
        assertEquals("no call audio left at rest", emptyList<String>(), dir.list().orEmpty().toList())
    }

    // ---- the file ----

    @Test fun theTranscriptGoesInAndTheAudioStaysAsItWas() {
        put()
        assertTrue(send.send(file, said))
        val out = file.readBytes()
        assertArrayEquals("every byte before the index", prefix, out.copyOf(prefix.size))
        val now = SamsungCallFile.read(file)
        assertEquals(SamsungCallFile.MODE_CALL_WITH_TRANSCRIPT, now.mode)
        assertEquals(words, now.transcript())
        // Everything else in the index is kept, in its order.
        val sttd = now.moov.size - box("moov", mvhd, udta(101), trak).size
        assertArrayEquals(box("moov", mvhd, udta(101, now.moov.copyOfRange(8 + mvhd.size + udta().size, 8 + mvhd.size + udta().size + sttd)), trak), now.moov)
        assertEquals(1_700_000_000_000, file.lastModified())
        assertEquals(emptyList<String>(), dir.list().orEmpty().toList())
        assertEquals(listOf("mute", "index murmur", "show", "index m4a", "open 42", "stop", "unmute"), phone.log)
    }

    /** The recorder app looks the class up by these exact names. */
    @Test fun theBytesNameTheRecordersOwnClass() {
        put()
        send.send(file, said)
        val moov = SamsungCallFile.read(file).moov
        val text = String(moov, Charsets.ISO_8859_1)
        val name = "com.sec.android.app.voicenote.common.util.TextData"
        val at = text.indexOf("java.util.ArrayList")
        assertTrue(at > 0)
        val cls = text.indexOf(name)
        assertTrue(cls > at)
        assertEquals(-7074386552926531709L, ByteBuffer.wrap(moov).getLong(cls + name.length))
        // TC_CLASSDESC flags SC_SERIALIZABLE, seven fields: primitives first, then the array, each by name.
        val fields = cls + name.length + 8
        assertEquals(2, moov[fields].toInt())
        assertEquals(7, ByteBuffer.wrap(moov).getShort(fields + 1).toInt())
        val order = listOf("DConfidenceScore" , "IdataType", "Jduration", "JelapsedTime", "IspeakerId", "JtimeStamp", "[mText")
        var p = fields + 3
        for (f in order) {
            assertEquals(f[0], moov[p].toInt().toChar())
            val n = ByteBuffer.wrap(moov).getShort(p + 1).toInt()
            assertEquals(f.drop(1), String(moov, p + 3, n))
            p += 3 + n
        }
        assertTrue(text.contains("[Ljava/lang/String;"))
    }

    @Test fun anExistingTranscriptIsReplaced() {
        put(m4a(box("moov", mvhd, udta(101, box("sttd", "old text".toByteArray())), trak)))
        send.send(file, said)
        assertEquals(words, SamsungCallFile.read(file).transcript())
        val once = file.readBytes()
        assertFalse(String(once, Charsets.ISO_8859_1).contains("old text"))
        send.send(file, said)
        assertArrayEquals("sending again changes nothing", once, file.readBytes())
    }

    @Test fun otherLayoutsAreRefusedUntouched() {
        val moov = box("moov", mvhd, udta(), trak)
        val bad = mapOf(
            "index first" to ftyp + moov + mdat,
            "no audio" to ftyp + moov,
            "no ftyp" to mdat + moov,
            "two indexes" to prefix + moov + moov,
            "user data last" to m4a(box("moov", mvhd, trak, udta())),
            "no user data" to m4a(box("moov", mvhd, trak)),
            "no kind" to m4a(box("moov", mvhd, box("udta", sdln), trak)),
            "not a call" to m4a(box("moov", mvhd, udta(1), trak)),
            "cut short" to m4a().let { it.copyOf(it.size - 5) },
            "broken child size" to m4a(box("moov", mvhd, udta(), byteArrayOf(0, 0, 0, 3) + "trak".toByteArray())),
            "trailing bytes" to m4a() + ByteArray(3),
        )
        for ((what, bytes) in bad) {
            put(bytes)
            try { send.send(file, said); fail(what) } catch (e: SamsungRefused) { assertTrue(what, e.message!!.contains("Nothing was changed")) }
            assertOriginal(bytes)
        }
        assertFalse("Voice Recorder was never opened", "show" in phone.log)
    }

    // ---- refusals ----

    private fun refused(f: () -> Unit): String = try { f(); throw AssertionError("not refused") } catch (e: SamsungRefused) { e.message!! }

    @Test fun refusesWithoutTouchingTheFile() {
        val bytes = put()
        phone.blocker = "Turn it on first"
        assertEquals("Turn it on first", refused { send.send(file, said) })
        phone.blocker = null
        refused { send.send(file, said.filter { it.error != null }) }
        phone.muteWorks = false
        refused { send.send(file, said) }
        assertOriginal(bytes)
        pause = { file.appendBytes(ByteArray(1)) }
        assertTrue(refused { send.send(file, said) }.contains("still being saved"))
        assertFalse("show" in phone.log)
    }

    @Test fun oneSendAtATime() {
        put()
        var second: String? = null
        phone.onShow = { second = refused { send.send(file, said) } }
        send.send(file, said)
        assertEquals("Another transcript is being sent", second)
        assertFalse(send.busy.value)
    }

    // ---- failures ----

    @Test fun aFailureAtAnyStepPutsTheOriginalBackAndUnmutes() {
        for (step in listOf("mute", "show")) {
            val bytes = put()
            phone.log.clear(); phone.failAt = step
            try { send.send(file, said); fail(step) } catch (e: IllegalStateException) { }
            assertOriginal(bytes)
            assertEquals(step, "unmute", phone.log.last())
            assertFalse(send.busy.value)
        }
        // Already written, checked and back in place: the transcript stays.
        put()
        phone.failAt = "open 42"
        try { send.send(file, said); fail() } catch (e: IllegalStateException) { }
        assertEquals(words, SamsungCallFile.read(file).transcript())
        assertEquals("unmute", phone.log.last())
    }

    @Test fun aHiddenFileAndroidDidNotIndexIsAFailure() {
        val bytes = put()
        phone.cantIndex = "murmur"
        refused { send.send(file, said) }
        assertOriginal(bytes)
        assertFalse("show" in phone.log)
    }

    @Test fun aCopyWithAnotherIndexIsNoBackup() {
        put()
        // The recording's index changes between the read and the copy; its length does not.
        val changed = m4a(box("moov", mvhd, udta(101), trak))
        val racing = SamsungSend(object : File(dir.path) {
            override fun getUsableSpace(): Long { file.writeBytes(changed); file.setLastModified(1_700_000_000_000); return super.getUsableSpace() }
        }, phone) {}
        assertEquals("Couldn't back up the recording", refused { racing.send(file, said) })
        assertOriginal(changed)
    }

    private fun soundComesBack() {
        repeat(500) { if (!phone.muted) return; Thread.sleep(10) }
        fail("still muted")
    }

    @Test fun soundIsTriedAgainUntilItIsBack() {
        pause = { Thread.sleep(1) }
        put()
        phone.stuck = 3
        assertFalse("sent, still muted", send.send(file, said))
        soundComesBack()
        // After a failed send.
        phone.stuck = 3; phone.failAt = "show"
        try { send.send(file, said); fail() } catch (e: IllegalStateException) { }
        soundComesBack()
        // After a kill: the next app start, without the Calls page.
        phone.stuck = 3; phone.muted = true
        assertTrue(SamsungSend(dir, phone) { Thread.sleep(1) }.recover())
        soundComesBack()
    }

    @Test fun recoveryNeverTakesTheAppDown() {
        put()
        killedWhileHidden()
        val broken = object : SamsungSend.Phone by phone { override val hasAccess: Boolean get() = throw OutOfMemoryError("test") }
        val s = SamsungSend(dir, broken)
        assertFalse(s.recover())
        assertFalse(s.busy.value)
        assertTrue("kept for the next try", SamsungSend(dir, phone).recover())
    }

    /** The process dies while Voice Recorder syncs: nothing of [SamsungSend] runs any more. */
    private fun killedWhileHidden() {
        val app = File(root, "killed")
        phone.onShow = { dir.copyRecursively(app); file.parentFile!!.copyRecursively(File(root, "killedCalls")) }
        send.send(file, said)
        phone.onShow = {}
        dir.deleteRecursively(); app.renameTo(dir)
        calls.deleteRecursively(); File(root, "killedCalls").renameTo(calls)
        assertTrue(hidden.exists() && !file.exists())
    }

    @Test fun theNextStartGivesAKilledSendItsNameAndBytesBack() {
        val bytes = put()
        killedWhileHidden()
        phone.hasAccess = false
        assertFalse("kept until access is back", SamsungSend(dir, phone).recover())
        assertTrue(hidden.exists())
        phone.hasAccess = true
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
        assertTrue("nothing left to do", SamsungSend(dir, phone).recover())
    }

    @Test fun recoveryNeverReplacesAFileThatTookTheName() {
        val bytes = put()
        killedWhileHidden()
        file.writeText("someone else's")
        assertTrue(SamsungSend(dir, phone).recover())
        assertEquals("someone else's", file.readText())
        assertOriginal(bytes, File(calls, "Call sample_one (1).m4a"))
    }

    @Test fun aKillInTheMiddleOfWritingIsUndone() {
        val bytes = put()
        killedWhileHidden()
        hidden.renameTo(file)
        file.writeBytes(file.readBytes().copyOf(prefix.size + 20)) // half an index
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun aRecordingThatWentMissingComesBackFromTheCopy() {
        val bytes = put()
        killedWhileHidden()
        hidden.delete()
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun aLeftoverCopyAloneIsDeletedAndTheRecordingLeftAlone() {
        val bytes = put()
        dir.mkdirs(); File(dir, "recording.backup").writeText("half a copy")
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun wordsShareTheSegmentsTime() {
        assertEquals(words, SamsungCallFile.words(said))
        assertEquals(listOf(TimedWord("a", 10, 3), TimedWord("b", 13, 3), TimedWord("c", 16, 3)), SamsungCallFile.words(listOf(MeetingSegment(10, 20, "a b c"))))
        assertNull(SamsungCallFile(0, box("moov", mvhd, udta(), trak)).transcript())
    }
}
