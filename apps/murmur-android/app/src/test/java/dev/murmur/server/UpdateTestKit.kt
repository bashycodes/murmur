package dev.murmur.server

import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.ConnectivityManager
import android.net.NetworkInfo
import dev.murmur.MurmurApp
import org.json.JSONArray
import org.json.JSONObject
import org.robolectric.Shadows.shadowOf
import org.robolectric.shadows.ShadowNetworkInfo
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.OutputStream

/**
 * murmur-ffi's update natives in miniature, with a server behind them (the real ones:
 * crates/murmur-ffi/tests/updates.rs and jni_library.rs, same JSON).
 */
internal class FakeUpdateCalls : AppUpdates.Calls {
    var version: String? = "9.7.0"
    var notes = listOf("Android updates itself through your Murmur server.", "Search finds dictations from before a restart.")
    var apk = "an apk of 9.7.0".toByteArray()
    var size: Long? = null
    /** What the server does to a request: null = it answers. */
    var error: Pair<String, String>? = null
    var refused: String? = null
    /** Runs while the file downloads. */
    var during: (ServerLibraryNative.Listener) -> Unit = {}
    /** What stands on the phone by the time it is copied. */
    var onDisk: ByteArray? = null
    /** Why the copy can't be written, in the system's words. */
    var copyFails: String? = null

    /** The server's answers; `update.json` in short. */
    var kept: JSONObject? = null
    val asked = ArrayList<String>()
    var downloads = 0

    private fun fail(kind: String, message: String) = JSONObject().put("ok", false).put("error", kind).put("message", message)

    override fun check(server: String, cache: String, current: String, fetch: Boolean): String {
        val r = JSONObject().put("ok", true)
        if (!File(cache).isFile) kept = null
        if (fetch) {
            asked += server
            error?.let { (k, m) -> fail(k, m).run { put("update", kept); return toString() } }
            refused?.let { kept = null; return r.put("refused", it).toString() }
            kept = version?.let { v ->
                val file = JSONObject().put("name", "murmur-android-$v-debug.apk").put("size", size ?: apk.size.toLong()).put("sha256", sha(apk))
                JSONObject().put("version", v).put("notes", JSONArray(notes)).put("file", file)
            }
            File(cache).apply { parentFile!!.mkdirs(); writeText("the server's last answer") }
        }
        return r.put("update", kept).toString()
    }

    override fun download(server: String, file: String, dest: String, part: String, listener: ServerLibraryNative.Listener): String {
        val ok = JSONObject().put("ok", true).toString()
        if (File(dest).isFile) return ok
        downloads++
        File(part).writeBytes(apk.copyOf(apk.size / 2))
        during(listener)
        if (listener.isCancelled()) return fail("cancelled", "cancelled").toString()
        error?.let { (k, m) -> return fail(k, m).toString() }
        File(part).delete()
        File(dest).writeBytes(apk)
        listener.onProgress(apk.size.toLong())
        return ok
    }

    override fun copy(file: String, src: String, to: OutputStream): String {
        copyFails?.let { return fail("io", "The update couldn't be saved.").put("detail", it).toString() }
        val b = onDisk ?: File(src).readBytes()
        to.write(b)
        return if (sha(b) == JSONObject(file).getString("sha256")) JSONObject().put("ok", true).toString() else fail("mismatch", CHANGED).toString()
    }

    companion object { const val CHANGED = "The file isn't the one that was signed." }
}

/** Android's installer: what it holds, and [answer] for the person. */
internal class FakeInstaller : AppUpdates.Installer {
    val sessions = LinkedHashMap<Int, ByteArray>()
    val committed = ArrayList<Int>()
    var onFill: () -> Unit = {}
    private var next = 1
    private var status: (Int, Intent?, String?) -> Unit = { _, _, _ -> error("nothing committed") }

    override fun fill(size: Long, write: (OutputStream) -> Unit): Int {
        onFill()
        val out = ByteArrayOutputStream().also(write)
        return next++.also { sessions[it] = out.toByteArray() }
    }

    override fun commit(session: Int, onStatus: (Int, Intent?, String?) -> Unit) {
        check(session in sessions)
        committed += session
        status = onStatus
    }

    override fun abandon(session: Int) { sessions.remove(session) }
    override fun abandonAll() = sessions.clear()

    fun answer(s: Int, prompt: Intent? = null) = status(s, prompt, null)
    fun prompt() = answer(PackageInstaller.STATUS_PENDING_USER_ACTION, Intent(PROMPT))

    companion object { const val PROMPT = "android.content.pm.action.CONFIRM_INSTALL" }
}

/** The network in use: mobile data ([on]) or Wi-Fi. */
internal fun mobileData(app: MurmurApp, on: Boolean) = shadowOf(app.getSystemService(ConnectivityManager::class.java)).setActiveNetworkInfo(
    ShadowNetworkInfo.newInstance(NetworkInfo.DetailedState.CONNECTED, if (on) ConnectivityManager.TYPE_MOBILE else ConnectivityManager.TYPE_WIFI, 0, true, NetworkInfo.State.CONNECTED),
)
