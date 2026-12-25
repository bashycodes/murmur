package dev.murmur.server

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.os.Handler
import android.os.Looper
import dev.murmur.MurmurApp
import dev.murmur.core.BlockingCalls
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.AppVersion
import org.json.JSONObject
import java.io.File
import java.io.OutputStream
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * App updates from the Murmur server (D233). [opened] looks for a newer version, at most once a
 * day; [update] downloads it and hands it to Android, which asks the person. What is offered comes
 * from a manifest signed with our key, and murmur-ffi's `updates_api` checks it, the download and
 * the bytes Android gets; nothing here decides about trust. Everything runs on the main thread,
 * except what [work] is given.
 */
internal class AppUpdates(
    private val app: MurmurApp,
    private val calls: Calls = NativeCalls,
    private val installer: Installer = AndroidInstaller(app),
    private val work: (() -> Unit) -> Unit = { thread(name = "app-update") { it() } },
    private val now: () -> Long = System::currentTimeMillis,
) {
    /** A signed release that is newer than this app and has a file for it. */
    data class Offer(val version: String, val notes: List<String>, val file: LibraryFile)

    /** The Home notice: a bold [lead], one line of [text] and one button. */
    sealed class View(val lead: String, val text: String, val button: String?) {
        data object None : View("", "", null)
        data class Available(val offer: Offer) : View(
            "Update available.",
            "Murmur ${offer.version}" + (offer.notes.firstOrNull()?.let { ": ${short(it)}" } ?: ""),
            UPDATE,
        )
        /** Android's "install unknown apps" stayed off for Murmur. */
        data class NotAllowed(val offer: Offer) : View("Update needs your OK.", "Tap Update and turn on \"Allow from this source\".", UPDATE)
        data class Downloading(val offer: Offer, val percent: Long) : View("Downloading update.", "Murmur ${offer.version}, $percent%", CANCEL)
        data class Waiting(val offer: Offer, val until: String) : View("Update is ready.", until, CANCEL)
        data class Installing(val offer: Offer) : View("Installing update.", "Say yes to Android, then open Murmur again.", CANCEL)
        /** Android's question was left without an answer: the button brings it back. */
        data class Unanswered(val offer: Offer) : View("Update is ready.", "Android still needs your yes.", UPDATE)
        data class Failed(val offer: Offer, val why: String) : View("Update failed.", why, TRY_AGAIN)

        /** A tap on Update is being worked on. */
        val running get() = this is Downloading || this is Waiting || this is Installing || this is Unanswered
    }

    /** The app's Home screen, while it is in front. */
    interface Screen {
        fun updateChanged(v: View)
        /** Open Android's "install unknown apps" page for Murmur; then [answered] and [opened]. */
        fun askToInstall()
        fun askMobileData(bytes: Long, yes: () -> Unit)
        fun startActivity(intent: Intent)
    }

    /** murmur-ffi's `updates_api`: JSON in, JSON out, blocking. */
    interface Calls {
        fun check(server: String, cache: String, current: String, fetch: Boolean): String
        fun download(server: String, file: String, dest: String, part: String, listener: ServerLibraryNative.Listener): String
        fun copy(file: String, src: String, to: OutputStream): String
    }

    /** Android's installer. */
    interface Installer {
        /** A new session with what [write] puts in it. If that throws, no session is left. Blocking. */
        fun fill(size: Long, write: (OutputStream) -> Unit): Int
        /** [onStatus] gets a `PackageInstaller.STATUS_*` and, when the person must be asked, Android's prompt. */
        fun commit(session: Int, onStatus: (status: Int, prompt: Intent?, message: String?) -> Unit)
        fun abandon(session: Int)
        /** Whatever an earlier run of the app left. */
        fun abandonAll()
    }

    /** One line to show as it is. */
    private class Refused(message: String) : Exception(message)

    var view: View = View.None
        private set(v) {
            if (v == field) return
            field = v
            screen?.updateChanged(v)
        }

    private var offer: Offer? = null
    private var screen: Screen? = null
    private val main = Handler(Looper.getMainLooper())
    private val dir = File(app.filesDir, "update")
    private var triedAt = 0L
    private var answered = false
    /** The last tap on Update: true = the person took it back. */
    private var stop = AtomicBoolean()
    private var session: Int? = null
    private var ticks = 0
    /** Android's question was opened; for how many ticks Home has been in front since. */
    private var asked = false
    private var front = 0
    private var startedAt = 0L
    private val ticker = Runnable(::tick)

    private fun apk(o: Offer) = File(dir, "${o.file.sha256}.apk")
    private fun part(o: Offer) = File(dir, "${o.file.sha256}.part")
    private fun allowed() = app.packageManager.canRequestPackageInstalls()
    /** Mobile data or a limited Wi-Fi. With no network at all Android says "metered" as well. */
    private fun metered() = app.getSystemService(ConnectivityManager::class.java).run { activeNetwork != null && isActiveNetworkMetered }

    // ---- looking ----

    /** Home came to the front. */
    fun opened(s: Screen) {
        screen = s
        if (view.running) return tick()
        val goOn = answered
        answered = false
        val d = app.dev.load()
        if (!d.serverConfigured) return found(null)
        val server = d.toServerConfigJson().toString()
        val from = "${d.host}:${d.port}"
        if (from != app.dev.updateServer) {
            // Another server's offer and answers say nothing about this one's.
            app.dev.updateServer = from
            app.dev.updateCheckedAt = 0
            triedAt = 0
            File(dir, CACHE).delete()
            found(null)
        }
        // A server that gave no answer is asked again within the hour: the phone may be away from it.
        val ask = !goOn && now() - app.dev.updateCheckedAt !in 0 until DAY && now() - triedAt !in 0 until DAY / 24
        if (ask) triedAt = now()
        work {
            val kept = look(server, fetch = false).first
            main.post {
                found(kept)
                if (goOn && kept != null && !view.running) { if (allowed()) update() else view = View.NotAllowed(kept) }
            }
            if (ask) {
                val (latest, heard) = look(server, fetch = true)
                main.post {
                    if (from != app.dev.updateServer) return@post
                    if (heard) app.dev.updateCheckedAt = now()
                    found(latest)
                }
            }
        }
    }

    fun closed(s: Screen) { if (screen === s) { screen = null; front = 0 } }

    /** The person is back from [Screen.askToInstall]: [opened], which follows, goes on. */
    fun answered() { answered = true }

    /** What is on offer, and whether the server said so just now. */
    private fun look(server: String, fetch: Boolean): Pair<Offer?, Boolean> {
        val r = JSONObject(calls.check(server, File(dir, CACHE).path, AppVersion.current.version, fetch))
        if (r.has("refused")) log("refused: ${r.getString("refused")}")
        if (!r.getBoolean("ok")) log("check: ${r.optString("detail", r.optString("message"))}")
        val o = r.optJSONObject("update")?.let { u ->
            val f = u.getJSONObject("file")
            val notes = u.getJSONArray("notes")
            Offer(u.getString("version"), List(notes.length(), notes::getString), LibraryFile(f.getString("name"), f.getLong("size"), f.getString("sha256")))
        }
        return o to (r.getBoolean("ok") || r.optString("error") == "auth")
    }

    private fun found(o: Offer?) {
        if (view.running) return
        val v = view
        val same = o != null && o == offer
        offer = o
        view = when {
            o == null -> View.None
            same && (v is View.Failed || v is View.NotAllowed && !allowed()) -> v
            else -> View.Available(o)
        }
        // Nothing is kept of a version that is installed or gone, and no download longer than a day.
        if (!dir.exists()) return
        installer.abandonAll()
        for (f in dir.listFiles().orEmpty()) {
            val keep = f.name == CACHE || o != null && (f == apk(o) || f == part(o)) && fresh(f)
            if (!keep) f.delete()
        }
    }

    /**
     * [found]'s clean-up for somebody who never opens Home: at app start what is older than a day,
     * and [all] once Android has replaced the app. Sessions go by themselves: Android drops old ones.
     */
    fun sweep(all: Boolean = false) = work {
        for (f in dir.listFiles().orEmpty()) if (f.name != CACHE && (all || !fresh(f))) f.delete()
    }

    private fun fresh(f: File) = now() - f.lastModified() < DAY

    // ---- one tap ----

    /** The notice's button. */
    fun press() {
        val v = view
        when {
            v is View.Unanswered -> { drop(); view = View.Available(v.offer); update() }
            !v.running -> update()
            // The second half of a double tap: Cancel is now where Update was.
            now() - startedAt !in 0 until 500 -> cancel()
        }
    }

    fun update() {
        val o = offer ?: return
        val s = screen ?: return
        if (view.running) return
        if (!allowed()) return s.askToInstall()
        val left = o.file.size - maxOf(apk(o).length(), part(o).length())
        if (left > 0 && metered()) s.askMobileData(left) { if (offer == o && !view.running) download(o, meteredToo = true) }
        else download(o, meteredToo = false)
    }

    private fun cancel() {
        val o = offer ?: return
        stop.set(true)
        // Its thread ends first: it still writes the file.
        if (view is View.Downloading) return
        drop()
        view = View.Available(o)
    }

    private fun download(o: Offer, meteredToo: Boolean) {
        val back = AtomicBoolean().also { stop = it }
        startedAt = now()
        // The network became a metered one, and nobody has said yes to that.
        var ask = false
        val server = app.dev.load().toServerConfigJson().toString()
        view = View.Downloading(o, 0)
        val listener = object : ServerLibraryNative.Listener {
            override fun onProgress(bytesOnDisk: Long) {
                if (!meteredToo && bytesOnDisk < o.file.size && metered()) ask = true
                main.post { if (view is View.Downloading && !back.get()) view = View.Downloading(o, bytesOnDisk * 100 / o.file.size.coerceAtLeast(1)) }
            }
            override fun isCancelled() = back.get() || ask
        }
        work {
            dir.mkdirs()
            // The download, and Android's own copy of it.
            val room = dir.usableSpace >= 2 * o.file.size - maxOf(apk(o).length(), part(o).length())
            val r = if (room) JSONObject(calls.download(server, o.file.toJson(), apk(o).path, part(o).path, listener)) else null
            val bad = if (r == null) NO_SPACE else if (r.getBoolean("ok")) null else r.getString("message")
            val kind = r?.optString("error")
            if (bad != null && !back.get()) log("download: $kind: ${r?.optString("detail", bad) ?: bad}")
            // Another file, or none: the server may have another release by now.
            val other = if (kind == "not_found" || kind == "mismatch") look(server, fetch = true).first else null
            main.post {
                when {
                    back.get() -> view = View.Available(o)
                    bad == null -> install(o)
                    // What is here stays; a yes goes on with it.
                    ask || kind == "network" && !meteredToo && metered() -> { view = View.Available(o); update() }
                    else -> { view = View.Failed(o, bad); if (other != null && other != o) found(other) }
                }
            }
        }
    }

    // ---- Android's part ----

    /** What Android would cut off: it stops the app to replace it. */
    private fun busy(): String? = when {
        app.dictationBusy.value || app.retrying.value.isNotEmpty() -> "Installs after your dictation."
        app.calls.state.value.busy -> "Installs after the call is transcribed."
        ServerDownloads.job != null || app.importingModel || app.backupRunning || app.org.busy -> "Installs when the current task is done."
        else -> null
    }

    private fun install(o: Offer) {
        if (mustWait(o)) return
        val back = stop
        view = View.Installing(o)
        work {
            val filled = runCatching {
                installer.fill(o.file.size) { out ->
                    val r = JSONObject(calls.copy(o.file.toJson(), apk(o).path, out))
                    if (r.optString("error") == "mismatch") { apk(o).delete(); throw Refused(r.getString("message")) }
                    check(r.getBoolean("ok")) { r.optString("detail") }
                }
            }
            main.post {
                val id = filled.getOrNull()
                when {
                    // The file is as signed, unless it was refused: the next try needs no download.
                    id == null -> if (!back.get()) failed(o, filled.exceptionOrNull())
                    back.get() -> installer.abandon(id)
                    else -> hand(o, id)
                }
            }
        }
    }

    /** True = not now; [tick] tries again. */
    private fun mustWait(o: Offer): Boolean {
        val busy = busy()
        if (busy == null && screen != null) return false
        view = View.Waiting(o, busy ?: "Installs when Murmur is open.")
        later()
        return true
    }

    private fun hand(o: Offer, id: Int) {
        if (mustWait(o)) return installer.abandon(id)
        session = id
        ticks = 0; front = 0; asked = false
        later()
        runCatching {
            installer.commit(id) { status, prompt, message -> if (session == id) answer(o, status, prompt, message) }
        }.onFailure { drop(); failed(o, it) }
    }

    private fun answer(o: Offer, status: Int, prompt: Intent?, message: String?) {
        // Success isn't seen here: Android has stopped the app by then.
        if (status == PackageInstaller.STATUS_SUCCESS) return
        if (status == PackageInstaller.STATUS_PENDING_USER_ACTION && prompt != null) {
            val s = screen
            if (s == null) { drop(); mustWait(o) } else runCatching { s.startActivity(prompt); asked = true }.onFailure { drop(); failed(o, it) }
            return
        }
        drop()
        log("install: $status $message")
        when (status) {
            // The person said no.
            PackageInstaller.STATUS_FAILURE_ABORTED -> view = View.Available(o)
            PackageInstaller.STATUS_FAILURE_STORAGE -> view = View.Failed(o, NO_SPACE)
            PackageInstaller.STATUS_FAILURE_CONFLICT -> view = View.Failed(o, "This Murmur has another signing key, so it can't update here.")
            else -> failed(o, null)
        }
    }

    private fun failed(o: Offer, e: Throwable?) {
        if (e != null && e !is Refused) log("install: ${e.javaClass.simpleName}: ${e.message}")
        view = View.Failed(o, (e as? Refused)?.message ?: "Android didn't take it.")
    }

    private fun drop() {
        session?.let(installer::abandon)
        session = null
    }

    private fun later() { main.removeCallbacks(ticker); main.postDelayed(ticker, 1_000) }

    /**
     * Install once nothing is in the way; take the prompt back when a dictation starts under it, or
     * after ten minutes. Home in front of it means that it is gone unanswered (Murmur was opened from
     * its icon) or was just answered with yes, so the session stays: only a new tap ends it.
     */
    private fun tick() {
        val o = offer ?: return
        when (view) {
            // With Home closed, [opened] goes on.
            is View.Waiting -> if (screen != null) install(o)
            is View.Installing, is View.Unanswered -> if (session != null) when {
                busy() != null -> { drop(); mustWait(o) }
                ++ticks > 600 -> { drop(); view = View.Available(o) }
                else -> {
                    if (asked && screen != null && ++front >= 5) view = View.Unanswered(o)
                    later()
                }
            }
            else -> Unit
        }
    }

    private fun log(message: String) = app.debugLog.event("app_update", message)

    companion object {
        private const val DAY = 86_400_000L
        private const val CACHE = "update.json"
        const val UPDATE = "Update"
        const val CANCEL = "Cancel"
        const val TRY_AGAIN = "Try again"
        private const val NO_SPACE = "There isn't enough space on this phone."

        /** One line's worth; a tap on the notice shows all of it. */
        private fun short(note: String) = if (note.length <= 60) note else note.take(60).substringBeforeLast(' ') + "…"
    }
}

/** JNI_CONTRACT.md "App updates": in libmurmur_ffi.so with cargo feature `library`. The key is built in there. */
internal object AppUpdateNative {
    @JvmStatic external fun nativeCheck(server: String, cache: String, current: String, fetch: Boolean): String
    @JvmStatic external fun nativeDownload(server: String, file: String, dest: String, part: String, listener: Any?): String
    @JvmStatic external fun nativeCopy(file: String, src: String, to: OutputStream): String
}

internal object NativeCalls : AppUpdates.Calls {
    override fun check(server: String, cache: String, current: String, fetch: Boolean): String {
        BlockingCalls.check("nativeCheck")
        if (NativeMurmurCore.loadLibrary() !is NativeMurmurCore.LibraryState.Loaded) return NOTHING
        return try { AppUpdateNative.nativeCheck(server, cache, current, fetch) } catch (_: UnsatisfiedLinkError) { NOTHING }
    }

    override fun download(server: String, file: String, dest: String, part: String, listener: ServerLibraryNative.Listener) =
        AppUpdateNative.nativeDownload(server, file, dest, part, listener)

    override fun copy(file: String, src: String, to: OutputStream) = AppUpdateNative.nativeCopy(file, src, to)

    /** Home says already that the library is missing or old. */
    private const val NOTHING = """{"ok":true}"""
}

/**
 * A `PackageInstaller` session, not an APK handed over as a `content://` link: Android keeps its own
 * copy from the moment the bytes are checked, so nothing can change between the check and the install.
 */
internal class AndroidInstaller(private val app: Context) : AppUpdates.Installer {
    private val installer get() = app.packageManager.packageInstaller
    private var receiver: BroadcastReceiver? = null

    override fun fill(size: Long, write: (OutputStream) -> Unit): Int {
        val p = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        p.setAppPackageName(app.packageName)
        p.setSize(size)
        p.setInstallReason(PackageManager.INSTALL_REASON_USER)
        p.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
        val id = installer.createSession(p)
        try {
            installer.openSession(id).use { s -> s.openWrite("murmur.apk", 0, size).use { write(it); s.fsync(it) } }
        } catch (e: Exception) {
            abandon(id)
            throw e
        }
        return id
    }

    override fun commit(session: Int, onStatus: (Int, Intent?, String?) -> Unit) {
        forget()
        receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) = onStatus(
                i.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE),
                i.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java),
                i.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE),
            )
        }.also { app.registerReceiver(it, IntentFilter(ACTION), Context.RECEIVER_NOT_EXPORTED) }
        // Mutable: Android adds the status to it.
        val to = PendingIntent.getBroadcast(app, session, Intent(ACTION).setPackage(app.packageName), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE)
        installer.openSession(session).use { it.commit(to.intentSender) }
    }

    override fun abandon(session: Int) {
        forget()
        // It may be gone or installed already.
        runCatching { installer.abandonSession(session) }
    }

    override fun abandonAll() = installer.mySessions.forEach { abandon(it.sessionId) }

    private fun forget() { receiver?.let(app::unregisterReceiver); receiver = null }

    private companion object { const val ACTION = "dev.murmur.APP_UPDATE_STATUS" }
}
