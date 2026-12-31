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

/** D245: a transcript into a Samsung call recording and back out. Made-up bytes and text; no real recording. */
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
        /** The app is killed at this many calls from now: nothing of [SamsungSend] runs after it but its catch, which only gives up. */
        var killIn = -1
        private fun alive() { if (killIn-- == 0) throw ThreadDeath() }
        val left = ArrayList<String>()
        private var indexed = file
        override fun index(file: File): Long? { alive(); indexed = file; log += "index " + file.extension; return if (file.isFile && file.extension != cantIndex) 42 else null }
        override fun mute(): Boolean { step("mute"); muted = muteWorks; return muteWorks }
        override fun leaves(file: File) { alive(); left += file.name; step("leaves") }
        override fun showRecorder() { step("show"); assertFalse("off the list while it syncs", File(indexed.path.removeSuffix(SamsungSend.HIDDEN)).exists()); onShow() }
        override fun openRecording(id: Long) { assertTrue(indexed.exists()); step("open $id") }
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
        assertEquals(listOf("mute", "leaves", "index murmur", "show", "index m4a", "open 42", "stop", "unmute"), phone.log)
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
        for (step in listOf("mute", "leaves", "show")) {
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
        assertTrue(refused { send.send(file, said) }.startsWith("Saved in the recording"))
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
        assertEquals("The recording changed just now. Try again later.", refused { racing.send(file, said) })
        assertOriginal(changed)
    }

    private fun soundComesBack() {
        repeat(1000) { if (!phone.muted) return; Thread.sleep(10) }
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

    private fun kept(name: String) = dir.walk().first { it.name == name }

    @Test fun anUnreadableCopyDoesNotKeepTheNameBack() {
        put()
        killedWhileHidden()
        val sent = hidden.readBytes()
        for (bad in listOf(ByteArray(0), kept("recording.backup").readBytes().copyOf(1_000))) {
            kept("recording.backup").writeBytes(bad)
            assertTrue(SamsungSend(dir, phone).recover())
            assertOriginal(sent)
            put(); killedWhileHidden()
        }
    }

    /** The copy may be the last one: another call under the old name, or under an "(n)" one, is no proof that it isn't needed. */
    @Test fun anUnreadableCopyIsKeptUntilTheRecordingIsFound() {
        val theirs = m4a(box("moov", mvhd, udta(), box("trak", ByteArray(300) { 8 })))
        for (damaged in listOf(false, true)) {
            val bytes = put()
            killedWhileHidden()
            if (damaged) hidden.writeBytes(ByteArray(10)) else hidden.delete()
            file.writeBytes(theirs)
            File(calls, "Call sample_one (1).m4a").writeBytes(theirs)
            val copy = kept("recording.backup").readBytes()
            kept("recording.backup").writeBytes(ByteArray(10))
            assertFalse(SamsungSend(dir, phone).recover())
            assertTrue(kept("recording.backup").isFile && kept("pending.json").isFile)
            val other = File(calls, "Call sample_two.m4a").apply { writeBytes(m4a()) }
            assertTrue("others can be sent", SamsungSend(dir, phone) {}.send(other, said))
            // It could not be read only for a moment.
            kept("recording.backup").writeBytes(copy)
            assertTrue(SamsungSend(dir, phone).recover())
            assertArrayEquals(theirs, file.readBytes())
            assertOriginal(bytes, File(calls, "Call sample_one (2).m4a"))
            calls.listFiles()!!.forEach { it.delete() }
        }
    }

    /** The copy can be read, but not the audio in it: the recording, which was checked before it was hidden, is not written over with it. */
    @Test fun aDamagedCopyIsNotWrittenOverAGoodRecording() {
        put()
        killedWhileHidden()
        val sent = hidden.readBytes()
        kept("recording.backup").let { f -> f.writeBytes(f.readBytes().also { it[100_000] = (it[100_000] + 1).toByte() }) }
        assertTrue(SamsungSend(dir, phone).recover())
        assertArrayEquals(sent, file.readBytes())
    }

    @Test fun oneStuckRecordingDoesNotBlockTheOthers() {
        put()
        killedWhileHidden()
        hidden.writeBytes(ByteArray(10)); kept("recording.backup").writeBytes(ByteArray(10))
        val other = File(calls, "Call sample_two.m4a").apply { writeBytes(m4a()) }
        assertFalse(SamsungSend(dir, phone).recover())
        val s = SamsungSend(dir, phone) {}
        assertTrue(s.send(other, said))
        assertEquals(words, SamsungCallFile.read(other).transcript())
        assertFalse("still said", s.recover())
        assertTrue("still kept", hidden.exists() && kept("pending.json").isFile)
    }

    @Test fun theNameComesBackAlsoWhenTheDiskIsFull() {
        val bytes = put(m4a(box("moov", mvhd, udta(101, box("sttd", ByteArray(20_000) { 9 })), trak)))
        killedWhileHidden()
        val sent = hidden.readBytes()
        assertFalse(SamsungSend(object : File(dir.path) { override fun getUsableSpace() = 0L }, phone).recover())
        assertFalse(hidden.exists())
        assertArrayEquals("whole, with the new transcript for now", sent, file.readBytes())
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun aRecoveredRecordingIsNoNewCall() {
        put()
        killedWhileHidden()
        file.writeText("someone else's")
        phone.left.clear()
        assertTrue(SamsungSend(dir, phone).recover())
        assertTrue("Call sample_one (1).m4a" in phone.left)
        file.delete(); calls.listFiles()!!.forEach { it.delete() }
        put(); killedWhileHidden()
        hidden.delete()
        phone.left.clear()
        assertTrue(SamsungSend(dir, phone).recover())
        assertTrue("made again from the copy", file.name in phone.left)
    }

    @Test fun aFailedSendSaysWhenTheNameIsAnother() {
        put()
        phone.onShow = { file.writeText("someone else's"); error("show failed") }
        assertEquals("Not sent. The recording is back with a number added to its name.", refused { send.send(file, said) })
    }

    /** The transcript is in by then, so this is not a failed send. */
    @Test fun playbackThatCantBeStoppedIsStillSent() {
        put()
        phone.failAt = "stop"
        assertTrue(send.send(file, said))
        assertEquals(words, SamsungCallFile.read(file).transcript())
    }

    /** The Calls page opened while the app start still puts recordings back: it waits for the answer. */
    @Test fun aRecoveryDuringAnotherSaysTheTruth() {
        put()
        killedWhileHidden()
        val inside = java.util.concurrent.CountDownLatch(1)
        val go = java.util.concurrent.CountDownLatch(1)
        val s = SamsungSend(dir, object : SamsungSend.Phone by phone { override val hasAccess: Boolean get() { inside.countDown(); go.await(); return false } })
        val first = kotlin.concurrent.thread { s.recover() }
        inside.await()
        var second: Boolean? = null
        val page = kotlin.concurrent.thread { second = s.recover() }
        page.join(200)
        go.countDown(); first.join(); page.join()
        assertEquals(false, second)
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

    /** The app is killed between any two steps: every state the files can be in, then the next app start (which may be killed, too). */
    @Test fun aKillAtAnyStepIsUndone() {
        val shorter = m4a(box("moov", mvhd, udta(101, box("sttd", ByteArray(20_000) { 9 })), trak)) // its new index is the smaller one
        for (bytes in listOf(m4a(), shorter)) {
            put(bytes)
            killedWhileHidden()
            val sent = hidden.readBytes()
            val slot = kept("recording.backup").parentFile!!
            val left = slot.listFiles()!!.associate { it.name to it.readBytes() }
            assertEquals(setOf("recording.backup", "recording.index", "pending.json"), left.keys)
            val second = File(calls, "Call sample_one (1).m4a")
            fun state(what: String, at: File, content: ByteArray?, inApp: Map<String, ByteArray> = left) {
                // The recovery is killed, too, at its every step; and the name may be taken by now.
                for (theirs in listOf(false, true)) for (kill in -1..5) {
                    if (theirs && at == file && content != null || !theirs && at == second) continue
                    calls.listFiles()!!.forEach { it.delete() }
                    dir.deleteRecursively(); slot.mkdirs()
                    content?.let { at.writeBytes(it); at.setLastModified(1_700_000_000_000) }
                    if (theirs) file.writeText("someone else's")
                    inApp.forEach { (n, b) -> File(slot, n).writeBytes(b) }
                    val how = "$what, taken $theirs, killed at $kill"
                    phone.killIn = kill
                    SamsungSend(dir, phone).recover()
                    phone.killIn = -1
                    val back = if (theirs) second else file
                    repeat(2) {
                        assertTrue(how, SamsungSend(dir, phone).recover())
                        assertOriginal(bytes, back)
                        assertEquals(how, setOf(file.name, back.name), calls.list()!!.toSet())
                    }
                }
            }
            // Before the record of the send: the recording is not touched yet.
            val copy = left.getValue("recording.backup"); val index = left.getValue("recording.index")
            state("half a copy", file, bytes, mapOf("recording.backup" to copy.copyOf(1_000)))
            state("half an index", file, bytes, mapOf("recording.backup" to copy, "recording.index" to index.copyOf(9)))
            state("half a record", file, bytes, mapOf("recording.backup" to copy, "recording.index" to index, "pending.tmp" to ByteArray(3)))
            state("not written yet", file, bytes)
            // Writing the new index over the old one, cut short anywhere.
            for (n in listOf(1, 7, 8, 100, index.size / 2, index.size - 1, index.size)) {
                val cut = prefix + index.copyOf(n) + bytes.drop(prefix.size + n)
                state("written $n", file, cut)
                state("blank blocks after a power cut $n", file, prefix + index.copyOf(n) + ByteArray(maxOf(index.size, bytes.size - prefix.size) - n))
            }
            state("written", file, sent)
            state("off the list", hidden, sent)
            state("back, not yet forgotten", file, sent)
            // Killed while an earlier start was putting it back.
            state("index put back", hidden, bytes)
            state("half a copy put back", hidden, bytes.copyOf(5_000))
            state("gone", file, null)
            state("under a free name, new index", second, sent)
            state("under a free name, old index", second, bytes)
        }
    }

    @Test fun aRecordingSomeoneElseChangedAfterAKillIsKeptBesideTheOriginal() {
        val bytes = put()
        killedWhileHidden()
        hidden.delete()
        val theirs = m4a(box("moov", mvhd, udta(101, box("sttd", "their transcript".toByteArray())), trak))
        file.writeBytes(theirs)
        assertTrue(SamsungSend(dir, phone).recover())
        assertArrayEquals(theirs, file.readBytes())
        assertOriginal(bytes, File(calls, "Call sample_one (1).m4a"))
    }

    @Test fun aRecordingDeletedBeforeTheWriteStaysDeleted() {
        put()
        val racing = SamsungSend(object : File(dir.path) {
            override fun getUsableSpace(): Long { file.delete(); return super.getUsableSpace() }
        }, phone) {}
        try { racing.send(file, said); fail() } catch (e: java.io.IOException) { }
        assertEquals("nothing made up in its place", emptyList<String>(), calls.list()!!.toList())
        assertEquals(emptyList<String>(), dir.list()!!.toList())
        assertEquals("The recording isn't there any more", refused { send.send(file, said) })
        try { SamsungCallFile(prefix.size.toLong(), box("moov", mvhd, udta(), trak)).writeTo(file); fail() } catch (e: java.nio.file.NoSuchFileException) { }
        assertFalse(file.exists())
    }

    @Test fun aFullDiskLeavesTheRecordingAlone() {
        val bytes = put()
        val full = SamsungSend(object : File(dir.path) { override fun getUsableSpace() = 1_000L }, phone) {}
        assertEquals("Not enough free space", refused { full.send(file, said) })
        assertOriginal(bytes)
        // It fills up later: the copy, then the new index, can't be written. /dev/full refuses every byte.
        org.junit.Assume.assumeTrue(File("/dev/full").exists())
        for (name in listOf("recording.backup", "recording.index", "pending.tmp")) {
            val filling = SamsungSend(object : File(dir.path) {
                override fun getUsableSpace() = super.getUsableSpace().also { Files.createSymbolicLink(File(File(dir.path).walk().last(), name).toPath(), File("/dev/full").toPath()) }
            }, phone) {}
            try { filling.send(file, said); fail(name) } catch (e: java.io.IOException) { }
            assertOriginal(bytes)
        }
        assertFalse("show" in phone.log)
    }

    @Test fun aRecordingThatCantBeWrittenIsLeftAlone() {
        val bytes = put()
        org.junit.Assume.assumeTrue(file.setWritable(false) && !Files.isWritable(file.toPath()))
        try { send.send(file, said); fail() } catch (e: java.io.IOException) { }
        assertOriginal(bytes)
    }

    /** Samsung's app has the recording open: its handle keeps working through the send, and it reads the same audio. */
    @Test fun aRecordingOpenElsewhereKeepsItsAudio() {
        put()
        file.inputStream().use { open ->
            open.readNBytes(1_000)
            send.send(file, said)
            assertArrayEquals(prefix.copyOfRange(1_000, prefix.size), open.readNBytes(prefix.size - 1_000))
        }
    }

    @Test fun aFailureThatCantBeUndoneSaysSoAndIsTriedAgain() {
        val bytes = put()
        phone.onShow = { phone.hasAccess = false; error("show failed") }
        assertEquals(SamsungSend.NOT_BACK, refused { send.send(file, said) })
        assertTrue("the copy stays", kept("recording.backup").isFile)
        phone.hasAccess = true
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun aLeftoverCopyAloneIsDeletedAndTheRecordingLeftAlone() {
        val bytes = put()
        File(dir, "0").mkdirs(); File(dir, "0/recording.backup").writeText("half a copy")
        assertTrue(SamsungSend(dir, phone).recover())
        assertOriginal(bytes)
    }

    @Test fun wordsShareTheSegmentsTime() {
        assertEquals(words, SamsungCallFile.words(said))
        assertEquals(listOf(TimedWord("a", 10, 3), TimedWord("b", 13, 3), TimedWord("c", 16, 3)), SamsungCallFile.words(listOf(MeetingSegment(10, 20, "a b c"))))
        assertNull(SamsungCallFile(0, box("moov", mvhd, udta(), trak)).transcript())
    }
}
