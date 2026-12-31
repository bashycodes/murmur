package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CloudPage
import dev.murmur.data.CloudText
import dev.murmur.data.DevSettings
import dev.murmur.data.EngineStatus
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.LanguageDefault
import dev.murmur.data.ModelPages
import dev.murmur.data.OpenRouter
import dev.murmur.data.PhoneFallback
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.Prose
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages.Page
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages
import dev.murmur.service.ReadAloud
import dev.murmur.ui.settings.ServerCheck

/**
 * One job's page ([fn]): where it runs, then its own options ([dev.murmur.ui.settings.FunctionPageHost] adds AI
 * cleanup's and Read aloud's below). Without [fn], the list of jobs with their places.
 * A tap on a place that is ready moves this job there at once ([Functions.set]; OpenRouter's consent first); on one
 * that isn't, it opens that place's page, and the job moves when that worked. D200: a pick never moves another job; a
 * line offers it. Opening the page changes nothing.
 */
internal class FunctionsPage(
    private val activity: Activity,
    private val ui: DevUi,
    /** SettingsActivity.applyNow: writes [Settings] and runs its effects (the AI model loads or unloads). */
    private val update: (Settings.() -> Settings) -> Unit,
    /** null: the list; else this function's page. */
    private val fn: Fn? = null,
    /** The page was drawn again: the job moved, or something was saved elsewhere. */
    private val onChange: () -> Unit = {},
) {
    private val app get() = MurmurApp.of(activity)
    private val check = ServerCheck(activity) { refresh() }
    private lateinit var box: LinearLayout
    /** What the page shows now; [refresh] rebuilds it only when it changes (keeps TalkBack focus and typed text). */
    private var shown: String? = null
    /** The place this job left on this page: jobs still there can follow. */
    private var cameFrom: Engine? = null
    /** What just happened, and how to take it back; until the page is left or the job moves again. */
    private var undo: Pair<String, () -> Unit>? = null
    /** A model's download, said in place: the page isn't drawn again for each step. */
    private var progress: TextView? = null

    private class Row(val f: Fn, val engine: Engine, val opts: List<Pair<Engine, String?>>)

    fun render(col: LinearLayout) = with(ui) {
        if (fn == null) col.note(INTRO)
        box = LinearLayout(ctx).apply { orientation = LinearLayout.VERTICAL }.also(col::addView)
        refresh()
        if (fn != null) check.checkServer()
    }

    fun refresh() {
        val d = app.dev.load()
        val s = app.settings.load()
        val setup = app.functionsSetup(s)
        val rows = (Fn.entries - Fn.CALLS).map { f -> Row(f, Functions.engine(d, f) ?: Engine.OFF, Functions.offered(f).map { it to Functions.needs(d, setup, f, it) }) }
        val key = rows.joinToString("|") { "${it.f}${it.engine}${it.opts}" } + d.functions + d.openRouterConsent + s.readAloudMurmurVoice +
            CloudPage.keyElsewhere(d, setup.ownAiKey) + d.cloud.stt.model + d.cloud.cleanup.model + d.cloud.customCleanup.model +
            places(d) + cameFrom + undo?.first + fn?.let { failure(d) } + PhoneFallback.offered(app) + hebrewInUse(s) + (downloading() != null) + speechModel()
        downloading()?.let { progress?.text = it }
        if (key == shown) return
        shown = key
        progress = null
        box.removeAllViews()
        if (fn != null) box.detail(rows.first { it.f == fn }, rows, d, s, setup)
        else with(ui) {
            box.card { for (r in rows) valueRow(ICONS.getValue(r.f), r.f.title, value(r)) { open(r.f) } }
        }
        onChange()
    }

    private fun redraw() { shown = null; refresh() }

    private fun open(f: Fn) = activity.startActivity(intent(activity, f))

    /** The list's trailing value: the place, "Set up" when it (or every place, while Off) can't run, else "Off". */
    private fun value(r: Row): String = when {
        r.engine != Engine.OFF -> if (r.opts.any { it.first == r.engine && it.second != null }) SET_UP else r.engine.label
        r.opts.none { it.second == null } -> SET_UP
        else -> Engine.OFF.label
    }

    /** The places with something to change on their page: This phone always, the others once they are set up. */
    private fun places(d: DevSettings): List<Engine> =
        listOf(Engine.DEVICE) + Engine.entries.filter { EngineStatus.setUp(d, it, app.cloudKeys.has(OpenRouter.ID)) }

    private fun LinearLayout.detail(r: Row, rows: List<Row>, d: DevSettings, s: Settings, setup: Functions.Setup) = with(ui) {
        val f = r.f
        val e = r.engine
        failure(d)?.let { why ->
            callout(why).accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            if (f == Fn.SPEECH && PhoneFallback.offered(app)) action("Use this phone", DevUi.Style.PRIMARY) { usePhone() }
        }
        sectionLabel(RUNS_ON)
        card {
            // AI cleanup can be off; for another job it only shows while it is what is stored.
            val choices = r.opts + listOfNotNull((Engine.OFF to null).takeIf { f == Fn.CLEANUP || e == Engine.OFF })
            val gears = places(d)
            choiceRows(choices.map { (o, needs) -> DevUi.Choice(o, o.label, needs.orEmpty()) }, e, trailing = { o ->
                if (o in gears) iconButton(R.drawable.ic_lw_settings, "${o.label} settings") { EnginesActivity.open(activity, o) } else null
            }) { }
            // The radio stays where the job is until it has moved.
            choices.forEachIndexed { i, (o, _) -> getChildAt(i).setOnClickListener { tap(f, o, d, setup) } }
            // D178: on OpenRouter without this function's own OK (a restore, an upgrade): ask it here.
            if (e == Engine.OPENROUTER && f !in d.openRouterConsent) {
                navRow(R.drawable.ic_dev_cloud, GIVE_OK, Functions.needsConsent(f)) { move(listOf(f), Engine.OPENROUTER) }
            }
            // The pick is kept, but nothing runs there with another server's key (D121).
            if (e == Engine.OWN_AI) CloudPage.keyElsewhere(d, setup.ownAiKey)?.let {
                navRow(R.drawable.ic_set_sparkle, OWN_AI_KEY, it) { EnginesActivity.open(activity, Engine.OWN_AI) }
            }
            undo?.let { (text, back) -> actionLine(text, "Undo" to { undo = null; back(); redraw() }) }
            cameFrom?.let { from ->
                val more = Functions.stillOn(d, setup, f, from, e, hebrewInUse(s))
                if (more.isNotEmpty()) {
                    val one = more.size == 1
                    actionLine("${Prose.list(more.map { it.title })} still run${if (one) "s" else ""} on ${from.label}.",
                        (if (one) "Move it too" else "Move them too") to { move(more, e, named = true) })
                }
            }
            if (f == Fn.SPEECH) speechModel()?.let { (text, button) ->
                val now = downloading()
                if (button != null && now == null) actionLine(text, button to { GetModel.start(ui, PhoneLanguages.missing(app)) { redraw() } })
                else progress = note(now ?: text).apply { setPadding(dp(20), dp(12), dp(20), dp(12)) }
            }
        }
        val opts = card { options(f, e, rows, d, s) }
        if (opts.childCount == 0) removeView(opts)
    }

    /** Why this job doesn't work where it runs, in one sentence; null = nothing known. */
    private fun failure(d: DevSettings): String? {
        val f = if (fn == Fn.CLEANUP) app.failures.cleanup.value else app.failures.speech.value
        // Hebrew speech that goes along with Speech to text has no row of its own.
        val here = f != null && Functions.engine(d, f.fn) == f.engine &&
            (f.fn == fn || f.fn == Fn.HEBREW_SPEECH && fn == Fn.SPEECH && f.engine == Functions.engine(d, Fn.SPEECH))
        if (here) return f!!.reason
        val e = fn?.let { Functions.engine(d, it) } ?: return null
        return check.engineErrors(d)[e]?.let { EngineStatus.sentence(e, it) }
    }

    /** "French needs a speech model." with what its button says: only for a language the person chose. */
    private fun speechModel(): Pair<String, String?>? {
        val code = PhoneLanguages.missing(app) ?: return null
        val here = PhoneLanguages.installedFor(app, code)
        val bytes = if (here == null) GetModel.size(app, code) else 0
        return "${LanguageDefault.name(code)} needs a speech model." to (here?.let { "Use $it" } ?: if (bytes > 0) "Get ${ModelPages.size(bytes)}" else null)
    }

    private fun downloading(): String? = ServerDownloads.job?.let { ServerModelPages.progress(it.title, it.done, it.total) }

    /** Hebrew has a use here: a keyboard, the chosen language or a model of its own. */
    private fun hebrewInUse(s: Settings): Boolean {
        val chosen = if (s.language == Settings.LANGUAGE_UNSET) java.util.Locale.getDefault().language else s.language
        return (app.keyboardLanguages() + chosen).any(HebrewModels::isHebrew) || app.engine.hebrewModel() != null
    }

    private fun usePhone() {
        val f = app.failures.speech.value?.fn ?: return
        val back = PhoneFallback.use(app) ?: return
        cameFrom = null
        undo = "${if (f == Fn.SPEECH) "Speech" else f.title} now runs on this phone." to back
        redraw()
    }

    /** The job's own rows for its place. */
    private fun LinearLayout.options(f: Fn, e: Engine, rows: List<Row>, d: DevSettings, s: Settings) = with(ui) {
        fun model(id: String, onClick: () -> Unit) = namedValue(this@options, "Model", id.substringAfter('/').ifEmpty { "Not set" }, onClick)
        when (f) {
            Fn.SPEECH -> {
                if (e == Engine.OPENROUTER) model(d.cloud.stt.model) { ModelPickerActivity.open(activity, CloudCatalog.Use.STT) }
                if (Functions.hebrewShown(d, hebrewInUse(s))) namedValue(this@options, "Hebrew", rows.first { it.f == Fn.HEBREW_SPEECH }.engine.label) { open(Fn.HEBREW_SPEECH) }
            }
            Fn.CLEANUP -> when (e) {
                Engine.OPENROUTER -> model(d.cloud.cleanup.model) { ModelPickerActivity.open(activity, CloudCatalog.Use.CLEANUP) }
                Engine.OWN_AI -> model(d.cloud.customCleanup.model) { ownModel.open() }
                else -> Unit
            }
            Fn.READ_ALOUD -> when (e) {
                Engine.SERVER -> {
                    val voices = NativeMurmurCore.serverVoices()
                    val id = ReadAloud.serverVoiceId(s.readAloudMurmurVoice, voices.map { it.first })
                    namedValue(this@options, "Voice", voices.firstOrNull { it.first == id }?.second ?: "Default") { pickServerVoice(voices, id) }
                }
                Engine.OWN_AI -> {
                    lateinit var model: DevUi.FieldRow
                    lateinit var voice: DevUi.FieldRow
                    model = fieldRow(
                        "Speech model", s.readAloudServerModel, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                        help = "Empty = it can't read.", hint = "tts-1",
                    ) { update { copy(readAloudServerModel = model.text.trim()) } }
                    voice = fieldRow(
                        "Voice", s.readAloudServerVoice, InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
                        help = "Empty = the server's default.", hint = "alloy",
                    ) { update { copy(readAloudServerVoice = voice.text.trim()) } }
                    imeChain(model, voice)
                }
                else -> Unit
            }
            Fn.HEBREW_SPEECH, Fn.TRANSLATE, Fn.COMMANDS, Fn.CALLS -> Unit
        }
    }

    private val ownModel by lazy {
        OwnModelPicker(activity, ui) { id ->
            app.dev.saveCloud(cloud = CloudPage.withCustom(app.dev.load()) { copy(model = id) }.cloud)
            app.engine.applyDevSettings(app.dev.load())
            refresh()
        }
    }

    private fun pickServerVoice(voices: List<Pair<String, String>>, id: String) {
        if (voices.isEmpty()) return
        AlertDialog.Builder(activity).setTitle("The Murmur server's voice")
            .setSingleChoiceItems(voices.map { it.second }.toTypedArray(), voices.indexOfFirst { it.first == id }) { dlg, i ->
                update { copy(readAloudMurmurVoice = voices[i].first) }
                dlg.dismiss(); shown = null; refresh()
            }
            .setNegativeButton("Cancel", null).show()
    }

    /** The place [e] was tapped. */
    private fun tap(f: Fn, e: Engine, d: DevSettings, setup: Functions.Setup) = when {
        Functions.missing(d, setup, f, e) != null -> activity.startActivityForResult(EnginesActivity.forPlace(activity, e, f), REQUEST + e.ordinal)
        e != Functions.engine(d, f) -> pick(f, e)
        else -> Unit
    }

    /** Back from a place's page: this job moves there when it can run there now, and Connect said so. */
    fun onResult(req: Int, ok: Boolean) {
        val e = Engine.entries.getOrNull(req - REQUEST) ?: return
        val f = fn ?: return
        // The phone's page has no Connect: a model in use is the answer.
        if ((ok || e == Engine.DEVICE) && Functions.missing(app.dev.load(), app.functionsSetup(), f, e) == null) pick(f, e)
    }

    /** Read aloud on the AI server needs its model's name first; the server doesn't say which of its models speak. */
    private fun pick(f: Fn, e: Engine) {
        if (f != Fn.READ_ALOUD || e != Engine.OWN_AI || app.settings.load().readAloudServerModel.isNotBlank()) return move(listOf(f), e)
        ui.textDialog(
            "The model that reads aloud", "", "tts-1", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS,
            "As the AI server names it.", { "Type the model's name.".takeIf { _ -> it.isBlank() } },
        ) { model ->
            update { copy(readAloudServerModel = model.trim()) }
            move(listOf(f), e)
        }
    }

    /**
     * [fs] run on [e] from now on, all or none; [confirmed] once OpenRouter's consent was given. [named]: jobs that
     * follow this page's own, so the consent says which.
     */
    private fun move(fs: List<Fn>, e: Engine, confirmed: Boolean = false, named: Boolean = false) {
        val stored = app.dev.load()
        val old = app.settings.load()
        val setup = app.functionsSetup(old)
        var d = stored
        var s = old
        for (f in fs) when (val o = Functions.set(d, s, setup, f, e, confirmed, System.currentTimeMillis())) {
            is Functions.Outcome.Refused -> { Toast.makeText(activity, o.message, Toast.LENGTH_LONG).show(); return redraw() }
            is Functions.Outcome.Confirm -> {
                val (title, body, button) = if (named) CloudText.moveConsent(fs, o.plan.audio, d.cloud.stt) else Functions.confirmText(o.plan, d.cloud.stt, f)
                ui.confirm(title, body, button, onYes = { move(fs, e, confirmed = true, named = named) })
                return
            }
            is Functions.Outcome.Done -> { d = o.change.dev; s = o.change.settings }
        }
        app.dev.save(d)
        if (s != old) update { s }
        app.engine.applyDevSettings(app.dev.load())
        // Not the place failed any more, for a job that isn't there.
        for (x in listOfNotNull(app.failures.speech.value, app.failures.cleanup.value)) if (x.fn in fs && x.engine != e) app.failures.clear(x.engine)
        ui.announce(fs.joinToString { "${it.title}: ${e.label}" })
        val f = fs.first()
        if (f == fn) {
            val from = Functions.engine(stored, f) ?: Engine.OFF
            cameFrom = from.takeIf { it != e }
            undo = if (from == Engine.OFF && e != from && f != Fn.CLEANUP) "${f.title} was off." to { move(listOf(f), Engine.OFF) } else null
        }
        redraw()
    }

    companion object {
        /** The function ([Fn.wire]) a Functions page opens on. */
        const val EXTRA_FN = "fn"
        fun intent(c: android.content.Context, f: Fn) = SettingsActivity.intent(c, Page.FUNCTIONS).putExtra(EXTRA_FN, f.wire)
        fun fnOf(i: android.content.Intent): Fn? = i.getStringExtra(EXTRA_FN)?.let { w -> Fn.entries.firstOrNull { it.wire == w } }
        /** The row that asks a function's OpenRouter OK again. */
        const val GIVE_OK = "Give OpenRouter your OK"
        /** The row that leads to the AI server's key, when the saved one is for another address. */
        const val OWN_AI_KEY = "AI server key"
        const val INTRO = "Tap one to choose where it runs."
        const val RUNS_ON = "Runs on"
        private const val REQUEST = 100
        const val SET_UP = "Set up"
        private val ICONS = mapOf(
            Fn.SPEECH to R.drawable.ic_set_mic, Fn.HEBREW_SPEECH to R.drawable.ic_set_language, Fn.CLEANUP to R.drawable.ic_set_sparkle,
            Fn.COMMANDS to R.drawable.ic_set_code, Fn.TRANSLATE to R.drawable.ic_set_language, Fn.READ_ALOUD to R.drawable.ic_scr_play,
        )
    }
}

/** A row with its value at the end, or under the title where a large font leaves no room beside it; returns what changes the value. */
internal fun DevUi.namedValue(col: LinearLayout, title: String, value: String, onClick: () -> Unit): (String) -> Unit =
    if (activity.resources.configuration.fontScale > 1.3f) col.navRow(null, title, value, onClick = onClick)::setSubtitle
    else col.valueRow(null, title, value, onClick = onClick)::set
