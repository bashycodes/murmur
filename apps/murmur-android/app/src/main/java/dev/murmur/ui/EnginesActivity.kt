package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.DevText
import dev.murmur.core.HealthReport
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudInput
import dev.murmur.data.CloudPage
import dev.murmur.data.CloudText
import dev.murmur.data.DevDraft
import dev.murmur.data.DevPages
import dev.murmur.data.DevSettings
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.DevSettingsForm.Field
import dev.murmur.data.EngineStatus
import dev.murmur.data.EngineStatus.Badge
import dev.murmur.data.Functions.Engine
import dev.murmur.data.HostRules
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.ServerAddress
import dev.murmur.data.ServerHealth
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsSummary
import dev.murmur.data.cleanupInUse
import dev.murmur.data.speechInUse
import java.io.File
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/**
 * Settings → Engines (D167, D174, D193; Windows' Engines page): where the functions can run, each set
 * up once. The page is a compact list (icon, name, status: Not set up / Checking… / Not tested / Connected /
 * Ready / Error; D207: opening it checks each set-up engine quietly); a row opens that engine's page ([EXTRA_ENGINE], same activity) with its status badge and
 * everything it needs:
 *   This phone          the speech model and its imports, Whisper / Parakeet, the AI model ([PhonePage];
 *                       formerly Settings → Speech to text and Model on this phone)
 *   Murmur server         address (its scheme sets TLS, with the port), key (secret), Connect; with an
 *                       admin key (D39) USERS & KEYS; pin, models in use and time limits under More
 *   AI server  D52/D121 address, optional key, Test connection (saves both and picks the
 *                       model), model. Formerly on the separate cloud page
 *   OpenRouter          the key (Save, Test), the consents given, this month's cost, and a row to its
 *                       sub-page Models & limits ([EXTRA_CLOUD]: [CloudSection], privacy, speech-to-text,
 *                       cleanup, usage; formerly the separate cloud page)
 * Which engine each function uses is chosen on Settings → Functions (D178). Keys and the token never
 * reach the a11y tree, logs or the badges.
 * The server form auto-saves like every settings page: valid edits when leaving or backgrounding ([DevDraft]).
 */
class EnginesActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    private val refreshers = ArrayList<() -> Unit>()
    private var backCallback: OnBackInvokedCallback? = null
    private val main = Handler(Looper.getMainLooper())
    /** null: the list; else this engine's page. */
    private var engine: Engine? = null
    /** OpenRouter's Models & limits sub-page. */
    private var cloudPage = false
    private val forPlace get() = intent.getBooleanExtra(EXTRA_FOR_PLACE, false)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        engine = engineOf(intent)
        cloudPage = engine == Engine.OPENROUTER && intent.getBooleanExtra(EXTRA_CLOUD, false)
        title = if (cloudPage) MODELS_AND_LIMITS else engine?.let(::nameOf) ?: TITLE
        ui = DevUi(this)
        app.migrateCloud()
        draft = DevDraft.of(app.dev.load(), DevPages.Page.SERVER)
        render()
        backCallback = OnBackInvokedCallback { confirmLeave() }.also {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
        }
        // Only over the server they were typed for: the key in the form is the stored one's.
        savedInstanceState?.takeIf { engine == Engine.SERVER && it.getString(STATE_SERVER) == savedServer() }?.getStringArray(STATE_DRAFT)?.let { restoreFields(it) }
        validate()
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = confirmLeave()

    override fun onDestroy() {
        backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        rebase()
        validate()
        refresh()
        quietCheck()
        if (engine == Engine.OWN_AI) main.postDelayed(prefillPoll, 2_000)
    }

    /** Backgrounding (home, recents, another app to copy a token from) keeps valid server edits. */
    override fun onPause() {
        main.removeCallbacks(prefillPoll)
        main.removeCallbacks(quietPoll)
        super.onPause()
        validate()
        if (draft.onLeave() == DevDraft.Leave.SAVE) onSave("Server settings saved")
    }

    /** Server edits that do not validate yet outlive a process death too (never the token: it is a secret). */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        if (draft.dirty) { outState.putStringArray(STATE_DRAFT, readFields()); outState.putString(STATE_SERVER, savedServer()) }
    }

    private fun savedServer() = draft.saved.run { "$host:$port" }

    private fun refresh() { for (r in refreshers) r() }

    private fun alive() = !isFinishing && !isDestroyed

    private fun render() = with(ui) {
        screen(header = { topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::confirmLeave) }) {
            when (engine) {
                null -> list()
                Engine.DEVICE -> phoneCard()
                Engine.SERVER -> serverCard()
                Engine.OWN_AI -> ownAiCard()
                Engine.OPENROUTER -> if (cloudPage) {
                    val col = this
                    CloudSection(this@EnginesActivity, ui).also { c -> c.render(col); refreshers += c::refresh }
                } else openRouterCard()
                Engine.OFF -> Unit
            }
        }
    }

    /** The list: a row per engine with its status; a row opens its page. */
    private fun LinearLayout.list() = with(ui) {
        note(INTRO)
        sectionLabel(TITLE)
        card {
            for ((e, icon) in ICONS) {
                val row = valueRow(icon, nameOf(e), "") { open(this@EnginesActivity, e) }
                refreshers += { row.set(badge(e).text) }
            }
        }
    }

    /** [e]'s status, as its page's badge shows it. */
    private fun badge(e: Engine): Badge {
        val d = app.dev.load()
        val setUp = EngineStatus.setUp(d, e, app.cloudKeys.has(OpenRouter.ID))
        return when (e) {
            Engine.DEVICE -> EngineStatus.phone(app.engine.phoneSpeechReady(app.settings.load()))
            Engine.SERVER -> EngineStatus.of(setUp, app.serverReport(d)?.ok, tests.checking(SERVER))
            Engine.OWN_AI -> EngineStatus.of(setUp, tests.result(OWN_AI, ownSetup(d)), tests.checking(OWN_AI))
            Engine.OPENROUTER, Engine.OFF -> EngineStatus.of(setUp, tests.result(OpenRouter.NAME, openRouterSetup()), tests.checking(OpenRouter.NAME))
        }
    }

    private val tests get() = app.engineTests

    /** D207: Test's own calls, for the quiet checks ([QuietCheck]). */
    private val probes = object : QuietCheck.Probes {
        override fun ready() = app.engine.router() != null
        override fun savedServer() = app.dev.load().takeIf { it.serverConfigured }?.effective()
        override fun routerHealth() = app.routerHealth()
        override fun server(d: DevSettings) = app.probeServer(d)
        override fun ownUrl() = LiteLLM.normalizeBaseUrl(app.dev.load().cloud.customCleanup.baseUrl)
        override fun ownSetup() = this@EnginesActivity.ownSetup()
        override fun ownKeyStored() = app.cloudKeys.has(LiteLLM.ID)
        override fun ownModels(url: String) = this@EnginesActivity.ownModels(url, null)
        override fun openRouterSetup() = if (app.cloudKeys.has(OpenRouter.ID)) this@EnginesActivity.openRouterSetup() else null
        override fun keyInfo() = app.engine.router()?.let(::keyCheck) ?: dev.murmur.core.CloudKeyInfo(error = "cloud_not_configured")
    }
    private val checks by lazy { QuietCheck(app.engineTests, app.serverHealth, probes) }

    /** Retries while a check waits for the engine to load (a cold start). */
    private val quietPoll = Runnable { quietCheck(again = true) }

    private fun quietCheck(again: Boolean = false) {
        main.removeCallbacks(quietPoll)
        // Every probe is native (none in JVM tests, where nothing could answer).
        if (NativeMurmurCore.loadLibrary() !is NativeMurmurCore.LibraryState.Loaded) return
        if (checks.start(again) { runOnUiThread { if (alive()) refresh() } }) main.postDelayed(quietPoll, 1_000)
    }

    /** Back: valid server edits are saved on the way out; ones that cannot be saved yet are asked about. */
    private fun confirmLeave() {
        validate()
        when (draft.onLeave()) {
            DevDraft.Leave.CLOSE -> finish()
            DevDraft.Leave.SAVE -> { onSave(); finish() }
            DevDraft.Leave.ASK -> showErrors().also { AlertDialog.Builder(this)
                .setTitle("Discard changes?")
                .setMessage("Some server values are not valid yet, so your changes can't be saved.")
                .setNegativeButton("Keep editing", null)
                .setPositiveButton("Discard") { _, _ -> finish() }
                .show() }
        }
    }

    // =====================================================================================
    // Card headers: the engine's name, its badge, and its setup or the cause of an error
    // =====================================================================================

    /** A card's first row; one TalkBack stop that announces a new status (a live region once first filled). */
    private fun LinearLayout.header(name: String, icon: Int): DevUi.StateRow = with(ui) {
        stateRow(icon, name, "", Badge.NOT_SET_UP.text, Tone.OK).also { it.view.isAccessibilityHeading = true }
    }

    private fun DevUi.StateRow.show(name: String, b: Badge, line: String, cause: String? = null) {
        val sub = if (b == Badge.ERROR && !cause.isNullOrBlank()) cause else line
        val spoken = EngineStatus.spoken(name, b, cause) + if (sub.isNotEmpty() && sub != cause) ". $sub" else ""
        if (view.contentDescription == spoken) return
        state.text = b.text
        ui.styleBadge(state, when (b) {
            Badge.CONNECTED, Badge.READY -> DevUi.BadgeTone.SUCCESS
            Badge.ERROR -> DevUi.BadgeTone.DANGER
            Badge.NOT_SET_UP, Badge.NOT_TESTED, Badge.CHECKING -> DevUi.BadgeTone.NEUTRAL
        })
        subtitle.text = sub
        subtitle.visibility = if (sub.isEmpty()) View.GONE else View.VISIBLE
        view.contentDescription = spoken
        // Live only after the first fill, so opening the page doesn't announce all four cards.
        if (view.accessibilityLiveRegion == View.ACCESSIBILITY_LIVE_REGION_NONE) view.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }

    // =====================================================================================
    // This phone: its models (managed on their own pages)
    // =====================================================================================

    private fun fileName(path: String?) = path?.let { File(it).name }

    private fun LinearLayout.phoneCard() = with(ui) {
        card {
            val head = header(PHONE, R.drawable.ic_scr_phone)
            refreshers += { head.show(PHONE, badge(Engine.DEVICE), "Works offline; nothing leaves the phone") }
        }
        val page = PhonePage(this@EnginesActivity, ui) { f -> if (SettingsActivity.applySettings(this@EnginesActivity, f)) refresh() }
        page.render(this@phoneCard)
        refreshers += page::refresh
    }

    // =====================================================================================
    // Murmur server (murmur-server): the form formerly on Server & diagnostics → Server
    // =====================================================================================

    private lateinit var draft: DevDraft
    private lateinit var address: DevUi.FieldRow
    private lateinit var plaintext: TextView
    private lateinit var pin: DevUi.FieldRow
    private lateinit var token: DevUi.FieldRow
    private lateinit var connectTimeout: DevUi.FieldRow
    private lateinit var commitTimeout: DevUi.FieldRow
    private lateinit var more: DevUi.Expander
    private lateinit var status: TextView
    /** Connect is asking the server. */
    private var connecting = false
    private var usersKeys: UsersKeysActivity.Entry? = null
    private lateinit var speechInUse: TextView
    private lateinit var cleanupInUse: TextView
    private val fieldRows = HashMap<Field, DevUi.FieldRow>()

    private fun LinearLayout.serverCard() = with(ui) {
        val s = app.dev.load()
        val edit = { if (fieldRows.isNotEmpty()) validate(); Unit }
        status = note("").apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
        fun LinearLayout.pinRow() {
            pin = fieldRow("Certificate pin", s.tlsPinSha256, InputType.TYPE_CLASS_TEXT, help = "https:// only. 64 hex (SHA-256)", onEdit = edit)
        }
        card {
            item {
                address = fieldRow("Address", ServerAddress.show(ServerAddress.Parts(s.host, s.port.toString())),
                    InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI, hint = "https://murmur.example", onEdit = edit)
                plaintext = tv(DevSettingsForm.PLAINTEXT, TypeScale.META, p.danger).apply { setPadding(dp(20), 0, dp(20), dp(12)) }.also(::addView)
            }
            item { token = secretRow("Key", s.token, TOKEN_HELP, "key", onEdit = edit) }
            if (s.tlsPinSha256.isNotEmpty()) pinRow()
        }
        action(CONNECT, DevUi.Style.PRIMARY) { connect() }.contentDescription = "Connect to the Murmur server"
        refreshers += OrgSetupActivity.entry(this@EnginesActivity, ui, this@serverCard)
        // D39: only for an admin key (saved settings); hidden otherwise and in the local flavour.
        usersKeys = UsersKeysActivity.entry(this@EnginesActivity, ui, this@serverCard)
        card {
            more = expandRow(null, "More", "") {
                if (s.tlsPinSha256.isEmpty()) pinRow()
                speechInUse = infoRow("Speech model in use")
                cleanupInUse = infoRow("AI model in use")
                connectTimeout = fieldRow("Time limit to connect (ms)", s.connectTimeoutMs.toString(), InputType.TYPE_CLASS_NUMBER, help = "100-10000; usually ${DevSettings.DEFAULT_CONNECT_TIMEOUT_MS}", onEdit = edit)
                commitTimeout = fieldRow("Time limit for the text (ms)", s.commitTimeoutBaseMs.toString(), InputType.TYPE_CLASS_NUMBER, help = "500-60000", onEdit = edit)
            }
        }
        refreshers += { showServer(draft.result().settings) }
        fieldRows += mapOf(
            Field.HOST to address, Field.PIN to pin, Field.TOKEN to token,
            Field.CONNECT_TIMEOUT to connectTimeout, Field.COMMIT_TIMEOUT to commitTimeout,
        )
        imeChain(address, token)
        imeChain(connectTimeout, commitTimeout)
    }

    private fun readViews(i: DevSettingsForm.Input): DevSettingsForm.Input {
        val a = ServerAddress.parse(address.text, draft.saved.address)
        return i.copy(
            host = a.host, port = a.port, pin = pin.text, token = token.text,
            connectTimeoutMs = connectTimeout.text, commitTimeoutBaseMs = commitTimeout.text,
        )
    }

    private val DevSettingsForm.Input.address get() = ServerAddress.Parts(host, port)

    /** The server form's views, in [restoreFields] order; the token is left out on purpose. */
    private fun readFields(): Array<String> = arrayOf(address.text, pin.text, connectTimeout.text, commitTimeout.text)

    private fun restoreFields(v: Array<String>) {
        if (v.size != 4) return
        address.text = v[0]; pin.text = v[1]
        connectTimeout.text = v[2]; commitTimeout.text = v[3]
    }

    private fun validate(): DevSettingsForm.Result {
        // The server form is only on the Murmur server's page.
        if (fieldRows.isEmpty()) return draft.result()
        draft = draft.edit { readViews(this) }
        val r = draft.result()
        for ((f, row) in fieldRows) row.setError(r.errors[f])
        // One field holds both; the form's own words still name a field for the port.
        address.setError((r.errors[Field.HOST] ?: r.errors[Field.PORT])?.removeSuffix(" (and ports go in the port field)"))
        val tls = HostRules.tls(draft.draft.host)
        pin.edit.isEnabled = tls
        pin.edit.alpha = if (tls) 1f else 0.5f
        plaintext.visibility = if (tls || address.text.isBlank()) View.GONE else View.VISIBLE
        showServer(r.settings)
        return r
    }

    /** An error inside More would name nothing you can see. */
    private fun showErrors() {
        if (draft.result().errors.keys.any { it == Field.PIN || it == Field.CONNECT_TIMEOUT || it == Field.COMMIT_TIMEOUT }) more.expanded = true
    }

    /**
     * What is known about the server in the fields ([typed]; null = not valid): the status line, a refused
     * key under its field, and its models, hidden until it answered ([dev.murmur.MurmurApp.serverReport]).
     */
    private fun showServer(typed: DevSettings?) {
        // The page's own copy: loading the stored key again for each letter typed is slow.
        val h = typed?.takeIf { it.serverConfigured }?.let { app.serverReport(it, DevSettingsForm.validate(draft.saved).settings) }
        val said = if (connecting) CONNECTING else h?.let(::words).orEmpty()
        // Its height stays while you type, so the fields below don't move.
        if (said.isEmpty()) { if (status.visibility == View.VISIBLE) status.visibility = View.INVISIBLE }
        else {
            if (status.text.toString() != said) status.text = said
            status.setTextColor(if (connecting) ui.p.muted else if (h?.ok == true) ui.p.ok else ui.p.danger)
            status.visibility = View.VISIBLE
        }
        if (typed != null) token.setError(if (connecting || h?.error != KEY_REFUSED) null else if (typed.token.isEmpty()) "This server asks for a key." else "This key isn't accepted.")
        for ((row, text) in listOf(speechInUse to h.speechInUse(), cleanupInUse to h.cleanupInUse())) {
            row.text = text.orEmpty()
            (row.parent as View).visibility = if (text == null) View.GONE else View.VISIBLE
        }
    }

    /** A test of the server in words; a refused key says so under its own field. */
    private fun words(h: HealthReport): String = when {
        h.ok -> CONNECTED
        h.error in NO_ANSWER -> "Can't reach the Murmur server."
        h.error == KEY_REFUSED -> ""
        h.error == "cert_untrusted" -> "This phone doesn't trust the server's certificate." + h.message?.let { "\n$it" }.orEmpty()
        h.error == "proto_mismatch" -> "The app and the server don't match: update the older one."
        h.error == "busy" -> "The server is busy. Try again."
        else -> DevText.probe(h)
    }

    /**
     * What was saved while this page was open (Functions, or the organization's setup, which can end
     * behind it) goes under this page's edits: the form is saved whole. The fields show the result.
     */
    private fun rebase() {
        draft = draft.rebase(app.dev.load())
        if (fieldRows.isEmpty()) return
        val d = draft.draft
        // An edit is left as typed: ":7313" says something its short form doesn't.
        if (!draft.dirty || ServerAddress.parse(address.text, draft.saved.address) != d.address) ServerAddress.show(d.address).let { if (address.text != it) address.text = it }
        for ((row, v) in listOf(pin to d.pin, token to d.token, connectTimeout to d.connectTimeoutMs, commitTimeout to d.commitTimeoutBaseMs))
            if (row.text != v) row.text = v
    }

    /** [savedText] null: said by the page itself (Connect). */
    private fun onSave(savedText: String? = "Saved: applies to the next dictation") {
        rebase()
        val typed = validate().settings ?: return
        if (!draft.dirty) { Toast.makeText(this, OTHER_SERVER, Toast.LENGTH_LONG).show(); return }
        app.dev.save(typed)
        // Read again: with its server's address typed back, a key the form didn't show is back too (D228).
        val s = app.dev.load()
        app.engine.applyDevSettings(s)
        val said = if (s.effective().bothOff) DevSettingsForm.BOTH_OFF else savedText
        if (said != null) Toast.makeText(this, said, Toast.LENGTH_LONG).show()
        draft = DevDraft.of(s, DevPages.Page.SERVER)
        rebase()
        validate()
        usersKeys?.check()
        // Another server (or none) has another team dictionary.
        app.team.refresh()
        // §5: a probe runs after each save; Connect made its own.
        if (savedText != null && s.effective().allowServer && s.serverConfigured) probe(s) { }
        refresh()
    }

    /** Asks the server in the fields; what it says decides what is saved ([connected]). */
    private fun connect() {
        val s = validate().settings ?: run { showErrors(); return }
        if (!s.serverConfigured) { address.setError("Type the server's address."); return }
        connecting = true
        probe(s) { h -> connecting = false; connected(s, h) }
        validate()
    }

    /** The server in the fields answered Connect with [h]. */
    internal fun connected(s: DevSettings, h: HealthReport) {
        val now = validate().settings
        // Typed on meanwhile: this answer is about another server or key.
        if (now == null || !ServerHealth.sameServer(now, s)) return
        when {
            h.ok -> {
                if (draft.dirty) onSave(null)
                if (forPlace) { setResult(RESULT_OK); finish() }
            }
            // The saved key may be this server's (D228): only a save brings it back.
            h.error == KEY_REFUSED && s.token.isEmpty() && draft.saved.token.isEmpty() && draft.dirty -> {
                onSave(null)
                if (draft.saved.token.isNotEmpty()) connect()
            }
            h.error in NO_ANSWER && draft.dirty -> AlertDialog.Builder(this)
                .setTitle("No answer. Save anyway?")
                .setNegativeButton("Keep editing", null)
                .setPositiveButton("Save") { _, _ -> if (draft.dirty) onSave(null) }
                .show()
        }
    }

    /** Probe [s] (the saved server, or the form's unsaved values) off the UI thread. */
    private fun probe(s: DevSettings, then: (HealthReport) -> Unit) {
        thread(name = "engines-probe") {
            val h = runCatching { app.probeServer(s.effective()) }.getOrElse { HealthReport(ok = false, error = "error", message = it.message) }
            probed(s, h)
            runOnUiThread { if (alive()) { then(h); refresh() } }
        }
    }

    /**
     * A probe of [s] finished: log a failure, keep the server's model, and share the result (the
     * badge counts it only for the saved server: [dev.murmur.data.ServerHealth] keys it by server).
     */
    private fun probed(s: DevSettings, h: HealthReport) {
        if (!h.ok) app.debugLog.event("server_probe", DevText.probe(h)) else (h.asrModel ?: h.asrBackend)?.let { app.dev.serverAsrModel = it }
        app.serverHealth.record(s.effective(), h, System.currentTimeMillis())
    }

    // =====================================================================================
    // AI server (D52, D121): formerly on the separate cloud page
    // =====================================================================================

    private lateinit var customUrlField: DevUi.FieldRow
    private lateinit var customKeyField: EditText
    private lateinit var customResult: DevUi.Result
    /** D121: the user typed in the address field on this page: nothing refills it. */
    private var addressEdited = false
    private var quiet = false
    /** The own server's models from the last Test connection (the Model row picks from them). */
    private var proxyModels: List<String> = emptyList()
    /** D121: the server's recommended address can arrive after the page opened (its first hello). */
    private val prefillPoll = object : Runnable {
        override fun run() {
            if (!addressEdited && customUrlField.text.isEmpty()) prefill(app.dev.load().cloud.customCleanup.baseUrl)
            main.postDelayed(this, 2_000)
        }
    }

    private fun ownSetup(d: DevSettings = app.dev.load()) = app.ownAiSetup(d)

    private fun openRouterSetup() = app.cloudKeys.masked(OpenRouter.ID)

    private fun LinearLayout.ownAiCard() = with(ui) {
        sectionLabel("AI SERVER")
        card {
            val head = header(OWN_AI, R.drawable.ic_set_sparkle)
            var http: TextView? = null
            customUrlField = fieldRow(
                "Address", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                "OpenAI-compatible, e.g. LiteLLM", hint = URL_EXAMPLE,
            ) {
                if (!quiet) addressEdited = true
                http?.visibility = if (customUrlField.text.trim().startsWith("http://", ignoreCase = true)) View.VISIBLE else View.GONE
            }
            http = note(CloudText.HTTP_WARNING, color = p.danger).apply { visibility = View.GONE }
            val keyLine = infoRow("Stored key")
            val key = secretRow(
                "API key (optional)", "", "Only if the AI server asks for one.",
                "server key", onEdit = {}, clearLabel = "Clear", onClear = { confirmClearCustomKey() },
            )
            customKeyField = key.edit
            imeChain(customUrlField, key)
            chipRow(chip("Test connection") { testCustom() }.apply { contentDescription = "Test the connection to the AI server and save it" })
            val model = navRow(R.drawable.ic_set_sparkle, "Model") { pickCustomModel() }
            refreshers += {
                val d = app.dev.load()
                val c = d.cloud.customCleanup
                prefill(c.baseUrl)
                keyLine.text = app.cloudKeys.masked(LiteLLM.ID)
                model.setSubtitle(c.model.ifEmpty { if (proxyModels.isEmpty()) "Not set: Test connection loads the list" else "Not set: pick one of ${proxyModels.size}" })
                val setup = ownSetup(d)
                val setUp = LiteLLM.normalizeBaseUrl(c.baseUrl) != null
                head.show(
                    OWN_AI, badge(Engine.OWN_AI),
                    if (setUp) c.host + (if (c.model.isNotEmpty()) " · ${c.model}" else "") else "Add its address, then Test connection",
                    app.engineTests.cause(OWN_AI, setup),
                )
            }
        }
        customResult = result()
    }

    /** The address field from the saved or recommended address ([CloudPage.ownAddressValue]); a non-blocking status read. */
    private fun prefill(saved: String) {
        val recommended = app.engine.router()?.cleanupStatus()?.serverAiUrl
        CloudPage.ownAddressValue(saved, addressEdited, recommended)?.let { v -> if (customUrlField.text != v) quietly { customUrlField.text = v } }
    }

    private fun quietly(f: () -> Unit) { quiet = true; try { f() } finally { quiet = false } }

    /** Store + live router, then redraw. */
    private fun change(f: (DevSettings) -> DevSettings) {
        val s = f(app.dev.load())
        app.dev.saveCloud(
            allowCloud = s.allowCloud, cloud = s.cloud, routeOrder = s.routeOrder,
            allowCloudCleanup = s.allowCloudCleanup, cleanupOrder = s.cleanupOrder, cleanupOff = s.cleanupOff,
        )
        app.engine.applyDevSettings(app.dev.load())
        refresh()
    }

    private fun editCustomModel() = textDialog(
        "Model", app.dev.load().cloud.customCleanup.model, "gpt-4o-mini", InputType.TYPE_CLASS_TEXT,
        "As the AI server lists it (Test connection loads the list).", { CloudInput.customModel(it).error },
    ) { raw -> val v = CloudInput.customModel(raw).value!!; change { CloudPage.withCustom(it) { copy(model = v) } } }

    /** The Model row: the list from the last Test connection (and typing one), else typing. */
    private fun pickCustomModel() {
        val models = proxyModels
        if (models.isEmpty()) { editCustomModel(); return }
        val cur = app.dev.load().cloud.customCleanup.model
        val items = models + TYPE_MODEL
        AlertDialog.Builder(this).setTitle("Model")
            .setSingleChoiceItems(items.toTypedArray(), models.indexOf(cur)) { d, i ->
                d.dismiss()
                if (i == models.size) { editCustomModel(); return@setSingleChoiceItems }
                val v = models[i]
                if (LiteLLM.validModelId(v)) change { CloudPage.withCustom(it) { copy(model = v) } }
                else customResult.show("That id has spaces or is too long: type it with $TYPE_MODEL instead.", Tone.BAD)
            }
            .setNegativeButton("Cancel", null).show()
    }

    private fun confirmClearCustomKey() {
        if (!app.cloudKeys.has(LiteLLM.ID)) { customKeyField.setText(""); return }
        ui.confirm("Delete the server key?", "Requests then go without a key.", "Delete", onYes = {
            app.cloudKeys.remove(LiteLLM.ID)
            app.engine.keyChanged(LiteLLM.ID)
            customKeyField.setText("")
            customResult.show("Key deleted from this phone.")
            // Without that key the address is the consent again (D121).
            change { CloudPage.implyOwnServerConsent(it, keySaved = false, System.currentTimeMillis()) }
        })
    }

    /**
     * D121 Test connection: `GET {base}/models` off the main thread with the typed key, else the
     * stored one only for its own host (the router lends it; another host gets
     * [CloudPage.KEY_FOR_ANOTHER_ADDRESS] and no request). When it answers, the address and a typed
     * key are saved and the model picked from its list ([CloudPage.ownServerTested]).
     */
    private fun testCustom() {
        val parsed = CloudInput.baseUrl(customUrlField.text)
        val url = parsed.value ?: run { customUrlField.setError(parsed.error); return }
        customUrlField.setError(null)
        val typed = dev.murmur.data.CustomModelsKey.typedOnly(customKeyField.text.toString())
        if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) {
            customResult.show(CloudPage.KEY_FOR_ANOTHER_ADDRESS, Tone.WARN); return
        }
        customResult.show("Connecting to the AI server…")
        thread(name = "custom-models") {
            val m = ownModels(url, typed)
            runOnUiThread { if (alive()) ownServerTested(url, typed, m) }
        }
    }

    /** `GET {url}/models` (blocking), for Test connection and the quiet check (D207). */
    internal fun ownModels(url: String, typed: String?): dev.murmur.core.CustomModels {
        // A keyless call would only get a 401 that hides why.
        if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) return dev.murmur.core.CustomModels(error = CloudPage.KEY_FOR_ANOTHER_ADDRESS)
        val m = runCatching { app.engine.customCleanupModels(url, typed) }
            .getOrElse { dev.murmur.core.CustomModels(error = "error", message = it.javaClass.simpleName) }
        m.error?.let { app.debugLog.event("custom_models", "error=$it") }
        return m
    }

    /**
     * A test answered. On success, and only while the field still holds the tested address, the
     * address and model are saved, after a typed key: when the phone can't store that one, the old
     * address and its key stay as they were. The badge counts a result only for the saved address:
     * a failed test of a new one leaves it as it was.
     */
    internal fun ownServerTested(url: String, typed: String?, m: dev.murmur.core.CustomModels) {
        val line = CloudText.customModelsLine(m)
        customResult.show(line, if (m.error != null) Tone.BAD else if (m.models.isEmpty()) Tone.WARN else Tone.OK)
        if (m.error != null) {
            val saved = app.dev.load().cloud.customCleanup
            if (typed == null && LiteLLM.normalizeBaseUrl(saved.baseUrl) == url) app.engineTests.record(OWN_AI, ownSetup(), false, line, m.error)
            refresh(); return
        }
        if (CloudInput.baseUrl(customUrlField.text).value != url) {
            customResult.show("$line. The address changed: test again.", Tone.WARN); return
        }
        // The organization's setup may have saved its AI server and key while the test ran.
        if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) {
            customResult.show(CloudPage.KEY_FOR_ANOTHER_ADDRESS, Tone.WARN); return
        }
        proxyModels = m.models
        addressEdited = false
        try {
            if (typed != null) { app.cloudKeys.set(LiteLLM.ID, typed, url); app.engine.keyChanged(LiteLLM.ID) }
            change { CloudPage.ownServerTested(it, url, m.models, System.currentTimeMillis()) }
        } catch (e: Exception) {
            customResult.show("Could not store the key on this phone (${e.javaClass.simpleName}).", Tone.BAD); return
        }
        if (typed != null) customKeyField.setText("")
        app.engineTests.record(OWN_AI, ownSetup(), true)
        val now = app.dev.load()
        refresh()
        when {
            CloudPage.customMissing(now.cloud.customCleanup) != null -> pickCustomModel()
            Engine.OWN_AI !in now.functions.values -> customResult.show("$line. Saved. Pick it in Functions to use it.", Tone.OK)
        }
    }

    // =====================================================================================
    // OpenRouter: the key and the consents (formerly the cloud page's API KEY card)
    // =====================================================================================

    private lateinit var keyField: EditText
    private lateinit var keyResult: DevUi.Result

    private fun LinearLayout.openRouterCard() = with(ui) {
        sectionLabel("OPENROUTER")
        card {
            val head = header(OpenRouter.NAME, R.drawable.ic_dev_cloud)
            val keyLine = infoRow("Stored key")
            keyField = secretRow(
                "OpenRouter API key", "", "From openrouter.ai/keys.",
                "API key", onEdit = {}, clearLabel = "Clear", onClear = { confirmClearKey() },
            ).edit
            chipRow(
                chip("Save key") { saveKey() }.apply { contentDescription = "Save the API key" },
                chip("Test") { checkKey() }.apply { contentDescription = "Test the stored API key with OpenRouter" },
            )
            val consent = infoRow("Consent")
            refreshers += {
                val d = app.dev.load()
                keyLine.text = app.cloudKeys.masked(OpenRouter.ID)
                consent.text = CloudPage.consentLine(d.cloud.stt.consentAtMs, d.cloud.stt.consentOk, "speech-to-text", ::date) + "\n" +
                    CloudPage.consentLine(d.cloud.cleanup.consentAtMs, d.cloud.cleanup.consentOk, "cleanup", ::date)
                val setup = openRouterSetup()
                head.show(
                    OpenRouter.NAME, badge(Engine.OPENROUTER),
                    if (app.cloudKeys.has(OpenRouter.ID)) "Key saved" else "Paste a key, then Save key",
                    app.engineTests.cause(OpenRouter.NAME, setup),
                )
            }
        }
        keyResult = result()
        card {
            val more = navRow(R.drawable.ic_dev_route, MODELS_AND_LIMITS) { startActivity(modelsAndLimits(this@EnginesActivity)) }
            refreshers += {
                val u = dev.murmur.data.CloudUsage.decode(app.engine.router()?.cloudUsageJson() ?: app.dev.cloudUsageJson)
                more.setSubtitle(SettingsSummary.openRouter(app.cloudKeys.has(OpenRouter.ID), u))
            }
        }
    }

    private fun saveKey() {
        val k = keyField.text.toString().trim()
        if (k.isEmpty()) { keyResult.show("Paste the key first.", Tone.BAD); return }
        try {
            app.cloudKeys.set(OpenRouter.ID, k)
        } catch (e: Exception) {
            // Keystore unavailable (never the key in the message).
            keyResult.show("Could not store the key on this phone (${e.javaClass.simpleName}).", Tone.BAD); return
        }
        app.engine.keyChanged(OpenRouter.ID)
        app.engineTests.forget(OpenRouter.NAME)
        keyField.setText("")
        keyResult.show("Key saved on this phone.", Tone.OK)
        refresh()
    }

    private fun confirmClearKey() {
        if (!app.cloudKeys.has(OpenRouter.ID)) { keyField.setText(""); return }
        ui.confirm("Delete the API key?", "OpenRouter stops until you add a key.", "Delete", onYes = {
            app.cloudKeys.remove(OpenRouter.ID)
            app.engine.keyChanged(OpenRouter.ID)
            app.engineTests.forget(OpenRouter.NAME)
            keyField.setText("")
            keyResult.show("Key deleted from this phone.")
            refresh()
        })
    }

    private fun checkKey() {
        val r = app.engine.router() ?: run { keyResult.show("The speech engine is not loaded yet; try again in a moment.", Tone.BAD); return }
        if (!app.cloudKeys.has(OpenRouter.ID)) { keyResult.show("No key stored: paste one and tap Save key.", Tone.BAD); return }
        keyResult.show("Checking the key with OpenRouter…")
        val setup = openRouterSetup()
        val started = System.currentTimeMillis()
        thread(name = "or-key-info") {
            val k = keyCheck(r)
            checks.keyResult(setup, started, k)
            runOnUiThread {
                if (alive()) { keyResult.show(DevText.keyInfo(k), if (k.error == null) (if (k.warnNoLimit) Tone.WARN else Tone.OK) else Tone.BAD); refresh() }
            }
        }
    }

    /** OpenRouter's key info (`GET /api/v1/key`: free, never a completion), blocking; Test and the quiet check (D207) share it. */
    private fun keyCheck(r: NativeMurmurCore): dev.murmur.core.CloudKeyInfo {
        val k = runCatching { r.cloudKeyInfo() }.getOrElse { dev.murmur.core.CloudKeyInfo(error = "error") }
        k.limitRemaining?.let { rem -> app.debugLog.event("cloud_key_info", "limit_remaining=$rem usage_monthly=${k.usageMonthly}") }
        return k
    }

    // ---- small dialogs ----

    private fun textDialog(title: String, value: String, hint: String, type: Int, help: String, parse: (String) -> String?, onOk: (String) -> Unit) {
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(ui.dp(20), ui.dp(8), ui.dp(20), 0) }
        val edit = EditText(this).apply { setText(value); this.hint = hint; inputType = type; isSingleLine = true; minHeight = ui.dp(48) }
        val err = TextView(this).apply { textSize = 13f; setTextColor(ui.p.danger); text = help }
        box.addView(edit); box.addView(err)
        val d = AlertDialog.Builder(this).setTitle(title).setView(box)
            .setNegativeButton("Cancel", null).setPositiveButton("Save", null).show()
        d.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
            val e = parse(edit.text.toString())
            if (e != null) { err.text = e; return@setOnClickListener }
            onOk(edit.text.toString()); d.dismiss()
        }
    }

    private fun date(ms: Long) = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms))

    companion object {
        const val TITLE = "Engines"
        const val INTRO = "Where your functions can run."
        const val PHONE = "This phone"
        const val SERVER = "Murmur server"
        const val OWN_AI = "AI server"
        /** D198: its name in Functions' pickers, next to the Murmur server (the Engines row is too narrow). */
        const val OWN_AI_FULL = "AI server (OpenAI-compatible)"
        /** Where a credential used to be: a row that opens this page. */
        const val SET_UP_IN_ENGINES = "Set up in Engines →"
        /** The server CLI command that makes a key (crates/murmur-server `keys add`). */
        const val TOKEN_HELP = "From `murmur-server keys add <name>` on the Murmur server."
        const val CONNECT = "Connect"
        const val CONNECTED = "Connected"
        private const val CONNECTING = "Connecting…"
        private const val KEY_REFUSED = "auth_failed"
        private val NO_ANSWER = setOf("connect_failed", "timeout")
        private const val OTHER_SERVER = "Not saved: another server was set up meanwhile."
        private const val STATE_DRAFT = "server_draft"
        private const val STATE_SERVER = "server_draft_of"
        private const val URL_EXAMPLE = "http://ai.example.lan:4000"
        private const val TYPE_MODEL = "Type a model id…"

        /** The engine ([Engine.wire]) a page opens on; none = the list. */
        const val EXTRA_ENGINE = "engine"
        /** With [Engine.OPENROUTER]: its Models & limits sub-page (the cloud settings). */
        const val EXTRA_CLOUD = "cloud"
        private const val EXTRA_FOR_PLACE = "for_place"
        const val MODELS_AND_LIMITS = "Models & limits"
        private val ICONS = listOf(
            Engine.DEVICE to R.drawable.ic_scr_phone, Engine.SERVER to R.drawable.ic_dev_server,
            Engine.OWN_AI to R.drawable.ic_set_sparkle, Engine.OPENROUTER to R.drawable.ic_dev_cloud,
        )

        fun nameOf(e: Engine) = when (e) {
            Engine.DEVICE -> PHONE
            Engine.SERVER -> SERVER
            Engine.OWN_AI -> OWN_AI
            Engine.OPENROUTER -> OpenRouter.NAME
            Engine.OFF -> TITLE
        }

        fun engineOf(i: Intent): Engine? = i.getStringExtra(EXTRA_ENGINE)?.let { w -> Engine.entries.firstOrNull { it.wire == w && it != Engine.OFF } }

        fun intent(ctx: Context, e: Engine? = null): Intent = Intent(ctx, EnginesActivity::class.java).apply { e?.let { putExtra(EXTRA_ENGINE, it.wire) } }

        /** [e]'s page for a job that will run there: it closes with RESULT_OK once Connect worked. */
        fun forPlace(ctx: Context, e: Engine): Intent = intent(ctx, e).putExtra(EXTRA_FOR_PLACE, true)

        fun open(ctx: Context, e: Engine? = null) = ctx.startActivity(intent(ctx, e))

        /** OpenRouter › Models & limits: the cloud settings. */
        fun modelsAndLimits(ctx: Context): Intent = intent(ctx, Engine.OPENROUTER).putExtra(EXTRA_CLOUD, true)
    }
}
