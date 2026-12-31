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
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HostRules
import dev.murmur.data.LiteLLM
import dev.murmur.data.OpenRouter
import dev.murmur.data.ServerAddress
import dev.murmur.data.ServerHealth
import dev.murmur.data.cleanupInUse
import dev.murmur.data.speechInUse
import kotlin.concurrent.thread

/**
 * Settings → Engines (D167, D174, D193; Windows' Engines page): where the functions can run, each set
 * up once. The page is a compact list (icon, name, status: Not set up / Checking… / Not tested / Connected /
 * Ready / Error; D207: opening it checks each set-up engine quietly); a row opens that engine's page ([EXTRA_ENGINE], same activity) with its status badge and
 * everything it needs:
 *   This phone          the speech and AI models on it ([PhonePage])
 *   Murmur server         address (its scheme sets TLS, with the port), key (secret), Connect; with an
 *                       admin key (D39) Users & keys; pin, models in use and time limits under More
 *   AI server           address, key, Connect (saves both and picks the model), model (D52, D121)
 *   OpenRouter          key, Connect, then its models, budget and privacy ([CloudSection])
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
    private var phone: PhonePage? = null
    /** The job whose "Runs on" opened this page. */
    private val job get() = intent.getStringExtra(EXTRA_FOR_JOB)?.let { w -> Fn.entries.firstOrNull { it.wire == w } }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        engine = engineOf(intent)
        title = if (engine == Engine.DEVICE) MODELS else engine?.let(::nameOf) ?: TITLE
        ui = DevUi(this)
        app.migrateCloud()
        draft = DevDraft.of(app.dev.load(), DevPages.Page.SERVER)
        render()
        backCallback = OnBackInvokedCallback { confirmLeave() }.also {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, it)
        }
        @Suppress("DEPRECATION")
        val kept = lastNonConfigurationInstance as? Kept
        // Only over the server they were typed for: the key in the form is the stored one's.
        savedInstanceState?.takeIf { it.getString(STATE_SERVER) == savedServer() }?.let { restoreDraft(it, kept) }
        validate()
        // The answer went to the page before the rotation: ask again, with the saved address in its field.
        if (kept?.connecting == true) {
            refresh()
            when (engine) {
                Engine.SERVER -> connect()
                Engine.OWN_AI -> testCustom()
                Engine.OPENROUTER -> connectOpenRouter()
                else -> Unit
            }
        }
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
        phone?.resume()
        quietCheck()
        if (engine == Engine.OWN_AI) main.postDelayed(prefillPoll, 2_000)
    }

    /** Backgrounding (home, recents, another app to copy a token from) saves valid server edits, unless [held]. */
    override fun onPause() {
        phone?.pause()
        main.removeCallbacks(prefillPoll)
        main.removeCallbacks(quietPoll)
        super.onPause()
        validate()
        if (!held && draft.onLeave() == DevDraft.Leave.SAVE) onSave("Server settings saved")
    }

    /** Edits that aren't saved outlive a process death too (never a key: it is a secret). */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(STATE_SERVER, savedServer())
        if (engine == Engine.OWN_AI && ownAddressTyped()) outState.putStringArray(STATE_DRAFT, arrayOf(customUrlField.text))
        if (!draft.dirty) return
        outState.putStringArray(STATE_DRAFT, readFields())
        outState.putBoolean(STATE_KEY_TYPED, draft.draft.token != draft.saved.token)
        unanswered?.let { outState.putStringArray(STATE_UNANSWERED, arrayOf(it.host, it.port)) }
    }

    /** What only a rotation keeps, in memory: the typed [key], whose address [filled] it, and that Connect was [connecting]. */
    private class Kept(val key: String, val filled: Pair<ServerAddress.Parts, String>?, val connecting: Boolean)

    @Deprecated("Deprecated in Java")
    override fun onRetainNonConfigurationInstance(): Any? = when (engine) {
        Engine.SERVER -> Kept(token.text, filled, connecting)
        Engine.OWN_AI -> Kept(customKeyField.text, null, connecting)
        Engine.OPENROUTER -> Kept(keyField.text, null, connecting)
        else -> null
    }

    private fun restoreDraft(b: Bundle, kept: Kept?) {
        val typed = b.getStringArray(STATE_DRAFT)
        if (engine == Engine.OWN_AI) { typed?.let { customUrlField.text = it[0] }; kept?.let { customKeyField.text = it.key } }
        if (engine == Engine.OPENROUTER) kept?.let { keyField.text = it.key }
        if (engine != Engine.SERVER) return
        restoreFields(typed ?: return)
        unanswered = b.getStringArray(STATE_UNANSWERED)?.let { (host, port) -> ServerAddress.Parts(host, port) }
        val key = kept?.key
        val moved = ServerAddress.parse(address.text, draft.saved.address) != draft.saved.address
        // The key typed for another address is gone: the saved server's must not go there in its place.
        if (key != null) token.text = key else if (moved && b.getBoolean(STATE_KEY_TYPED)) token.text = ""
        filled = kept?.filled
    }

    /** The saved address this page's edits are over. */
    private fun savedServer() = if (engine == Engine.OWN_AI) app.dev.load().cloud.customCleanup.baseUrl else draft.saved.run { "$host:$port" }

    private fun refresh() { for (r in refreshers) r() }

    private fun alive() = !isFinishing && !isDestroyed

    private fun render() = with(ui) {
        screen(header = { topBar(title.toString(), DevUi.TopNav.BACK, onNav = ::confirmLeave) }) {
            when (engine) {
                null -> list()
                Engine.DEVICE -> PhonePage(this@EnginesActivity, ui).also { p -> p.render(this); refreshers += p::refresh; phone = p }
                Engine.SERVER -> serverCard()
                Engine.OWN_AI -> ownAiCard()
                Engine.OPENROUTER -> openRouterCard()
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
        override fun keyInfo() = keyCheck(null)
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

    /**
     * Back: valid Murmur server edits are saved on the way out. [held] ones, ones that cannot be saved yet, and what
     * was typed for another place are asked about: only Connect saves those.
     */
    private fun confirmLeave() {
        if (engine == Engine.OWN_AI) {
            val key = dev.murmur.data.CustomModelsKey.typedOnly(customKeyField.text)
            if (key == null && !ownAddressTyped()) return finish()
            val url = CloudInput.baseUrl(customUrlField.text)
            return url.value?.let { askLeave { saveCustom(it, key, emptyList()) } } ?: askDiscard().also { customUrlField.setError(url.error) }
        }
        if (engine == Engine.OPENROUTER) {
            val key = keyField.text.trim()
            return if (key.isEmpty()) finish() else askLeave { saveKey(key) }
        }
        validate()
        when (draft.onLeave()) {
            DevDraft.Leave.CLOSE -> finish()
            DevDraft.Leave.SAVE -> if (held) askLeave { onSave(); true } else { onSave(); finish() }
            DevDraft.Leave.ASK -> { showErrors(); askDiscard() }
        }
    }

    /** [save] false: it couldn't, and the page says why. */
    private fun askLeave(save: () -> Boolean) {
        AlertDialog.Builder(this).setTitle("Not connected. Save anyway?")
            .setNegativeButton("Discard") { _, _ -> finish() }
            .setPositiveButton("Save anyway") { _, _ -> if (save()) finish() }.show()
    }

    private fun askDiscard() {
        AlertDialog.Builder(this).setTitle("Discard changes?")
            .setMessage("Some server values are not valid yet, so your changes can't be saved.")
            .setNegativeButton("Keep editing", null)
            .setPositiveButton("Discard") { _, _ -> finish() }.show()
    }

    // =====================================================================================
    // A place's first line: what its last test said
    // =====================================================================================

    private lateinit var status: TextView
    /** Connect is asking the place. */
    private var connecting = false

    private fun LinearLayout.statusLine() = with(ui) {
        status = note("").apply { visibility = View.GONE; accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
    }

    private lateinit var connectButton: View
    private lateinit var checkButton: View

    /** The page's main step, [go]; once connected an outlined [CHECK] stands in its place ([settled]). */
    private fun LinearLayout.connectButton(place: String, go: () -> Unit) = with(ui) {
        connectButton = action(CONNECT, DevUi.Style.PRIMARY, go).apply { contentDescription = "Connect to $place" }
        checkButton = action(CHECK, onClick = go).apply { contentDescription = "Check the connection to $place"; visibility = View.GONE }
    }

    /** [yes]: connected, and nothing was typed since. */
    private fun settled(yes: Boolean) {
        connectButton.visibility = if (yes) View.GONE else View.VISIBLE
        checkButton.visibility = if (yes) View.VISIBLE else View.GONE
    }

    private fun say(text: String, tone: Tone) {
        val said = if (connecting) CONNECTING else text
        // Its height stays while you type, so the fields below don't move.
        if (said.isEmpty()) { if (status.visibility == View.VISIBLE) status.visibility = View.INVISIBLE; return }
        if (status.text.toString() != said) status.text = said
        status.setTextColor(if (connecting || tone == Tone.NEUTRAL) ui.p.muted else if (tone == Tone.OK) ui.p.ok else ui.p.danger)
        status.visibility = View.VISIBLE
    }

    /** The last test of [e]'s saved [setup], under [name] in the tests; a refused key says so under [key]. */
    private fun sayTested(e: Engine, name: String, setup: String, key: DevUi.FieldRow) {
        val ok = tests.result(name, setup)
        val error = tests.error(name, setup, System.currentTimeMillis())
        // What is typed there has its own answer.
        if (key.text.isEmpty()) key.setError(if (error == KEY_REFUSED && !connecting) KEY_NOT_ACCEPTED else null)
        when {
            ok == true -> say(CONNECTED, Tone.OK)
            ok == null || error == KEY_REFUSED -> say("", Tone.NEUTRAL)
            // The cause names what a short sentence can't (a certificate, no credits).
            else -> say(error?.takeIf { EngineStatus.short(it) != "error" }?.let { EngineStatus.sentence(e, it) } ?: tests.cause(name, setup).orEmpty(), Tone.BAD)
        }
    }

    private fun askSaveAnyway(save: () -> Unit) {
        AlertDialog.Builder(this).setTitle("No answer. Save anyway?")
            .setNegativeButton("Keep editing", null).setPositiveButton("Save") { _, _ -> save() }.show()
    }

    /** Opened from a job's "Runs on": it moves there now, unless something it needs is still missing. */
    private fun placed() {
        if (Functions.missing(app.dev.load(), app.functionsSetup(), job ?: return, engine ?: return) == null) { setResult(RESULT_OK); finish() }
    }

    // =====================================================================================
    // Murmur server (murmur-server): the form formerly on Server & diagnostics → Server
    // =====================================================================================

    private lateinit var draft: DevDraft
    /** The address Connect asked last, until that server took it. */
    private var unanswered: ServerAddress.Parts? = null
    /** The key [connected] put in the form and the address it is for: no other one gets it. */
    private var filled: Pair<ServerAddress.Parts, String>? = null
    /** Edits that point at [unanswered]: only "Save anyway" saves them. */
    private val held get() = draft.draft.let { d -> d.address == unanswered && draft.saved.let { listOf(it.host, it.port, it.pin, it.token) } != listOf(d.host, d.port, d.pin, d.token) }
    private lateinit var address: DevUi.FieldRow
    private lateinit var plaintext: TextView
    private lateinit var pin: DevUi.FieldRow
    private lateinit var token: DevUi.FieldRow
    private lateinit var connectTimeout: DevUi.FieldRow
    private lateinit var commitTimeout: DevUi.FieldRow
    private lateinit var more: DevUi.Expander
    private var usersKeys: UsersKeysActivity.Entry? = null
    private lateinit var speechInUse: TextView
    private lateinit var cleanupInUse: TextView
    private val fieldRows = HashMap<Field, DevUi.FieldRow>()

    private fun LinearLayout.serverCard() = with(ui) {
        val s = app.dev.load()
        val edit = { if (fieldRows.isNotEmpty()) validate(); Unit }
        statusLine()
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
        connectButton("the Murmur server", ::connect)
        refreshers += OrgSetupActivity.entry(this@EnginesActivity, ui, this@serverCard)
        // D39: only for an admin key (saved settings); hidden otherwise and in the local flavour.
        usersKeys = UsersKeysActivity.entry(this@EnginesActivity, ui, this@serverCard)
        card {
            more = expandRow(null, "More", "") {
                if (s.tlsPinSha256.isEmpty()) pinRow()
                speechInUse = infoRow("Speech model in use")
                cleanupInUse = infoRow("AI model in use")
                connectTimeout = fieldRow("Time limit to connect (seconds)", Seconds.show(s.connectTimeoutMs.toString()), SECONDS, help = "$CONNECT_RANGE; usually ${Seconds.show(DevSettings.DEFAULT_CONNECT_TIMEOUT_MS.toString())}", onEdit = edit)
                commitTimeout = fieldRow("Time limit for the text (seconds)", Seconds.show(s.commitTimeoutBaseMs.toString()), SECONDS, help = TEXT_RANGE, onEdit = edit)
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
            connectTimeoutMs = Seconds.ms(connectTimeout.text), commitTimeoutBaseMs = Seconds.ms(commitTimeout.text),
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
        filled?.let { (at, key) ->
            if (ServerAddress.parse(address.text, draft.saved.address) != at) { filled = null; if (token.text == key) token.text = "" }
        }
        draft = draft.edit { readViews(this) }
        val r = draft.result()
        for ((f, row) in fieldRows) row.setError(r.errors[f])
        if (Field.CONNECT_TIMEOUT in r.errors) connectTimeout.setError("$CONNECT_RANGE seconds.")
        if (Field.COMMIT_TIMEOUT in r.errors) commitTimeout.setError("$TEXT_RANGE seconds.")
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
        settled(h?.ok == true && !draft.dirty)
        say(h?.let(::words).orEmpty(), if (h?.ok == true) Tone.OK else Tone.BAD)
        val needsKey = if (typed != null && typed.token.isEmpty() && h?.ok == true) job?.takeIf { Functions.missing(typed, app.functionsSetup(), it, Engine.SERVER) != null } else null
        if (typed != null) token.setError(when {
            connecting -> null
            needsKey != null -> "${needsKey.title} needs a key on the Murmur server."
            h?.error != KEY_REFUSED -> null
            typed.token.isEmpty() -> "This server asks for a key."
            else -> KEY_NOT_ACCEPTED
        })
        for ((row, text) in listOf(speechInUse to h.speechInUse(), cleanupInUse to h.cleanupInUse())) {
            row.text = text.orEmpty()
            (row.parent as View).visibility = if (text == null) View.GONE else View.VISIBLE
        }
    }

    /** A test of the server in words; a refused key says so under its own field. */
    private fun words(h: HealthReport): String = when {
        h.ok -> CONNECTED
        h.error == KEY_REFUSED -> ""
        h.error == "cert_untrusted" -> EngineStatus.sentence(Engine.SERVER, "cert_untrusted") + h.message?.let { "\n$it" }.orEmpty()
        h.error in NO_ANSWER || h.error == "proto_mismatch" || h.error == "busy" -> EngineStatus.sentence(Engine.SERVER, h.error!!).orEmpty()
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
        for ((row, v) in listOf(pin to d.pin, token to d.token)) if (row.text != v) row.text = v
        // "2." is on its way to 2.5.
        for ((row, v) in listOf(connectTimeout to d.connectTimeoutMs, commitTimeout to d.commitTimeoutBaseMs)) if (Seconds.ms(row.text) != v) row.text = Seconds.show(v)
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
        filled = null
        if (unanswered == draft.saved.address) unanswered = null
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
        if (draft.dirty) unanswered = draft.draft.address
        probe(s) { h -> connecting = false; connected(s, h) }
        validate()
    }

    /** The server in the fields answered Connect with [h]. */
    internal fun connected(s: DevSettings, h: HealthReport) {
        val now = validate().settings
        // Typed on meanwhile: this answer is about another server or key.
        if (now == null || !ServerHealth.sameServer(now, s)) return
        unanswered = if (h.ok || !draft.dirty) null else draft.draft.address
        when {
            h.ok -> {
                if (draft.dirty) onSave(null)
                placed()
            }
            // The phone may still have this server's key from before another one was set (D228).
            h.error == KEY_REFUSED && s.token.isEmpty() -> app.dev.hiddenToken(s.host, s.port).takeIf { it.isNotEmpty() }?.let {
                token.text = it
                filled = draft.draft.address to it
                connect()
            }
            h.error in NO_ANSWER && draft.dirty -> askSaveAnyway { if (draft.dirty) onSave(null) }
        }
    }

    /** Probe [s] (the saved server, or the form's unsaved values) off the UI thread. */
    private fun probe(s: DevSettings, then: (HealthReport) -> Unit) {
        thread(name = "engines-probe") {
            val h = runCatching { askServer(app, s.effective()) }.getOrElse { HealthReport(ok = false, error = "error", message = it.message) }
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
    private lateinit var customKeyField: DevUi.FieldRow
    /** What Connect said that isn't the saved server's state (a key for another address); until the next try. */
    private var customSaid: Pair<String, Tone>? = null
    /** D121: the user typed in the address field on this page: nothing refills it. */
    private var addressEdited = false
    private var quiet = false
    private val ownModel by lazy { OwnModelPicker(this, ui, ::setCustomModel) }
    /** The saved AI server's address while its last test worked. */
    private var ownConnected: String? = null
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
        statusLine()
        card {
            var http: TextView? = null
            item {
                customUrlField = fieldRow(
                    "Address", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI,
                    "OpenAI-compatible, e.g. LiteLLM", hint = URL_EXAMPLE,
                ) {
                    if (!quiet) addressEdited = true
                    settleOwn()
                    http?.visibility = if (customUrlField.text.trim().startsWith("http://", ignoreCase = true)) View.VISIBLE else View.GONE
                }
                http = tv(CloudText.HTTP_WARNING, TypeScale.META, p.danger).apply { setPadding(dp(20), 0, dp(20), dp(12)); visibility = View.GONE }.also(::addView)
            }
            item { customKeyField = secretRow("Key", "", OWN_KEY_HELP, "server key", onEdit = ::settleOwn, onClear = { confirmClearCustomKey() }) }
            imeChain(customUrlField, customKeyField)
        }
        connectButton("the AI server", ::testCustom)
        card {
            val model = namedValue(this, "Model", "") { ownModel.open() }
            refreshers += {
                val d = app.dev.load()
                val c = d.cloud.customCleanup
                prefill(c.baseUrl)
                model(c.model.ifEmpty { "Not set" })
                savedKey(customKeyField, LiteLLM.ID, OWN_KEY_HELP)
                sayTested(Engine.OWN_AI, OWN_AI, ownSetup(d), customKeyField)
                customSaid?.let { (text, tone) -> say(text, tone) }
                ownConnected = LiteLLM.normalizeBaseUrl(c.baseUrl)?.takeIf { tests.result(OWN_AI, ownSetup(d)) == true }
                settleOwn()
            }
        }
    }

    private fun settleOwn() {
        // The first field is filled before there is a button.
        if (!::connectButton.isInitialized) return
        settled(ownConnected != null && CloudInput.baseUrl(customUrlField.text).value == ownConnected && customKeyField.text.isBlank())
    }

    /** The line under a key field: the saved key, masked, else [help]. */
    private fun savedKey(f: DevUi.FieldRow, id: String, help: String) { f.help.text = if (app.cloudKeys.has(id)) "Saved: ${app.cloudKeys.masked(id)}" else help }

    /** The address field from the saved or recommended address ([CloudPage.ownAddressValue]); a non-blocking status read. */
    private fun prefill(saved: String) {
        val recommended = app.engine.router()?.cleanupStatus()?.serverAiUrl
        CloudPage.ownAddressValue(saved, addressEdited, recommended)?.let { v -> if (customUrlField.text != v) quietly { customUrlField.text = v } }
    }

    /** An address was typed here and it isn't the saved one. */
    private fun ownAddressTyped() = addressEdited &&
        (CloudInput.baseUrl(customUrlField.text).value ?: customUrlField.text.trim()) != (LiteLLM.normalizeBaseUrl(app.dev.load().cloud.customCleanup.baseUrl) ?: "")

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

    private fun setCustomModel(id: String) {
        change { CloudPage.withCustom(it) { copy(model = id) } }
        // Connect worked but had no model to pick.
        if (tests.result(OWN_AI, ownSetup()) == true) placed()
    }

    private fun confirmClearCustomKey() {
        if (!app.cloudKeys.has(LiteLLM.ID)) { customKeyField.text = ""; return }
        ui.confirm("Delete the server key?", "Requests then go without a key.", "Delete", onYes = {
            app.cloudKeys.remove(LiteLLM.ID)
            app.engine.keyChanged(LiteLLM.ID)
            customKeyField.text = ""
            // Without that key the address is the consent again (D121).
            change { CloudPage.implyOwnServerConsent(it, keySaved = false, System.currentTimeMillis()) }
        })
    }

    /**
     * D121 Connect: `GET {base}/models` off the main thread with the typed key, else the
     * stored one only for its own host (the router lends it; another host gets
     * [CloudPage.KEY_FOR_ANOTHER_ADDRESS] and no request). When it answers, the address and a typed
     * key are saved and the model picked from its list ([CloudPage.ownServerTested]).
     */
    private fun testCustom() {
        val parsed = CloudInput.baseUrl(customUrlField.text)
        val url = parsed.value ?: run { customUrlField.setError(parsed.error); return }
        customUrlField.setError(null)
        val typed = dev.murmur.data.CustomModelsKey.typedOnly(customKeyField.text)
        if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) return sayCustom(CloudPage.KEY_FOR_ANOTHER_ADDRESS, Tone.BAD)
        connecting = true
        sayCustom("", Tone.NEUTRAL)
        thread(name = "custom-models") {
            val m = ownModels(url, typed)
            runOnUiThread { if (alive()) { connecting = false; ownServerTested(url, typed, m) } }
        }
    }

    private fun sayCustom(text: String, tone: Tone) { customSaid = text to tone; say(text, tone) }

    internal fun ownModels(url: String, typed: String?) = ownModels(app, url, typed)

    /**
     * The server at [url] answered with [m]. Only while the fields still hold that address and key, the address and model
     * are saved, after a typed key: when the phone can't store that one, the old address and its key stay as they
     * were. Without an answer it asks first. The saved address's own state is counted only for itself.
     */
    internal fun ownServerTested(url: String, typed: String?, m: dev.murmur.core.CustomModels) {
        customSaid = null
        customKeyField.setError(null)
        val changed = CloudInput.baseUrl(customUrlField.text).value != url || dev.murmur.data.CustomModelsKey.typedOnly(customKeyField.text) != typed
        if (m.error != null) {
            val saved = typed == null && LiteLLM.normalizeBaseUrl(app.dev.load().cloud.customCleanup.baseUrl) == url
            if (saved) tests.record(OWN_AI, ownSetup(), false, CloudText.customModelsLine(m), m.error)
            refresh()
            when {
                saved || changed -> Unit
                m.error == KEY_REFUSED -> customKeyField.setError(if (typed == null) "This server asks for a key." else KEY_NOT_ACCEPTED)
                else -> {
                    sayCustom(if (EngineStatus.short(m.error) == "error") CloudText.customModelsLine(m) else EngineStatus.sentence(Engine.OWN_AI, m.error).orEmpty(), Tone.BAD)
                    if (m.error in NO_ANSWER) askSaveAnyway { saveCustom(url, typed, emptyList()) }
                }
            }
            return
        }
        // Typed on meanwhile: this answer is about another address or key.
        if (changed) return refresh()
        if (!saveCustom(url, typed, m.models)) return
        ownModel.models = m.models
        tests.record(OWN_AI, ownSetup(), true)
        refresh()
        placed()
        if (!isFinishing && CloudPage.customMissing(app.dev.load().cloud.customCleanup) != null) ownModel.open()
    }

    /** False: nothing was saved. */
    private fun saveCustom(url: String, typed: String?, models: List<String>): Boolean {
        // The organization's setup may have saved its AI server and key while the test ran.
        if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) { sayCustom(CloudPage.KEY_FOR_ANOTHER_ADDRESS, Tone.BAD); return false }
        try {
            if (typed != null) { app.cloudKeys.set(LiteLLM.ID, typed, url); app.engine.keyChanged(LiteLLM.ID) }
        } catch (e: Exception) {
            sayCustom("Could not store the key on this phone (${e.javaClass.simpleName}).", Tone.BAD); return false
        }
        addressEdited = false
        customSaid = null
        if (typed != null) customKeyField.text = ""
        change { CloudPage.ownServerTested(it, url, models, System.currentTimeMillis()) }
        return true
    }

    // =====================================================================================
    // OpenRouter: the key; its models, budget and privacy are [CloudSection]'s
    // =====================================================================================

    private lateinit var keyField: DevUi.FieldRow

    private fun LinearLayout.openRouterCard() = with(ui) {
        statusLine()
        card { item { keyField = secretRow("API key", "", OPENROUTER_KEY_HELP, "API key", onEdit = ::settleKey, onClear = { confirmClearKey() }) } }
        connectButton("OpenRouter", ::connectOpenRouter)
        refreshers += {
            savedKey(keyField, OpenRouter.ID, OPENROUTER_KEY_HELP)
            sayTested(Engine.OPENROUTER, OpenRouter.NAME, openRouterSetup(), keyField)
            val ok = tests.result(OpenRouter.NAME, openRouterSetup())
            keyWorks = ok == true
            settleKey()
            val budget = CloudText.budgetReached(CloudSection.usage(app), app.dev.load().cloud)
            val credit = tests.credit(OpenRouter.NAME, openRouterSetup())
            when {
                ok == false -> Unit
                budget != null -> say(budget, Tone.BAD)
                credit != null -> CloudText.credit(credit)?.let { say(it, if (credit > 0) Tone.OK else Tone.BAD) }
            }
        }
        CloudSection(this@EnginesActivity, ui, ::refresh).also { c -> c.render(this@openRouterCard); refreshers += c::refresh }
    }

    /** The saved key's last test worked. */
    private var keyWorks = false
    private fun settleKey() { if (::connectButton.isInitialized) settled(keyWorks && keyField.text.isBlank()) }

    /** Asks OpenRouter about the typed key, else the saved one; a typed key is saved only by what it says ([openRouterAnswered]). */
    private fun connectOpenRouter() {
        val typed = keyField.text.trim().ifEmpty { null }
        if (typed == null && !app.cloudKeys.has(OpenRouter.ID)) return keyField.setError("Paste the key first.")
        keyField.setError(null)
        connecting = true
        say("", Tone.NEUTRAL)
        thread(name = "or-key-info") {
            val k = keyCheck(typed)
            runOnUiThread { if (alive()) { connecting = false; openRouterAnswered(typed, k) } }
        }
    }

    /** [k]: what OpenRouter said of the key [typed] (null: the saved one). */
    internal fun openRouterAnswered(typed: String?, k: dev.murmur.core.CloudKeyInfo) {
        fun record() = tests.record(OpenRouter.NAME, openRouterSetup(), k.error == null, DevText.keyInfo(k), k.error, credit = k.limitRemaining)
        val answered = k.error == null || k.error == "quota_exceeded" || k.error == "busy"
        when {
            typed == null -> record()
            // Typed on meanwhile: this answer is about another key.
            keyField.text.trim() != typed -> Unit
            answered -> { if (!saveKey(typed)) return; record() }
            k.error == KEY_REFUSED -> { refresh(); return keyField.setError(KEY_NOT_ACCEPTED) }
            else -> askSaveAnyway { saveKey(typed) }
        }
        refresh()
        if (k.error == null && keyField.text.isEmpty()) placed()
    }

    /** False: the phone could not store it (never the key in the message). */
    private fun saveKey(k: String): Boolean {
        try {
            app.cloudKeys.set(OpenRouter.ID, k)
        } catch (e: Exception) {
            keyField.setError("Could not store the key on this phone (${e.javaClass.simpleName})."); return false
        }
        app.engine.keyChanged(OpenRouter.ID)
        tests.forget(OpenRouter.NAME)
        keyField.text = ""
        refresh()
        return true
    }

    private fun confirmClearKey() {
        if (!app.cloudKeys.has(OpenRouter.ID)) { keyField.text = ""; return }
        ui.confirm("Delete the API key?", "OpenRouter stops until you add a key.", "Delete", onYes = {
            app.cloudKeys.remove(OpenRouter.ID)
            app.engine.keyChanged(OpenRouter.ID)
            tests.forget(OpenRouter.NAME)
            keyField.text = ""
            refresh()
        })
    }

    /** What OpenRouter says of the key [typed] (null: the saved one), blocking; Connect and the quiet check (D207) share it. */
    private fun keyCheck(typed: String?): dev.murmur.core.CloudKeyInfo {
        val k = runCatching { askOpenRouter(typed ?: app.cloudKeys.get(OpenRouter.ID).orEmpty()) }.getOrElse { dev.murmur.core.CloudKeyInfo(error = "error") }
        k.limitRemaining?.let { rem -> app.debugLog.event("cloud_key_info", "limit_remaining=$rem usage_monthly=${k.usageMonthly}") }
        return k
    }

    companion object {
        const val TITLE = "Engines"
        const val INTRO = "Where your functions can run."
        const val PHONE = "This phone"
        const val MODELS = "Models on this phone"
        const val SERVER = "Murmur server"
        const val OWN_AI = "AI server"
        /** Its name among a job's places. */
        const val OWN_AI_FULL = OWN_AI
        const val TOKEN_HELP = "You get this with the address."
        const val CONNECT = "Connect"
        const val CHECK = "Check connection"
        const val CONNECTED = "Connected"
        private const val CONNECTING = "Connecting…"
        private const val KEY_REFUSED = "auth_failed"
        private const val KEY_NOT_ACCEPTED = "This key isn't accepted."
        private const val OPENROUTER_KEY_HELP = "From openrouter.ai/keys."
        private const val OWN_KEY_HELP = "Only if the AI server asks for one."
        private val NO_ANSWER = setOf("connect_failed", "timeout")
        private const val OTHER_SERVER = "Not saved: another server was set up meanwhile."
        private const val STATE_DRAFT = "server_draft"
        private const val STATE_SERVER = "server_draft_of"
        private const val STATE_KEY_TYPED = "server_draft_key_typed"
        private const val STATE_UNANSWERED = "server_draft_unanswered"
        private const val URL_EXAMPLE = "http://ai.example.lan:4000"
        private const val SECONDS = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL
        /** [DevSettingsForm]'s limits. */
        private const val CONNECT_RANGE = "0.1 to 10"
        private const val TEXT_RANGE = "0.5 to 60"

        /** The engine ([Engine.wire]) a page opens on; none = the list. */
        const val EXTRA_ENGINE = "engine"
        private const val EXTRA_FOR_JOB = "for_job"

        /** `GET {url}/models` (blocking), for Connect, the quiet check (D207) and [OwnModelPicker]. */
        internal fun ownModels(app: MurmurApp, url: String, typed: String?): dev.murmur.core.CustomModels {
            // A keyless call would only get a 401 that hides why.
            if (typed == null && app.cloudKeys.aiKeyElsewhere(url)) return dev.murmur.core.CustomModels(error = CloudPage.KEY_FOR_ANOTHER_ADDRESS)
            val m = runCatching { app.engine.customCleanupModels(url, typed) }
                .getOrElse { dev.murmur.core.CustomModels(error = "error", message = it.javaClass.simpleName) }
            m.error?.let { app.debugLog.event("custom_models", "error=$it") }
            return m
        }

        /** The Murmur server's probe. Replaced in JVM tests. */
        @Volatile internal var askServer: (MurmurApp, DevSettings) -> HealthReport = MurmurApp::probeServer

        /**
         * `GET /api/v1/key` (free, never a completion) with this key, on a router of its own: the one that
         * dictates may be busy, still loading, or in need of its own key. Replaced in JVM tests.
         */
        @Volatile internal var askOpenRouter: (String) -> dev.murmur.core.CloudKeyInfo = { key ->
            val r = NativeMurmurCore.routerOpener.open(DevSettings.defaults().routerConfig(), null) as NativeMurmurCore
            try { r.setCloudKey(OpenRouter.ID, key); r.cloudKeyInfo() } finally { r.unload() }
        }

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

        /** [e]'s page for the job [f], which will run there: it closes with RESULT_OK once Connect worked and [f] has all it needs. */
        fun forPlace(ctx: Context, e: Engine, f: Fn): Intent = intent(ctx, e).putExtra(EXTRA_FOR_JOB, f.wire)

        fun open(ctx: Context, e: Engine? = null) = ctx.startActivity(intent(ctx, e))

        /** OpenRouter's models, budget and privacy: on its one page. */
        fun modelsAndLimits(ctx: Context): Intent = intent(ctx, Engine.OPENROUTER)
    }
}

/** The form's milliseconds as the page's seconds and back; what is no number is no milliseconds either (""). */
internal object Seconds {
    fun show(ms: String): String = ms.toLongOrNull()?.let { java.math.BigDecimal.valueOf(it, 3).stripTrailingZeros().toPlainString() }.orEmpty()
    fun ms(seconds: String): String = seconds.trim().replace(',', '.').toDoubleOrNull()?.takeIf(Double::isFinite)?.let { Math.round(it * 1000).toString() }.orEmpty()
}
