package dev.murmur.calls

import dev.murmur.core.MeetingSegment
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.nio.channels.FileChannel
import java.nio.file.Files
import java.nio.file.StandardOpenOption
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * D245 "Send to Samsung": writes a transcript into its call recording and makes Samsung Voice
 * Recorder import it. Voice Recorder reads what kind of recording a file is only when it first
 * lists it, and the text only when the recording is opened, so the file is taken off its list
 * for a moment (a name that is not audio) and then opened there.
 *
 * The recording may be the owner's only copy of a call: until it is written, checked and back
 * under its own name, a full copy and a record of what was going on sit in a folder of [dir]
 * ([Kept]), and any failure (or the next app start, [recover]) puts the original bytes and name back.
 * Nothing here logs: file names name the contact.
 */
class SamsungSend(private val dir: File, private val phone: Phone, private val pause: (Long) -> Unit = { Thread.sleep(it) }) {
    /** What the phone does for a send. The app's is [SamsungRecorder]; tests use a fake. */
    interface Phone {
        /** "All files access" is granted. */
        val hasAccess: Boolean
        /** Why Murmur can't bring Voice Recorder up by itself, or null. */
        val blocker: String?
        /** Has Android index [file] now; its media id, or null. */
        fun index(file: File): Long?
        /** Silences media until [unmute]; false when the phone refused. */
        fun mute(): Boolean
        /** [file] is about to come (back) into the phone's media index as a new entry: it is no new call. */
        fun leaves(file: File)
        fun showRecorder()
        fun openRecording(id: Long)
        /** Stops the playback that opening a recording starts. */
        fun stopPlayback()
        /** Undoes [mute]; false while media is still silenced. */
        fun unmute(): Boolean
    }

    private val _busy = MutableStateFlow(false)
    /** A send (or a recovery) is running. */
    val busy: StateFlow<Boolean> = _busy

    val hasAccess: Boolean get() = phone.hasAccess

    /** Every recording was back at the last look. */
    @Volatile private var allBack = true

    private fun kept() = dir.listFiles { f -> f.isDirectory }.orEmpty().map(::Kept)

    /**
     * Blocking; start it while the app is in front. True: sent. False: sent, but media stays muted
     * until nothing plays ([restoreSound]). @throws SamsungRefused with the reason, anything else for an I/O failure; the
     * recording is then as it was, or complete with its transcript when only opening it failed
     */
    fun send(file: File, segments: List<MeetingSegment>): Boolean {
        if (!_busy.compareAndSet(expect = false, update = true)) throw SamsungRefused("Another transcript is being sent")
        try {
            phone.blocker?.let { throw SamsungRefused(it) }
            putBackAll()
            if (kept().any { it.path() == file.path }) throw SamsungRefused(NOT_BACK)
            val words = SamsungCallFile.words(segments)
            if (words.isEmpty()) throw SamsungRefused("There is no text to send")
            if (!file.isFile) throw SamsungRefused("The recording isn't there any more")
            val size = file.length()
            pause(CallJobs.STABLE_MS)
            if (size == 0L || file.length() != size) throw SamsungRefused("The recording is still being saved. Try again later.")
            val original = SamsungCallFile.read(file)
            val sent = original.withTranscript(words)
            val hidden = hidden(file)
            if (hidden.exists()) throw SamsungRefused("A file from an earlier send is in the way. Nothing was changed.")
            val kept = Kept(generateSequence(0) { it + 1 }.map { File(dir, "$it") }.first { !it.exists() })
            kept.at.mkdirs()
            if (dir.usableSpace < size + 2L * sent.moov.size + SPARE_BYTES) { kept.at.delete(); throw SamsungRefused("Not enough free space") }
            try {
                copy(file, kept.backup)
                // Nothing is written yet, so a recording changed or deleted since it was read stays that way.
                if (!same(file, kept.backup) || !SamsungCallFile.read(kept.backup).moov.contentEquals(original.moov)) {
                    throw SamsungRefused("The recording changed just now. Try again later.")
                }
                FileOutputStream(kept.written).use { it.write(sent.moov); it.fd.sync() }
                kept.record(file)
                val modified = file.lastModified()
                sent.writeTo(file)
                val now = SamsungCallFile.read(file)
                if (!sameStart(file, kept.backup, original.moovStart) || !now.moov.contentEquals(sent.moov) || now.transcript() != words) {
                    throw SamsungRefused("The recording didn't save correctly, so it was put back")
                }
                file.setLastModified(modified)
                if (!phone.mute()) throw SamsungRefused("Couldn't mute the call's playback, so nothing was sent")
                phone.leaves(file)
                move(file, hidden)
                phone.index(hidden) ?: throw SamsungRefused("Android didn't take the change, so the recording was put back")
                phone.showRecorder()
                // shortcut: no foreground service holds the process here. With neither accessibility nor the
                // bubble running, Android may freeze it with the recording hidden until it thaws or [recover]
                // runs; run the send in CallJobService if that is ever seen.
                pause(SYNC_WAIT_MS)
                move(hidden, file)
                kept.forget()
            } catch (e: Throwable) {
                val otherwise = try { kept.putBack() } catch (x: Throwable) { allBack = false; throw SamsungRefused(NOT_BACK) }
                throw if (otherwise == null) e else SamsungRefused(otherwise)
            }
            // The transcript is in the recording from here on.
            try {
                val id = phone.index(file) ?: throw SamsungRefused(NOT_OPENED)
                pause(SYNC_WAIT_MS)
                phone.openRecording(id)
            } catch (e: Exception) { throw SamsungRefused(NOT_OPENED) }
            runCatching { phone.stopPlayback() } // media stays muted while it plays
            return restoreSound()
        } catch (e: Throwable) {
            restoreSound()
            throw e
        } finally {
            _busy.value = false
        }
    }

    /** App start and the Calls page: finish what a killed send left; a second caller waits for the first. False: a recording is still not back in its place. */
    @Synchronized
    fun recover(): Boolean {
        if (!_busy.compareAndSet(expect = false, update = true)) return allBack
        try {
            restoreSound()
            putBackAll()
        } catch (e: Throwable) { // runs at every app start: never let it take the app down, not even out of memory
            allBack = false
        } finally {
            _busy.value = false
        }
        return allBack
    }

    /** One recording that can't be put back yet does not stop the others. */
    private fun putBackAll() {
        allBack = kept().map { k -> runCatching { k.putBack() }.isSuccess }.all { it }
    }

    private val retrying = AtomicBoolean()

    /**
     * Undoes the mute, now or, while the call still plays or Android refuses, as soon as it works:
     * tried again for as long as the process lives, and by [recover] at its next start. Never
     * during a send, which needs the silence.
     */
    private fun restoreSound(): Boolean {
        if (unmuted()) return true
        if (retrying.compareAndSet(false, true)) thread(name = "murmur-unmute", isDaemon = true) {
            var done = false
            while (!done) {
                pause(UNMUTE_RETRY_MS)
                if (_busy.compareAndSet(expect = false, update = true)) {
                    done = unmuted()
                    // Inside the busy section, so a send that fails right after starts its own retry.
                    if (done) retrying.set(false)
                    _busy.value = false
                }
            }
        }
        return false
    }

    private fun unmuted() = runCatching { phone.unmute() }.getOrDefault(false)

    /** What is kept of one recording while a send changes it, in its own folder [at]. */
    private inner class Kept(val at: File) {
        val backup = File(at, "recording.backup")
        /** The index this send writes, so a write that was cut short can be told from someone else's change. */
        val written = File(at, "recording.index")
        private val pending = File(at, "pending.json")
        private val pendingTmp = File(at, "pending.tmp")

        fun path(): String? = runCatching { JSONObject(pending.readText(Charsets.UTF_8)).getString("path") }.getOrNull()

        fun record(file: File) {
            FileOutputStream(pendingTmp).use {
                it.write(JSONObject().put("path", file.path).put("modified", file.lastModified()).toString().toByteArray())
                it.fd.sync()
            }
            if (!pendingTmp.renameTo(pending)) throw SamsungRefused("Couldn't prepare the recording")
            for (d in listOf(at, dir)) FileChannel.open(d.toPath(), StandardOpenOption.READ).use { it.force(true) }
        }

        /**
         * The name back first, then the original bytes, then the copy is deleted. May stop anywhere
         * and run again; a failure keeps the copy and the record for the next try. Returns what is
         * not as it was, in words for the owner, or null.
         */
        fun putBack(): String? {
            if (!pending.isFile) { at.deleteRecursively(); return null }
            if (!phone.hasAccess) throw SamsungRefused(NOT_BACK)
            val o = JSONObject(pending.readText(Charsets.UTF_8))
            val file = File(o.getString("path"))
            val hidden = hidden(file)
            // Another file took the name meanwhile: it stays, and the recording gets a free one.
            fun names() = generateSequence(0) { it + 1 }
                .map { n -> if (n == 0) file else File(file.parentFile, "${file.nameWithoutExtension} ($n).${file.extension}") }
            fun comeBack(): File {
                val to = names().first { !it.exists() }
                noNewCall(to)
                move(hidden, to)
                to.setLastModified(o.getLong("modified"))
                phone.index(to)
                return to
            }
            val original = runCatching { SamsungCallFile.read(backup) }.getOrNull()
            val named = if (readable(hidden) || original != null && sameStart(hidden, backup, original.moovStart)) comeBack() else null
            val there = listOfNotNull(named) + names().takeWhile { it.exists() }
            if (original == null) {
                // This may be the last copy, or unreadable only for now: it goes only when the recording itself is found.
                val index = if (written.isFile) written.readBytes() else ByteArray(0)
                if (there.none { f -> runCatching { SamsungCallFile.read(f).moov.contentEquals(index) }.getOrDefault(false) }) throw SamsungRefused(NOT_BACK)
                forget()
                return "Murmur's copy was damaged. The recording has the new transcript."
            }
            val back = there.firstOrNull { isOurs(it, original) } ?: run {
                copy(backup, hidden)
                if (!same(hidden, backup)) throw SamsungRefused(NOT_BACK)
                comeBack()
            }
            if (!same(back, backup)) {
                // Whole, only with the new transcript: a write that runs out of space would leave it worse.
                if (dir.usableSpace < 2L * original.moov.size && readable(back)) throw SamsungRefused(NOT_BACK)
                original.writeTo(back)
                if (!same(back, backup)) throw SamsungRefused(NOT_BACK)
            }
            back.setLastModified(o.getLong("modified"))
            noNewCall(back) // again: a kill or a full disk may have lost the first
            phone.index(back)
            forget()
            return if (back == file) null else "Not sent. The recording is back with a number added to its name."
        }

        /** Not worth keeping a recording from its name for. */
        private fun noNewCall(f: File) { try { phone.leaves(f) } catch (e: Exception) { } }

        /** [f] is the recording with the original index, this send's, or a mix of both or blanks (a write that was cut short). */
        private fun isOurs(f: File, original: SamsungCallFile): Boolean {
            val sent = if (written.isFile) written.readBytes() else ByteArray(0)
            val from = original.moovStart
            if (!sameStart(f, backup, from) || f.length() - from > maxOf(sent.size, original.moov.size)) return false
            val tail = f.inputStream().use { it.channel.position(from); it.readBytes() }
            return tail.indices.all { i -> tail[i].let { it == sent.getOrNull(i) || it == original.moov.getOrNull(i) || it == 0.toByte() } }
        }

        /** The recording is safe: the record goes first, so the copy alone never triggers a restore. */
        fun forget() {
            Files.delete(pending.toPath())
            at.deleteRecursively()
        }
    }

    /** Audio and index are whole and laid out as in a call recording. */
    private fun readable(f: File) = runCatching { SamsungCallFile.read(f) }.isSuccess

    private fun copy(from: File, to: File) = FileOutputStream(to).use { out ->
        from.inputStream().use { it.copyTo(out) }
        out.fd.sync()
    }

    /** Never replaces: throws when [to] exists. */
    private fun move(from: File, to: File) { Files.move(from.toPath(), to.toPath()) }

    private fun hidden(file: File) = File(file.path + HIDDEN)

    private fun same(a: File, b: File) = a.length() == b.length() && sameStart(a, b, b.length())

    /** The first [n] bytes of both files are the same (false when either is missing or shorter). */
    private fun sameStart(a: File, b: File, n: Long): Boolean {
        if (!a.isFile || !b.isFile || a.length() < n || b.length() < n) return false
        a.inputStream().use { x ->
            b.inputStream().use { y ->
                var left = n
                while (left > 0) {
                    val k = minOf(left, 1L shl 16).toInt()
                    if (!x.readNBytes(k).contentEquals(y.readNBytes(k))) return false
                    left -= k
                }
            }
        }
        return true
    }

    companion object {
        /** Not an audio extension, so the phone's media index and Voice Recorder drop the file. */
        const val HIDDEN = ".murmur"
        const val NOT_BACK = "The recording isn't fully restored yet. Murmur will try again."
        private const val NOT_OPENED = "Saved in the recording, but Voice Recorder couldn't open it"
        /** shortcut: Voice Recorder gives no sign that it has synced, so this is a fixed guess; raise it if a slow phone or a long list misses the change. */
        const val SYNC_WAIT_MS = 4_000L
        private const val UNMUTE_RETRY_MS = 2_000L
        private const val SPARE_BYTES = 16L shl 20
    }
}
