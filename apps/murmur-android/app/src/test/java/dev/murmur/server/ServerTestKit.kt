package dev.murmur.server

import java.io.File
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.util.concurrent.CopyOnWriteArrayList

internal fun sha(b: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(b).joinToString("") { "%02x".format(it) }

internal fun tempDirs(): Pair<File, ModelDirs> {
    val root = kotlin.io.path.createTempDirectory("srvlib").toFile()
    return root to ModelDirs(File(root, "models"), File(root, "parakeet"), File(root, "hebrew"), File(root, "llm"))
}

internal fun model(
    id: String, kind: ModelKind?, engine: String?, files: List<LibraryFile>,
    catalogueId: String? = null, title: String = id,
) = LibraryModel(id, title, kind, kind?.wire ?: "newkind", null, catalogueId, engine, files)

internal fun f(name: String, size: Long = 10, hash: String = "a".repeat(64)) = LibraryFile(name, size, hash)

internal val SHERPA = listOf(f("encoder.int8.onnx"), f("decoder.int8.onnx"), f("joiner.int8.onnx"), f("tokens.txt"))

/**
 * murmur_remote::library's contract in miniature: bytes go to `part`; a cut-off keeps `part` and
 * the next call continues from its length; a hash mismatch or a cancel deletes it; `dest`
 * appears only verified; an intact `dest` is kept without a "request".
 */
internal class FakeTransport(private val bytes: Map<String, ByteArray>) : LibraryTransport {
    var cutAfter: Long? = null
    val requests = mutableListOf<Pair<String, Long>>()

    override fun list() = ListResult.Ok(emptyList())

    override fun download(modelId: String, file: LibraryFile, dest: File, part: File, onProgress: (Long) -> Unit, cancelled: () -> Boolean): LibraryFailure? {
        if (dest.isFile && dest.length() == file.size && sha(dest.readBytes()) == file.sha256) { onProgress(file.size); return null }
        val src = bytes[file.name] ?: return LibraryFailure("not_found", "not on the server")
        if (sha(src) != file.sha256 || src.size.toLong() != file.size) { part.delete(); return LibraryFailure("mismatch", "${file.name} differs") }
        part.parentFile?.mkdirs()
        val have = if (part.isFile && part.length() <= file.size) part.length() else 0L
        requests += file.name to have
        var at = have
        RandomAccessFile(part, "rw").use { out ->
            out.setLength(have); out.seek(have)
            while (at < file.size) {
                if (cancelled()) { out.close(); part.delete(); return LibraryFailure("cancelled", "cancelled") }
                val cut = cutAfter
                if (cut != null && at >= cut) { cutAfter = null; return LibraryFailure("network", "${file.name} stopped") }
                out.write(src, at.toInt(), 1); at++
                onProgress(at)
            }
        }
        if (sha(part.readBytes()) != file.sha256) { part.delete(); return LibraryFailure("mismatch", "fingerprint") }
        dest.parentFile?.mkdirs()
        check(part.renameTo(dest))
        return null
    }
}

/**
 * Hugging Face or a Murmur server through `murmur_remote::library`: what arrives goes to `part`, which outlives a
 * break and a stop but not a wrong end. The files are empty space of the right size.
 */
internal class Hub : LibraryTransport {
    /** Each file asked for, and what was here of it. */
    val asked = CopyOnWriteArrayList<Pair<String, Long>>()
    /** Runs once, before anything arrives. */
    @Volatile var first: () -> Unit = {}
    /** Runs once, when [upTo] of the file is here; what it returns ends the download. */
    @Volatile var then: (() -> LibraryFailure?)? = null
    @Volatile var upTo = 0.5
    /** Runs when a file has its name. */
    @Volatile var done: () -> Unit = {}
    /** A file here that has the right size and isn't the model's. */
    @Volatile var wrong: File? = null

    /** A Murmur server's library: every model of the shared list and the AI models, without what only the app knows of them. */
    @Volatile var library: () -> ListResult = {
        val speech = LibraryJson.parseList(Hub::class.java.classLoader!!.getResource("phone-models.json")!!.readText()) as ListResult.Ok
        val ai = ServerCatalog.ALL.filter { it.slot == Slot.LLM }.map { model(it.id, ModelKind.LLM, "gguf", it.pins, it.id, it.title) }
        ListResult.Ok(speech.models.map { it.copy(about = null, fit = null) } + ai)
    }

    override fun list(): ListResult = library()

    override fun download(modelId: String, file: LibraryFile, dest: File, part: File, onProgress: (Long) -> Unit, cancelled: () -> Boolean): LibraryFailure? {
        if (dest.length() == file.size && dest != wrong) { onProgress(file.size); return null }
        onProgress(part.length())
        if (cancelled()) return LibraryFailure("cancelled", "cancelled")
        asked += file.name to part.length()
        first(); first = {}
        fun reach(n: Long) { RandomAccessFile(part, "rw").use { it.setLength(n) }; onProgress(n) }
        reach(maxOf(part.length(), (file.size * upTo).toLong()))
        val end = then.also { then = null }?.invoke()
        if (end?.kind == "mismatch") part.delete()
        if (end != null) return end
        if (cancelled()) return LibraryFailure("cancelled", "cancelled")
        reach(file.size)
        check(part.renameTo(dest))
        if (dest == wrong) wrong = null
        done()
        return null
    }
}
