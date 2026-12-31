package dev.murmur.ui

import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.bubble.DictationScreen
import dev.murmur.core.AsrEngine
import dev.murmur.data.BackupIo
import dev.murmur.data.FirstRun
import dev.murmur.data.FirstRun.Step
import dev.murmur.data.Prose
import dev.murmur.data.SetupChecklist
import dev.murmur.data.SetupChecklist.Item
import dev.murmur.data.ShellPages
import dev.murmur.data.SpeechEngines
import dev.murmur.server.LibraryModel
import dev.murmur.server.PhoneModels
import dev.murmur.server.Plan
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages
import dev.murmur.server.ServerSlots
import dev.murmur.server.Slot

/**
 * D239: the short setup a fresh install opens with, over Home: how to dictate, one page per missing
 * permission, and a try. Which step it is at is in the settings ([FirstRun]), so a call, a rotation,
 * Settings or the end of the app all come back to it. Only its last step is a [DictationScreen].
 * [finishIntent] opens the pages of the missing permissions alone.
 */
class FirstRunActivity : Activity(), DictationScreen {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private val main = Handler(Looper.getMainLooper())
    /** The step on screen. */
    private var step: Step? = null
    /** Its heading, where TalkBack starts. */
    private var heading: View? = null
    /** Brings what can change on the page up to date, in place: a rebuilt page would take TalkBack's focus and the keyboard. */
    private var refresh: () -> Unit = {}
    private val onDownload: () -> Unit = { if (!isDestroyed) refresh() }
    override val dictates get() = step == Step.TRY

    /** When Android was last asked for a permission, and whether it had been refused before. */
    private var askedAt = 0L
    private var refused = false
    private var orgOpen = false
    /** The model picked instead of the recommended one. */
    private var picked: String? = null
    /** Why the last tap started no download. */
    private var problem: String? = null

    private val restore = BackupRestore(this, REQ_RESTORE) { if (way.lastOrNull() == Step.WELCOME) next() }
    private var backCallback: OnBackInvokedCallback? = null

    /** "Finish setup": its way stays out of the settings, where one would open the whole setup again. */
    private var finishing: List<Step>? = null

    private var way: List<Step>
        get() = finishing ?: FirstRun.pages(app.settings.firstRun)
        set(v) { if (finishing != null) finishing = v else app.settings.firstRun = v }

    /** What the person did outside shows at once: a permission given, a service turned on. */
    private val tick = object : Runnable {
        override fun run() {
            update()
            if (!isFinishing) main.postDelayed(this, 1_000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
        savedInstanceState?.let { b ->
            blocked = b.getBoolean(BLOCKED); away = if (b.containsKey(AWAY)) b.getBoolean(AWAY) else null
            orgOpen = b.getBoolean(ORG_OPEN); picked = b.getString(PICKED)
        }
        if (intent.getBooleanExtra(EXTRA_FINISH, false)) {
            finishing = savedInstanceState?.getStringArray(WAY)?.map(Step::valueOf) ?: listOfNotNull(firstMissing())
        }
        if (savedInstanceState != null) about = way.lastOrNull()
        draw()
        ServerDownloads.listen(onDownload)
        backCallback = OnBackInvokedCallback(::back).also { onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it) }
    }

    override fun onDestroy() {
        ServerDownloads.unlisten(onDownload)
        backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        super.onDestroy()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(BLOCKED, blocked); away?.let { outState.putBoolean(AWAY, it) }
        outState.putBoolean(ORG_OPEN, orgOpen); outState.putString(PICKED, picked)
        finishing?.let { w -> outState.putStringArray(WAY, w.map { it.name }.toTypedArray()) }
    }

    override fun onResume() {
        super.onResume()
        away?.let { appInfo -> away = null; if (blocked == appInfo) { blocked = !appInfo; draw() } }
        tick.run()
    }

    override fun onPause() {
        main.removeCallbacks(tick)
        super.onPause()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = back()

    // ---- the way ----

    private fun rows() = SetupChecklist.rows(SetupEntry.state(this))
    /** What dictation can't do without. */
    private fun missing(): Set<Item> = rows().filter { it.action != null && it.need == SetupChecklist.Need.REQUIRED }.map { it.item }.toSet()
    private fun firstMissing() = missing().let { m -> Step.entries.firstOrNull { it.item in m } }

    private fun go(to: List<Step>) { way = to; draw() }
    private fun next() {
        val to = FirstRun.next(way, missing())
        go(if (finishing != null && to.last() == Step.TRY) emptyList() else to)
    }
    private fun end() { way = emptyList(); finish() }

    /** Out of the app from the setup's first step: Home would only open it again. */
    private fun back() {
        val to = FirstRun.back(way, missing())
        if (to.isNotEmpty()) go(to) else if (finishing != null) finish() else finishAffinity()
    }

    private fun update() {
        val now = way.lastOrNull()
        when {
            now != step -> draw()
            now?.item != null && now.item !in missing() -> {
                next()
                // Android's own question, once, after the microphone's.
                if (now == Step.MIC && !isFinishing && !SetupEntry.state(this).notifications) SetupEntry.act(this, Item.NOTIFICATIONS)
            }
            else -> refresh()
        }
    }

    @Deprecated("platform Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQ_RESTORE -> data?.data?.takeIf { resultCode == RESULT_OK }?.let(restore::picked)
            REQ_ORG -> { orgOpen = false; if (way.lastOrNull() == Step.ORGANIZATION) { if (resultCode == RESULT_OK) next() else back() } }
        }
    }

    /** Refused for good: twice, or Android answers at once without asking. App info still can. A prompt that was only closed comes again. */
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (permissions.firstOrNull() != step?.item?.let(SetupEntry::permission)) return
        val forGood = refused || SystemClock.elapsedRealtime() - askedAt < 1_000
        if (forGood && grantResults.firstOrNull() == PackageManager.PERMISSION_DENIED && !shouldShowRequestPermissionRationale(permissions[0])) { blocked = true; draw() }
    }

    // ---- the pages ----

    private fun draw() {
        val s = way.lastOrNull()
        step = s
        if (s == null) return finish()
        if (s != about) { about = s; blocked = false; away = null }
        with(ui) {
            var top: DevUi.TopBar? = null
            // The organization's page is over this one.
            val first = s == Step.WELCOME || s == Step.ORGANIZATION
            screen(header = if (first) null else { { top = topBar("", DevUi.TopNav.BACK, ::back) } }) {
                refresh = when (s) {
                    Step.WELCOME, Step.ORGANIZATION -> welcome()
                    Step.TRY -> tryIt()
                    else -> permission(rows().first { it.item == s.item })
                }
            }
            heading?.let { startAt(it, top) }
        }
        refresh()
        app.screenChanged(this)
        if (s == Step.ORGANIZATION && !orgOpen) {
            orgOpen = true
            @Suppress("DEPRECATION")
            startActivityForResult(OrgSetupActivity.intent(this, firstRun = true), REQ_ORG)
        }
    }

    private fun LinearLayout.head(text: String) = with(ui) { heading(text) }.also { heading = it; title = text }

    /** The buttons come after it: at the bottom while the page fits the screen, else right after the text. */
    private fun LinearLayout.space() = addView(View(context), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1f))

    private fun LinearLayout.skip(what: String) = with(ui) { action("Skip", DevUi.Style.QUIET, ::next).apply { contentDescription = "Skip $what" } }

    private fun LinearLayout.welcome(): () -> Unit = with(ui) {
        head(ShellPages.APP_NAME).apply { textSize = TypeScale.STAT; setPadding(dp(4), dp(48), dp(4), 0) }
        note("Speak, and it's written.", sizeSp = TypeScale.ROW)
        space()
        // A Murmur server has the models then ([ServerDownloads.start]).
        val m = current()?.takeUnless { app.dev.hasServer() || inUse(plan(it)) }
        val phone = action("Use this phone", DevUi.Style.PRIMARY) {
            if (m != null && ServerDownloads.job == null) problem = PhoneModels.download(ui, m)
            next()
        }
        m?.let { plan(it) }?.takeUnless { it.installed }?.let { p ->
            val size = "Downloads ${ServerModelPages.mb(p.bytes - p.bytesOnDisk)}"
            note(size).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            phone.contentDescription = "${phone.text}. $size"
        }
        action(OrgSetupActivity.TITLE, DevUi.Style.PRIMARY) { go(way + Step.ORGANIZATION) }
        action("Restore a backup", DevUi.Style.QUIET, restore::pick)
        action("Later", DevUi.Style.QUIET, ::end);
        {}
    }

    private fun LinearLayout.permission(r: SetupChecklist.Row): () -> Unit = with(ui) {
        val blockable = blockable(r)
        val asks = SetupEntry.permission(r.item)
        head(when {
            r.subtitle == SetupChecklist.A11Y_GHOST -> "Murmur stopped responding"
            r.item == Item.MIC -> "Let Murmur hear you"
            r.item == Item.OVERLAY -> "Show the bubble over other apps"
            else -> "Let Murmur type for you"
        })
        if (r.item != Item.OVERLAY) note(if (r.subtitle == SetupChecklist.A11Y_DISCLOSURE) SetupChecklist.A11Y_USE else r.subtitle, sizeSp = TypeScale.ROW)
        when {
            blocked && blockable -> note(SetupChecklist.RESTRICTED, p.text, TypeScale.ROW).contentDescription = SetupChecklist.RESTRICTED.replace("⋮", "More options")
            blocked && asks != null -> note("Nothing happens? App info › Permissions.", p.text, TypeScale.ROW)
            blockable -> note("Greyed out? Tap it, then come back.")
        }
        space()
        val info = blocked && (blockable || asks != null)
        if (info) action("Open App info", DevUi.Style.PRIMARY) { away = true; SetupEntry.appInfo(this@FirstRunActivity) }
        if (r.action != null) action(if (asks != null) "Allow the microphone" else "Open settings", if (info) DevUi.Style.TONAL else DevUi.Style.PRIMARY) {
            if (blockable) away = false
            if (asks != null) { askedAt = SystemClock.elapsedRealtime(); refused = shouldShowRequestPermissionRationale(asks) }
            SetupEntry.act(this@FirstRunActivity, r.item)
        }
        skip(r.title);
        // Off and "stopped responding" read differently.
        { if (rows().first { it.item == r.item }.subtitle != r.subtitle) draw() }
    }

    /**
     * Android blocks these for an app installed from a file, and tells the app nothing about it. The way
     * out in App info is there only once the person has tapped the greyed switch: so first the switch.
     */
    private fun blockable(r: SetupChecklist.Row) =
        r.subtitle == SetupChecklist.A11Y_DISCLOSURE || r.item == Item.OVERLAY && Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM

    // ---- the speech model ----

    private val models by lazy { PhoneModels.list(this) }
    /** For the language the keyboard writes; with several, the model that writes them all. */
    private val best by lazy {
        val languages = app.keyboardLanguages()
        (if (languages.isEmpty()) PhoneModels.recommended(app) else PhoneModels.recommended(app, languages.singleOrNull())) ?: models.firstOrNull()
    }
    private fun plan(m: LibraryModel) = ServerSlots.plan(m, app.engine.modelDirs()).getOrThrow()

    /** The one the pages are about: downloading, picked, in use, stopped halfway, else the recommended one. */
    private fun current(): LibraryModel? {
        val id = ServerDownloads.job?.modelId ?: picked
        return models.firstOrNull { it.id == id } ?: models.firstOrNull { inUse(plan(it)) } ?: models.firstOrNull { plan(it).run { started && !installed } } ?: best
    }

    private fun inUse(p: Plan) = p.installed && p.target.absolutePath == app.settings.run {
        when (p.slot) {
            Slot.STT_WHISPER -> modelPath.takeIf { load().asrEngine == AsrEngine.WHISPER }
            Slot.STT_PARAKEET -> parakeetPath.takeIf { load().asrEngine == AsrEngine.PARAKEET }
            else -> hebrewModelPath
        }
    }

    private fun download(m: LibraryModel) { problem = PhoneModels.download(ui, m); refresh() }

    /** How far a download is, or why there is none; the returned function shows it for a model. */
    private fun LinearLayout.downloadState(): (LibraryModel?) -> Unit = with(ui) {
        val bar = progress(0f)
        val cancel = action("Cancel") { ServerDownloads.job?.cancel?.set(true) }
        val line = result();
        { m ->
            val job = ServerDownloads.job
            cancel.visibility = if (job != null) View.VISIBLE else View.GONE
            cancel.contentDescription = job?.let { "Cancel downloading ${it.title}" }
            bar.view.visibility = if (job != null) View.VISIBLE else View.GONE
            job?.let { bar.set(if (it.total > 0) it.done.toFloat() / it.total else 0f, ServerModelPages.progress(it.title, it.done, it.total)) }
            val last = ServerDownloads.last?.takeIf { it.modelId == m?.id && it.tone != Tone.OK }
            if (job != null) line.show("") else problem?.let { line.show(it, Tone.BAD) } ?: line.show(last?.text.orEmpty(), last?.tone ?: Tone.NEUTRAL)
        }
    }

    private fun others() {
        fun about(m: LibraryModel) = listOfNotNull("Recommended".takeIf { m == best }, m.about, ServerModelPages.mb(plan(m).bytes)).joinToString(" · ")
        ui.choose("Speech model", models.sortedBy { it != best }.map { DevUi.Choice(it, it.title, about(it)) }, selected = null) { m -> picked = m.id; download(m) }
    }

    // ---- the last step ----

    private fun LinearLayout.tryIt(): () -> Unit = with(ui) {
        head("Try it")
        note("Tap the bubble and speak", sizeSp = TypeScale.ROW)
        addView(field(), LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(8); bottomMargin = dp(8) })
        val left = LinearLayout(context).apply { orientation = LinearLayout.VERTICAL }.also(::addView)
        val state = downloadState()
        val get = action("") { current()?.let(::download) }
        val more = card { navRow(null, "Other models") { others() } }
        space()
        action("Done", DevUi.Style.PRIMARY) { SetupEntry.askBattery(this@FirstRunActivity); end() }
        var drawn: Any? = null;
        {
            val job = ServerDownloads.job
            val ready = SpeechEngines.planned(app.dev.load(), app.engine.phoneSpeechReady()).isNotEmpty()
            val m = current()
            val own = !ready && !app.dev.hasServer() && m != null
            // What still keeps a dictation from working, each with the page that fixes it.
            val org = !ready && !own && app.org.view()?.modelPending == true
            val permission = firstMissing()
            // A backup brings none.
            val keys = BackupIo(app).missingKeys()
            val plugins = dev.murmur.data.Plugins.missingKeys(app.cloudKeys, app.settings.voiceActions)
            val now = listOf(permission != null, keys, plugins, org)
            if (drawn != now) {
                drawn = now
                left.removeAllViews()
                if (permission != null) left.opens("Finish setup", "Dictation isn't ready.") { firstMissing()?.let { to -> go(way.takeWhile { it < to } + to) } }
                if (keys.isNotEmpty()) left.opens("Enter in Settings: ${Prose.list(keys)}.", "Keys are missing.") { startActivity(EnginesActivity.intent(context)) }
                if (plugins.isNotEmpty()) left.opens("Add the key for ${Prose.list(plugins)}.", "Plugins need a key.") { startActivity(Intent(context, PluginsActivity::class.java)) }
                if (org) left.opens(MainActivity.FINISH_ORG_TEXT, MainActivity.FINISH_ORG) { startActivity(OrgSetupActivity.intent(context)) }
            }
            state(m)
            get.visibility = if (own && job == null) View.VISIBLE else View.GONE
            more.visibility = get.visibility
            if (own) ServerModelPages.ownAction(plan(m!!), false)?.replace("Download ", "Get ")?.let { get.text = it; get.contentDescription = "$it, ${m.title}" }
        }
    }

    private fun LinearLayout.opens(text: String, lead: String, open: () -> Unit) = with(ui) {
        callout(text, lead).apply { isFocusable = true; minHeight = dp(48); setOnClickListener { open() } }
    }

    /** A field like any app's; its text and caret are kept by its id. */
    @SuppressLint("ResourceType")
    private fun field(): EditText = EditText(this).apply {
        id = R.id.first_run_try
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
        gravity = Gravity.TOP or Gravity.START
        minLines = 4
        ui.hint(this, "Your words appear here")
        textSize = TypeScale.ROW; setTextColor(ui.p.text)
        typeface = Fonts.sans(context, TypeScale.W_REGULAR)
        background = ui.rounded(ui.p.surface, 24)
        setPadding(ui.dp(20), ui.dp(18), ui.dp(20), ui.dp(18))
    }

    companion object {
        // Of the app, not of one page: a tap on the icon ends the page and opens a new one without its state.
        /** The person was at the system's page for this permission and it is still missing: Android may block it ([blockable]). */
        internal var blocked = false
        /** The system's page that is open: false = the permission's, true = App info. */
        internal var away: Boolean? = null
        /** The step [blocked] and [away] are about. */
        private var about: Step? = null

        private const val REQ_ORG = 3
        private const val REQ_RESTORE = 4
        private const val BLOCKED = "blocked"
        private const val AWAY = "away"
        private const val ORG_OPEN = "org_open"
        private const val PICKED = "picked"
        private const val WAY = "way"
        private const val EXTRA_FINISH = "finish"

        fun intent(c: Context): Intent = Intent(c, FirstRunActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NO_ANIMATION)

        /** The pages of what dictation still misses; closes at once when that is nothing. */
        fun finishIntent(c: Context): Intent = Intent(c, FirstRunActivity::class.java).putExtra(EXTRA_FINISH, true)
    }
}
