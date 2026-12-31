package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.format.DateFormat
import dev.murmur.EngineHolder
import dev.murmur.MurmurApp
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.HistoryPages
import dev.murmur.data.ModelPages
import dev.murmur.data.PhoneFallback
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.SetupChecklist
import dev.murmur.data.ShellPages
import dev.murmur.server.AppUpdates
import dev.murmur.server.ServerDownloads
import dev.murmur.service.MurmurService
import java.util.Date
import kotlin.concurrent.thread

/**
 * What Home says above its cards: the first problem of [problem]'s list, then the update line, which no lasting
 * problem may hide. Handed to [show]; checked again every [POLL_MS] while Home is in front.
 */
internal class HomeNotices(private val activity: Activity, private val ui: DevUi, private val show: (List<HomeTab.Notice>) -> Unit) {
    private val app get() = MurmurApp.of(activity)
    private val main = Handler(Looper.getMainLooper())
    private val poll = object : Runnable {
        override fun run() { if (!checking) check(); main.postDelayed(this, POLL_MS) }
    }

    /** Takes "Use this phone" back; null = it was not tapped since Home came up. */
    private var undo: (() -> Unit)? = null
    /** Since when the bubble is off (uptime): right after a start its service is still on its way. */
    private var offSince: Long? = null
    private var problem: HomeTab.Notice? = null

    /** The newest [check], and the last one that is over. */
    private var asked = 0
    private var answered = 0
    /** One is under way (tests wait for it). */
    val checking get() = asked != answered

    fun start() { stop(); poll.run() }

    /** The answer of a check under way is dropped. */
    fun stop() { main.removeCallbacks(poll); answered = ++asked; undo = null }

    /** A button started something that shows a moment later. */
    private fun soon() { main.removeCallbacks(poll); main.postDelayed(poll, SOON_MS) }

    /** The update line changed, or [problem]. */
    fun update() = show(listOfNotNull(problem, updateLine()))

    /** Looks for the first problem, not on the main thread: reading the settings decrypts the saved keys in the Keystore. */
    private fun check() {
        val mine = ++asked
        val now = SystemClock.uptimeMillis()
        offSince = if (app.bubbleStatus.value.running) null else offSince ?: now
        val off = offSince?.let { now - it >= POLL_MS } == true
        val back = undo
        thread(name = "home-notices") {
            val found = problem(back, off)
            main.post { if (mine == asked) { answered = mine; problem = found; update() } }
        }
    }

    private fun open(i: Intent) = activity.startActivity(i)

    /** The first of Home's problems, the ones that stop every dictation before the others. [back]: [undo]; [off]: the bubble is. */
    private fun problem(back: (() -> Unit)?, off: Boolean): HomeTab.Notice? {
        val d = app.dev.load()
        return damaged() ?: notReady(d) ?: noModel(d) ?: speechFailed(d) ?: notLoaded(d) ?: noLanguage() ?: cleanupFailed(d) ?: moved(back) ?: cloud() ?: hidden()
            ?: if (off) HomeTab.Notice(BUBBLE_OFF, button = "Turn on", onButton = { bubble(MurmurService.ACTION_SHOW) }) { SettingsActivity.open(activity, Page.BUBBLE) } else null
    }

    /** The app needs the phone engine and the server route (D123); tools/build-native.sh builds both. */
    private fun damaged(): HomeTab.Notice? {
        val whole = app.engine.libraryState() is NativeMurmurCore.LibraryState.Loaded && NativeMurmurCore.capabilities()?.let { it.local && it.remote } != false
        return if (whole) null else HomeTab.Notice(DAMAGED)
    }

    private fun notReady(d: DevSettings): HomeTab.Notice? {
        val missing = ShellPages.missing(SetupChecklist.rows(SetupEntry.state(activity))).map { it.item }
        // D225: the organization setup still misses its speech model.
        val org = !app.engine.phoneSpeechReady() && app.org.view()?.modelPending == true
        val go = if (missing.isNotEmpty()) SetupEntry.finishIntent(activity) else if (org) OrgSetupActivity.intent(activity) else return null
        val model = org || onPhone(d) && !app.engine.phoneSpeechReady()
        val text = (missing.map(CANT::getValue) + listOfNotNull(NO_MODEL.takeIf { model })).singleOrNull() ?: NOT_READY
        // Someone who has dictated had finished the setup once.
        val button = if (app.insights.load().days.isEmpty()) "Finish setup" else "Fix"
        return HomeTab.Notice(text, button = button, onButton = { open(go) }) { open(go) }
    }

    /** The place of the speech in the language that was chosen. */
    private fun onPhone(d: DevSettings) =
        Functions.engine(d, if (HebrewModels.isHebrew(app.settings.load().language)) Fn.HEBREW_SPEECH else Fn.SPEECH) == Engine.DEVICE

    private fun phoneModels() = open(EnginesActivity.intent(activity, Engine.DEVICE))

    /** "Getting the speech model: 42%" while one is on its way. */
    private fun downloading(onClick: () -> Unit): HomeTab.Notice? {
        val job = ServerDownloads.job?.takeIf { it.screen != ModelPages.Screen.LLM } ?: return null
        val percent = if (job.total > 0) ": ${job.done * 100 / job.total}%" else ""
        return HomeTab.Notice("Getting the speech model$percent", onClick = onClick)
    }

    /** [text] with "Get N MB" for a model that writes [code] (null: the one to begin with), or "Use <model>" when one is here. */
    private fun getModel(text: String, code: String?, onClick: () -> Unit): HomeTab.Notice {
        val button = code?.let { PhoneLanguages.installedFor(app, it) }?.let { "Use $it" }
            ?: GetModel.size(app, code).takeIf { it > 0 }?.let { "Get ${ModelPages.size(it)}" }
        return HomeTab.Notice(text, button = button, onButton = { GetModel.start(ui, code) { soon() } }, onClick = onClick)
    }

    private fun noModel(d: DevSettings): HomeTab.Notice? {
        if (!onPhone(d) || app.engine.phoneSpeechReady()) return null
        return downloading(::phoneModels) ?: getModel(NO_MODEL, PhoneLanguages.missing(app), ::phoneModels)
    }

    private fun speechFailed(d: DevSettings): HomeTab.Notice? {
        // Moved to another place since: its failure says nothing about that one.
        val f = app.failures.speech.value?.takeIf { Functions.engine(d, it.fn) == it.engine } ?: return null
        val unreachable = "can't be reached" in f.reason
        val text = if (unreachable && f.engine == Engine.SERVER) NO_SERVER else f.reason
        val page = if (unreachable && f.engine != Engine.OPENROUTER) EnginesActivity.intent(activity, f.engine) else FunctionsPage.intent(activity, f.fn)
        val button = if (PhoneFallback.offered(app)) "Use this phone" else null
        return HomeTab.Notice(text, button = button, onButton = {
            // Null for a second tap, before the notice is another one.
            PhoneFallback.use(app)?.let { undo = it; ui.announce(MOVED) }
            check()
        }) { open(page) }
    }

    private fun moved(back: (() -> Unit)?): HomeTab.Notice? =
        back?.let { HomeTab.Notice(MOVED, button = "Undo", undo = true, onButton = { it(); undo = null; check() }) }

    private fun notLoaded(d: DevSettings): HomeTab.Notice? {
        val s = app.engine.state.value
        val failed = s is EngineHolder.State.Failed || (s as? EngineHolder.State.Ready)?.clientNote != null
        return if (failed && onPhone(d)) HomeTab.Notice(NOT_LOADED, onClick = ::phoneModels) else null
    }

    private fun noLanguage(): HomeTab.Notice? {
        val code = PhoneLanguages.missing(app) ?: return null
        val page = { SettingsActivity.open(activity, Page.LANGUAGE) }
        return downloading(page) ?: getModel("${HistoryPages.languageName(code)} needs a speech model.", code, page)
    }

    private fun cleanupFailed(d: DevSettings): HomeTab.Notice? {
        val f = app.failures.cleanup.value?.takeIf { Functions.engine(d, it.fn) == it.engine } ?: return null
        return HomeTab.Notice("AI cleanup didn't work. ${f.reason}") { open(FunctionsPage.intent(activity, Fn.CLEANUP)) }
    }

    private fun cloud(): HomeTab.Notice? = app.dev.cloudNotice?.ifBlank { null }?.let { text ->
        HomeTab.Notice(text, button = "Dismiss", onButton = { app.dev.cloudNotice = null; check() }) { open(EnginesActivity.intent(activity, Engine.OPENROUTER)) }
    }

    private fun hidden(): HomeTab.Notice? {
        val until = app.bubbleStatus.value.snoozedUntilMs?.takeIf { it > System.currentTimeMillis() } ?: return null
        val at = DateFormat.getTimeFormat(activity).format(Date(until))
        return HomeTab.Notice("The bubble is hidden until $at.", button = "Show now", onButton = { bubble(MurmurService.ACTION_UNSNOOZE) }) { SettingsActivity.open(activity, Page.BUBBLE) }
    }

    private fun bubble(action: String) {
        val i = Intent(activity, MurmurService::class.java).setAction(action)
        runCatching { if (action == MurmurService.ACTION_SHOW) activity.startForegroundService(i) else activity.startService(i) }
        soon()
    }

    private fun updateLine(): HomeTab.Notice? {
        val v = app.updates.view
        if (v == AppUpdates.View.None) return null
        val notes = (v as? AppUpdates.View.Available)?.offer?.takeIf { it.notes.isNotEmpty() }
        return HomeTab.Notice(v.text, v.lead, v.button, { app.updates.press() }, onClick = notes?.let { o ->
            { ui.confirm("Murmur ${o.version}", o.notes.joinToString("\n\n"), AppUpdates.UPDATE, onYes = { app.updates.update() }) }
        })
    }

    companion object {
        const val DAMAGED = "Murmur is damaged. Install it again."
        const val NOT_READY = "Dictation isn't ready."
        /** What a missing permission stops. */
        val CANT = mapOf(
            SetupChecklist.Item.MIC to "Murmur can't use the microphone.",
            SetupChecklist.Item.OVERLAY to "Murmur can't show its bubble.",
            SetupChecklist.Item.ACCESSIBILITY to "Murmur can't type into other apps.",
        )
        const val NO_MODEL = "Dictation needs a speech model."
        const val NO_SERVER = "Can't reach the Murmur server."
        const val NOT_LOADED = "The speech model on this phone didn't load."
        const val MOVED = "Speech now runs on this phone."
        const val BUBBLE_OFF = "The bubble is off."
        private const val POLL_MS = 2_000L
        private const val SOON_MS = 300L
    }
}
