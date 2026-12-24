package dev.murmur.admin

import android.os.Build
import android.os.Handler
import android.os.Looper
import dev.murmur.MurmurApp
import dev.murmur.core.AsrEngine
import dev.murmur.core.BlockingCalls
import dev.murmur.data.CloudPage
import dev.murmur.data.CustomCleanupSettings
import dev.murmur.data.DevSettings
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.Functions
import dev.murmur.data.LiteLLM
import dev.murmur.data.OrgSettings
import dev.murmur.data.Settings
import dev.murmur.server.LibraryJson
import dev.murmur.server.LibraryModel
import dev.murmur.server.ListResult
import dev.murmur.server.ModelKind
import dev.murmur.server.Plan
import dev.murmur.server.ServerCatalog
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerInstaller
import dev.murmur.server.ServerModelPages
import dev.murmur.server.ServerSlots
import dev.murmur.server.Slot
import org.json.JSONObject
import java.io.File
import java.util.UUID
import kotlin.concurrent.thread

/** `murmur_ffi::org_api` (JNI_CONTRACT.md "Set up with my organization"): the decisions both apps share. */
object OrgNative {
    /** Replaced in JVM tests. */
    @Volatile var call: (String) -> String = NativeAdmin::nativeOrg

    /** Whether [call] can answer (the library is there). */
    @Volatile var linked: () -> Boolean = NativeAdmin::loaded

    /** `{"do": what, …}`; the answer's `value`. Everything but `split`, `view` and `move_ai` blocks. */
    fun ask(what: String, vararg fields: Pair<String, Any?>): AdminResult<JSONObject> {
        if (what in BLOCKING) BlockingCalls.check("nativeOrg $what")
        if (!linked()) return AdminResult.Err(AdminCode.NOT_IN_BUILD, "The speech engine library is missing.")
        val request = JSONObject().put("do", what)
        for ((k, v) in fields) request.put(k, v ?: JSONObject.NULL)
        val answer = try { call(request.toString()) } catch (e: UnsatisfiedLinkError) {
            return AdminResult.Err(AdminCode.NOT_IN_BUILD, "This build has no organization setup.")
        }
        return AdminJson.decode(answer) { it }
    }

    private val BLOCKING = setOf("connect", "next", "model")
}

/**
 * "Set up with my organization" (D225), the Android twin of `murmur-windows/src/org_setup.rs`: the
 * server's address and one key, and the phone is ready to dictate. Three steps, and one that fails
 * is tried again alone:
 *
 *  1. sign in and save the server, with an AI key the AI server too;
 *  2. the organization setup's settings ([OrgSettings]), once: later changes on the server reach
 *     nobody by themselves;
 *  3. its speech model, from the server's library ([offer]: asked first with its size, D41).
 *
 * One run for the whole app: it goes on while the page is turned or closed. It never holds the
 * typed key ([Form] goes to the worker and is gone), and no consent is given for the person:
 * OpenRouter still asks ([asking]).
 */
class OrgSetup internal constructor(private val app: MurmurApp) {
    enum class Step { CONNECT, SETTINGS, MODEL, DONE }

    /** What the person typed. Not a data class: no key in `toString`. [plainOk] = the address they said yes to without encryption. */
    class Form(val address: String, val key: String, val fingerprint: String, val plainOk: String)

    /** The speech model to download. */
    class Offer(val model: LibraryModel, val plan: Plan)

    /** What is saved: the server's address in one field, whether its setup was applied, the organization's name, a model still to install. */
    data class View(val address: String, val applied: Boolean, val name: String, val modelPending: Boolean)

    /** A step's failure with the line to show. */
    private class Failed(val err: AdminResult.Err) : Exception()

    /** The first step that isn't done. */
    @Volatile var step = Step.CONNECT; private set
    @Volatile var busy = false; private set
    @Volatile var error: AdminResult.Err? = null; private set
    /** Step 2 also replaces settings that were applied before: the person said yes to that. */
    @Volatile var again = false; private set
    /** Murmur already worked here when this run began: replacing its settings asks first. */
    @Volatile var replaces = false; private set
    @Volatile var aiLine = ""; private set
    @Volatile var offer: Offer? = null; private set
    /** Step 2's outcome; null until this process has looked at the setup. */
    @Volatile private var applied: OrgSettings.Applied? = null
    @Volatile private var org = JSONObject()
    @Volatile var asking: List<Functions.Fn> = emptyList(); private set
    @Volatile var notes: List<String> = emptyList(); private set
    val name: String get() = org.optString("name")

    private var begun = false
    private val main = Handler(Looper.getMainLooper())
    /** The open page; called on the main thread after every change. */
    var listener: (() -> Unit)? = null
    private fun changed() { main.post { listener?.invoke() } }

    private val state: String get() = File(app.filesDir, "organization.json").path
    private fun server(d: DevSettings = app.dev.load()) = d.toServerConfigJson()

    /** Reads one small file; null without the native library. */
    fun view(): View? {
        val d = app.dev.load()
        val v = OrgNative.ask("view", "server" to server(d), "host" to d.host, "state" to state) as? AdminResult.Ok ?: return null
        return v.value.run { View(optString("address"), optBoolean("applied"), optString("name"), optBoolean("model_pending")) }
    }

    /** The page opened: a run that is going on, or stopped halfway, goes on; else a new one. [reset]: always a new one. */
    fun open(reset: Boolean) {
        if (busy || (!reset && begun && step != Step.CONNECT && step != Step.DONE)) return
        begin()
        // Setup ended before its model was here.
        if (!reset && view()?.modelPending == true) step = Step.MODEL
    }

    /** After Android ended the app with the page open: go on at [saved]. */
    fun restore(saved: Step, again: Boolean) {
        if (begun) return
        begin()
        // DONE too: what is left to do is worked out again.
        step = minOf(saved, Step.MODEL)
        this.again = again && saved == Step.SETTINGS
    }

    private fun begin() {
        begun = true
        replaces = app.dev.load().serverConfigured || app.engine.phoneSpeechReady()
        startOver()
    }

    /** Another address or key was typed: from the first step. */
    fun startOver() {
        if (busy) return
        step = Step.CONNECT
        error = null; again = false; aiLine = ""; offer = null; applied = null; org = JSONObject(); asking = emptyList(); notes = emptyList()
        changed()
    }

    /**
     * Go on from [step], the steps before it stay done. [form] is needed for the first one;
     * [again]: the person agreed that their settings are replaced.
     */
    fun run(form: Form? = null, again: Boolean = false) {
        if (busy) return
        if (form != null) this.again = again
        busy = true; error = null
        changed()
        thread(name = "org-setup") {
            var going = false
            try {
                if (step == Step.CONNECT) { signIn(form ?: return@thread); step = Step.SETTINGS; changed() }
                if (step == Step.SETTINGS || applied == null) {
                    settings()
                    // Applied: from now on a retry changes nothing.
                    this.again = false
                    step = Step.MODEL
                    changed()
                }
                going = model()
            } catch (e: Failed) {
                failed(e.err)
            } catch (e: Exception) {
                // The class only: a message could quote what was typed.
                failed(AdminResult.Err("", "Setup stopped (${e.javaClass.simpleName}). Try again."))
            } finally {
                if (!going) busy = false
                changed()
            }
        }
    }

    private fun failed(e: AdminResult.Err) {
        app.debugLog.event("org_setup", "${step.name.lowercase()}: ${e.code}: ${e.message}")
        error = e
    }

    private fun fail(line: String): Nothing = throw Failed(AdminResult.Err("", line))

    private fun ask(what: String, vararg fields: Pair<String, Any?>): JSONObject =
        when (val r = OrgNative.ask(what, *fields)) {
            is AdminResult.Ok -> r.value
            is AdminResult.Err -> throw Failed(r)
        }

    // ---- 1 ----

    private fun signIn(form: Form) {
        val saved = app.dev.load()
        val at = ask("split", "address" to form.address)
        if (at.optString("host").isBlank()) fail("Type your organization's server address.")
        val checked = DevSettingsForm.validate(
            DevSettingsForm.Input.of(saved).copy(host = at.getString("host"), port = at.getInt("port").toString(), pin = form.fingerprint, token = ""),
        )
        val to = checked.settings ?: fail(checked.errors.values.first())
        val c = ask(
            "connect",
            "form" to JSONObject().put("address", form.address).put("key", form.key).put("fingerprint", form.fingerprint).put("plain_ok", form.plainOk),
            "to" to server(to), "saved" to server(saved), "state" to state,
            "new_id" to UUID.randomUUID().toString().replace("-", ""),
            "name" to listOf(Build.MANUFACTURER, Build.MODEL).filter { !it.isNullOrBlank() }.joinToString(" ").ifEmpty { "Android" },
        )
        // Read again: the server took its time.
        val d = app.dev.load().copy(
            host = to.host, port = to.port, token = c.getString("token"),
            tlsPinSha256 = if (c.isNull("tls_pin_sha256")) "" else c.getString("tls_pin_sha256"),
        )
        val url = if (c.isNull("ai_url")) null else c.getString("ai_url")
        try {
            if (url != null && c.getBoolean("ai_key")) saveWithKey(d, LiteLLM.normalizeBaseUrl(url) ?: fail("The server's AI address can't be used here. Ask your admin."), form.key.trim())
            else app.dev.save(if (url == null) d else movedAi(d, url))
        } catch (e: java.security.GeneralSecurityException) {
            fail("Could not store the key on this phone (${e.javaClass.simpleName}).")
        } catch (e: java.security.ProviderException) {
            fail("Could not store the key on this phone (${e.javaClass.simpleName}).")
        } finally {
            app.engine.applyDevSettings(app.dev.load())
            app.cloudKeys.get(LiteLLM.ID)?.let { app.engine.setCloudKey(it, LiteLLM.ID) }
        }
        // Another server has another team dictionary.
        app.team.refresh()
        aiLine = c.optString("ai_line")
    }

    /**
     * The AI server at [url] with the key typed for it. Saved in this order so that no key is ever
     * allowed at an address it isn't for, and a save that fails or a crash loses none: the address
     * with no consent, then the key over the old one, then the consent.
     */
    private fun saveWithKey(d: DevSettings, url: String, key: String) {
        app.engine.setCloudKey(null, LiteLLM.ID)
        app.dev.save(CloudPage.withCustom(d) { copy(baseUrl = url, consentHost = "", consentAtMs = 0) })
        app.cloudKeys.set(LiteLLM.ID, key)
        app.dev.save(CloudPage.withCustom(app.dev.load()) { withConsent(System.currentTimeMillis()) })
    }

    /** No key was typed for the AI server at [url]: a saved one stays with the host it was typed for (D121). */
    private fun movedAi(d: DevSettings, url: String): DevSettings {
        val custom = CustomCleanupSettings.fromJson(ask("move_ai", "custom" to d.cloud.customCleanup.toJson(), "url" to url))
        return CloudPage.implyOwnServerConsent(CloudPage.withCustom(d) { custom }, app.cloudKeys.has(LiteLLM.ID), System.currentTimeMillis())
    }

    // ---- 2 ----

    private fun settings() {
        val now = Functions.migrate(app.dev.load(), app.settings.load(), app.functionsSetup())
        val r = ask("next", "server" to server(), "state" to state, "again" to again, "now" to Functions.toJson(now), "runs" to OrgSettings.runs())
        org = r.getJSONObject("setup")
        val s = app.settings.load()
        val done = OrgSettings.apply(app.dev.load(), s, app.functionsSetup(s), org, Functions.fromJson(r.optJSONObject("engines")), System.currentTimeMillis())
        if (r.getBoolean("applies")) {
            save(done.dev, done.settings)
            ask("applied", "server" to server(), "state" to state, "setup" to org)
        }
        applied = done
        notes = done.notes
        asking = done.ask
    }

    private fun save(d: DevSettings, s: Settings) {
        app.dev.save(d)
        app.settings.save(s)
        app.engine.reload()
    }

    /** The person said yes to OpenRouter's consent dialog for [f]. */
    fun allow(f: Functions.Fn) {
        val s = app.settings.load()
        when (val o = Functions.set(app.dev.load(), s, app.functionsSetup(s), f, Functions.Engine.OPENROUTER, confirmed = true, System.currentTimeMillis())) {
            is Functions.Outcome.Done -> { save(o.change.dev, o.change.settings); asking = asking - f }
            is Functions.Outcome.Refused -> error = AdminResult.Err("", o.message)
            is Functions.Outcome.Confirm -> Unit
        }
        changed()
    }

    // ---- 3 ----

    /** True: a download goes on and ends in [ended]. */
    private fun model(): Boolean {
        offer?.let { return download(it) }
        val r = ask("model", "server" to server(), "state" to state)
        if (!r.has("models")) { finish(); return false }
        val all = (LibraryJson.parseList(r.put("ok", true).toString()) as? ListResult.Ok)?.models.orEmpty()
        val m = if (!r.isNull("id")) all.firstOrNull { it.id == r.getString("id") } ?: fail(NO_MODEL)
        else {
            // The setup names a folder on a PC. A phone that already has a speech model needs no other.
            if (app.engine.phoneSpeechReady()) { installed(); return false }
            pick(all) ?: fail(NO_MODEL)
        }
        val plan = plan(m, all).getOrElse { fail("Ask your admin for another model: ${it.message}.") }
        val o = Offer(m, plan)
        // Already here: only checked, as Use does.
        if (plan.installed) return download(o)
        offer = o
        return false
    }

    private fun plan(m: LibraryModel, all: List<LibraryModel>) = ServerSlots.plan(m, app.engine.modelDirs(), all)

    /** The first model of the server's that is for the language spoken here, in the order the app's own list has them. */
    private fun pick(all: List<LibraryModel>): LibraryModel? {
        val language = app.loadLanguage()
        val order = ServerCatalog.ALL.map { it.id }
        fun rank(m: LibraryModel) = order.indexOf(m.catalogueId).let { if (it < 0) order.size else it }
        fun fits(m: LibraryModel): Boolean = when (plan(m, all).getOrNull()?.slot) {
            // Parakeet is English only.
            Slot.STT_PARAKEET -> language == "en" || language == Settings.LANGUAGE_AUTO
            Slot.STT_WHISPER -> m.language == null || language == Settings.LANGUAGE_AUTO || m.language == language
            Slot.HEBREW_ZIPFORMER, Slot.HEBREW_PARAKEET -> dev.murmur.data.HebrewModels.isHebrew(language)
            Slot.LLM, null -> false
        }
        return all.filter(::fits).minWithOrNull(compareBy({ it.kind != ModelKind.HEBREW }, ::rank))
    }

    private fun download(o: Offer): Boolean {
        if (!o.plan.installed) ServerDownloads.noSpace(o.plan)?.let { fail(it) }
        offer = o
        if (!ServerDownloads.start(app, o.model, o.plan, o.plan.slot.screen, server().toString()) { ended(o, it) }) fail("Another model is downloading.")
        return true
    }

    private fun ended(o: Offer, r: ServerInstaller.Outcome) {
        try {
            when (r) {
                is ServerInstaller.Outcome.Done -> {
                    if (o.plan.slot == Slot.STT_WHISPER) app.settings.load().let { if (it.asrEngine != AsrEngine.WHISPER) app.settings.save(it.copy(asrEngine = AsrEngine.WHISPER)) }
                    app.engine.use(o.plan.slot, r.plan.target)
                    installed()
                }
                is ServerInstaller.Outcome.Failed -> {
                    // Unless it only stopped, the next try asks the server again: an admin may have corrected it.
                    if (!r.resumable) offer = null
                    error = AdminResult.Err(r.failure.kind, ServerModelPages.failed(r.failure, r.resumable))
                }
                ServerInstaller.Outcome.Cancelled -> Unit
            }
        } catch (e: Failed) {
            failed(e.err)
        } finally {
            busy = false
            changed()
        }
    }

    private fun installed() {
        ask("installed", "state" to state)
        finish()
    }

    private fun finish() {
        offer = null
        notes = notes + OrgSettings.phoneNotes(app.dev.load(), app.functionsSetup(), org)
        step = Step.DONE
    }

    companion object {
        /** `org_connect::NO_SETUP`: signed in, but the server has no setup to apply. */
        const val NO_SETUP = "no_setup"
        /** `org_connect`'s code for a public address without encryption: nothing was sent. */
        const val PLAINTEXT = "plaintext"
        const val NO_MODEL = "The server has no speech model for this phone. Ask your admin."
    }
}
