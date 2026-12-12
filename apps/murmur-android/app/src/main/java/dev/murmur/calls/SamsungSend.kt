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
 * D197 "Send to Samsung": writes a transcript into its call recording and makes Samsung Voice
 * Recorder import it. Voice Recorder reads what kind of recording a file is only when it first
 * lists it, and the text only when the recording is opened, so the file is taken off its list
 * for a moment (a name that is not audio) and then opened there.
 *
 * The recording may be the owner's only copy of a call: until it is written, checked and back
 * under its own name, a full copy and a record of what was going on sit in [dir], and any
 * failure (or the next app start, [recover]) puts the original bytes and name back.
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

    private val backup = File(dir, "recording.backup")
    private val pending = File(dir, "pending.json")

    /**
     * Blocking; start it while the app is in front. True: sent. False: sent, but media stays muted
     * until nothing plays ([restoreSound]). @throws SamsungRefused with the reason, anything else for an I/O failure; the
     * recording is then as it was, or complete with its transcript when only opening it failed
     */
    fun send(file: File, segments: List<MeetingSegment>): Boolean {
        if (!_busy.compareAndSet(expect = false, update = true)) throw SamsungRefused("Another transcript is being sent")
        try {
            phone.blocker?.let { throw SamsungRefused(it) }
            putBack()
            val words = SamsungCallFile.words(segments)
            if (words.isEmpty()) throw SamsungRefused("There is no text to send")
            val size = file.length()
            pause(CallJobs.STABLE_MS)
            if (size == 0L || file.length() != size) throw SamsungRefused("The recording is still being saved. Try again later.")
            val original = SamsungCallFile.read(file)
            val sent = original.withTranscript(words)
            val hidden = hidden(file)
            if (hidden.exists()) throw SamsungRefused("A file from an earlier send is in the way. Nothing was changed.")
            dir.mkdirs()
            if (dir.usableSpace < size + sent.moov.size + SPARE_BYTES) throw SamsungRefused("Not enough free space")
            try {
                copy(file, backup)
                if (backup.length() != size || !sameStart(file, backup, original.moovStart) || !SamsungCallFile.read(backup).moov.contentEquals(original.moov)) {
                    throw SamsungRefused("Couldn't back up the recording")
                }
                savePending(file)
                val modified = file.lastModified()
                sent.writeTo(file)
                val now = SamsungCallFile.read(file)
                if (!sameStart(file, backup, original.moovStart) || !now.moov.contentEquals(sent.moov) || now.transcript() != words) {
                    throw SamsungRefused("The recording didn't save correctly, so it was put back")
                }
                file.setLastModified(modified)
                if (!phone.mute()) throw SamsungRefused("Couldn't mute the call's playback, so nothing was sent")
                move(file, hidden)
                phone.index(hidden) ?: throw SamsungRefused("Android didn't take the change, so the recording was put back")
                phone.showRecorder()
                // shortcut: no foreground service holds the process here. With neither accessibility nor the
                // bubble running, Android may freeze it with the recording hidden until it thaws or [recover]
                // runs; run the send in CallJobService if that is ever seen.
                pause(SYNC_WAIT_MS)
                move(hidden, file)
                forget()
            } catch (e: Throwable) {
                putBack()
                throw e
            }
            val id = phone.index(file) ?: throw SamsungRefused("Saved in the recording, but Voice Recorder couldn't open it")
            pause(SYNC_WAIT_MS)
            phone.openRecording(id)
            phone.stopPlayback()
            return restoreSound()
        } catch (e: Throwable) {
            restoreSound()
            throw e
        } finally {
            _busy.value = false
        }
    }

    /** App start and the Calls page: finish what a killed send left. False: a recording is still not back in its place. */
    fun recover(): Boolean {
        if (!_busy.compareAndSet(expect = false, update = true)) return true
        return try {
            restoreSound()
            putBack()
            true
        } catch (e: Throwable) { // runs at every app start: never let it take the app down, not even out of memory
            false
        } finally {
            _busy.value = false
        }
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

    /** Original bytes and name back, then the copy is deleted. A failure keeps the copy and the record for the next try. */
    private fun putBack() {
        if (!pending.isFile) { backup.delete(); return }
        if (!phone.hasAccess) throw SamsungRefused("Allow all files access so Murmur can put a recording back")
        val o = JSONObject(pending.readText(Charsets.UTF_8))
        val file = File(o.getString("path"))
        val hidden = hidden(file)
        val original = SamsungCallFile.read(backup)
        var back = file
        if (!hidden.exists() && sameStart(file, backup, original.moovStart)) {
            original.writeTo(file)
            file.setLastModified(o.getLong("modified"))
        } else {
            if (sameStart(hidden, backup, original.moovStart)) original.writeTo(hidden) else copy(backup, hidden)
            hidden.setLastModified(o.getLong("modified"))
            // Another file took the name meanwhile: it stays, and the recording gets a free one.
            back = generateSequence(0) { it + 1 }
                .map { n -> if (n == 0) file else File(file.parentFile, "${file.nameWithoutExtension} ($n).${file.extension}") }
                .first { !it.exists() }
            move(hidden, back)
        }
        forget()
        phone.index(back)
    }

    /** The recording is safe: the record goes first, so the copy alone never triggers a restore. */
    private fun forget() {
        Files.delete(pending.toPath())
        backup.delete()
    }

    private fun savePending(file: File) {
        val tmp = File(dir, "pending.tmp")
        FileOutputStream(tmp).use {
            it.write(JSONObject().put("path", file.path).put("modified", file.lastModified()).toString().toByteArray())
            it.fd.sync()
        }
        if (!tmp.renameTo(pending)) throw SamsungRefused("Couldn't prepare the recording")
        FileChannel.open(dir.toPath(), StandardOpenOption.READ).use { it.force(true) }
    }

    private fun copy(from: File, to: File) = FileOutputStream(to).use { out ->
        from.inputStream().use { it.copyTo(out) }
        out.fd.sync()
    }

    /** Never replaces: throws when [to] exists. */
    private fun move(from: File, to: File) { Files.move(from.toPath(), to.toPath()) }

    private fun hidden(file: File) = File(file.path + HIDDEN)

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
        /** shortcut: Voice Recorder gives no sign that it has synced, so this is a fixed guess; raise it if a slow phone or a long list misses the change. */
        const val SYNC_WAIT_MS = 4_000L
        private const val UNMUTE_RETRY_MS = 2_000L
        private const val SPARE_BYTES = 16L shl 20
    }
}
