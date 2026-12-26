package dev.murmur.calls

import com.sec.android.app.voicenote.common.util.TextData
import dev.murmur.core.MeetingSegment
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.io.ObjectInputStream
import java.io.ObjectOutputStream
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.channels.FileChannel
import java.nio.file.StandardOpenOption

/** Why a transcript was not sent, in words for the owner (never a file name). */
class SamsungRefused(message: String) : IOException(message)

/** One spoken word and when it was said. */
data class TimedWord(val text: String, val startMs: Long, val durationMs: Long)

/**
 * D245: a Samsung call recording as Voice Recorder reads it: an m4a whose index (`moov`) is the
 * last box and carries `udta/smta/saut` (the kind of recording) and `udta/sttd` (the transcript).
 * Only `moov` is ever rebuilt, so every byte of audio before it, and the offsets that point
 * there, stay as they were. Any other layout is refused.
 */
class SamsungCallFile(val moovStart: Long, val moov: ByteArray) {
    private class Box(val type: String, val start: Int, val body: Int, val end: Int)

    private val udta: Box
    private val saut: Box

    init {
        val top = boxes(moov, HEADER, moov.size)
        if (top.size < 2 || top[0].type != "mvhd" || top[1].type != "udta" || top.count { it.type == "udta" } != 1) throw unsupported()
        udta = top[1]
        val smta = kids(udta).singleOrNull { it.type == "smta" && it.end - it.body >= 4 } ?: throw unsupported()
        saut = boxes(moov, smta.body + 4, smta.end).singleOrNull { it.type == "saut" && it.end - it.body == 6 } ?: throw unsupported()
        if (mode != MODE_CALL && mode != MODE_CALL_WITH_TRANSCRIPT) throw unsupported()
    }

    val mode: Int get() = ByteBuffer.wrap(moov).getShort(saut.body + 4).toInt()

    /** The transcript in the file, or null. Java deserialization: only for a file this app just wrote. */
    fun transcript(): List<TimedWord>? = kids(udta).singleOrNull { it.type == STTD }?.let { b ->
        (ObjectInputStream(ByteArrayInputStream(moov, b.body, b.end - b.body)).use { it.readObject() } as List<*>)
            .map { it as TextData }.map { TimedWord(it.mText[0]!!.removeSuffix(" "), it.timeStamp, it.duration) }
    }

    /** The index with [words] as its transcript (an existing one is replaced), marked as a call with a transcript. */
    fun withTranscript(words: List<TimedWord>): SamsungCallFile {
        val src = moov.copyOf()
        ByteBuffer.wrap(src).putShort(saut.body + 4, MODE_CALL_WITH_TRANSCRIPT.toShort())
        val user = ByteArrayOutputStream()
        for (b in kids(udta)) if (b.type != STTD) user.write(src, b.start, b.end - b.start)
        user.write(box(STTD, serialize(words)))
        val body = src.copyOfRange(HEADER, udta.start) + box("udta", user.toByteArray()) + src.copyOfRange(udta.end, src.size)
        return SamsungCallFile(moovStart, box("moov", body))
    }

    /** Puts this index at the end of [file], whose bytes before [moovStart] are not touched, and syncs it to disk. Never creates the file. */
    fun writeTo(file: File) = FileChannel.open(file.toPath(), StandardOpenOption.WRITE).use { f ->
        f.position(moovStart)
        val b = ByteBuffer.wrap(moov)
        while (b.hasRemaining()) f.write(b)
        f.truncate(moovStart + moov.size)
        f.force(true)
    }

    private fun kids(b: Box) = boxes(moov, b.body, b.end)

    companion object {
        const val MODE_CALL = 100
        const val MODE_CALL_WITH_TRANSCRIPT = 101
        /** Murmur does not tell speakers apart: every word is the same one. */
        const val SPEAKER = 1
        private const val STTD = "sttd"
        private const val HEADER = 8
        /** Far above any call's index; a broken size must not fill the memory. */
        private const val MAX_MOOV = 64L shl 20

        private fun unsupported() = SamsungRefused("This isn't a call recording Murmur can write to. Nothing was changed.")

        /** @throws SamsungRefused when [file] is not laid out as described above */
        fun read(file: File): SamsungCallFile = RandomAccessFile(file, "r").use { f ->
            val types = ArrayList<String>()
            var at = 0L
            var moovStart = 0L
            val len = f.length()
            while (at < len) {
                if (len - at < HEADER) throw unsupported()
                f.seek(at)
                var size = f.readInt().toLong() and 0xFFFFFFFFL
                val type = ByteArray(4).also(f::readFully).toString(Charsets.ISO_8859_1)
                var header = HEADER
                if (size == 1L && len - at >= 16) { size = f.readLong(); header = 16 }
                if (size < header || size > len - at || (type == "moov" && header != HEADER)) throw unsupported()
                types += type
                moovStart = at
                at += size
            }
            val last = len - moovStart
            if (types.firstOrNull() != "ftyp" || "mdat" !in types || types.lastOrNull() != "moov" || types.count { it == "moov" } != 1 || last > MAX_MOOV) {
                throw unsupported()
            }
            f.seek(moovStart)
            SamsungCallFile(moovStart, ByteArray(last.toInt()).also(f::readFully))
        }

        /** Each segment's words, spread evenly over its time; failed and empty segments are left out. */
        fun words(segments: List<MeetingSegment>): List<TimedWord> = segments.filter { it.error == null }.flatMap { s ->
            val w = s.text.split(Regex("\\s+")).filter { it.isNotEmpty() }
            val span = (s.endMs - s.startMs).coerceAtLeast(0)
            w.mapIndexed { i, t -> TimedWord(t, s.startMs + span * i / w.size, span / w.size) }
        }

        private fun serialize(words: List<TimedWord>): ByteArray {
            val list = ArrayList<TextData>()
            for (w in words) list += TextData().apply {
                ConfidenceScore = 1.0; speakerId = SPEAKER; mText[0] = w.text + " "
                timeStamp = w.startMs; elapsedTime = w.startMs; duration = w.durationMs
            }
            return ByteArrayOutputStream().also { out -> ObjectOutputStream(out).use { it.writeObject(list) } }.toByteArray()
        }

        private fun box(type: String, body: ByteArray): ByteArray =
            ByteBuffer.allocate(HEADER + body.size).putInt(HEADER + body.size).put(type.toByteArray(Charsets.ISO_8859_1)).put(body).array()

        /** The boxes that fill [from] until [to] exactly (32-bit sizes: they are inside `moov`). */
        private fun boxes(b: ByteArray, from: Int, to: Int): List<Box> {
            val out = ArrayList<Box>()
            var at = from
            while (at < to) {
                if (to - at < HEADER) throw unsupported()
                val size = ByteBuffer.wrap(b).getInt(at)
                if (size < HEADER || size > to - at) throw unsupported()
                out += Box(String(b, at + 4, 4, Charsets.ISO_8859_1), at, at + HEADER, at + size)
                at += size
            }
            return out
        }
    }
}
