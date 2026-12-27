package dev.murmur.admin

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
import dev.murmur.data.HebrewModels
import dev.murmur.data.LiteLLM
import dev.murmur.data.OrgSettings
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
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
import dev.murmur.ui.ThemeMode
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.concurrent.ExecutionException
import java.util.concurrent.FutureTask
import kotlin.concurrent.thread

/** `murmur_ffi::org_api` (JNI_CONTRACT.md "Set up with my organization"): the decisions both apps share. */
object OrgNative {
    /** Replaced in JVM tests. */
    @Volatile var call: (String) -> String = NativeAdmin::nativeOrg

    /** Whether [call] can answer (the library is there). */
    @Volatile var linked: () -> Boolean = NativeAdmin::loaded

    /** `{"do": what, …}`; the answer's `value`. The [BLOCKING] ones wait for the server, the others touch at most one small file. */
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

    private val BLOCKING = setOf("connect", "test_ai", "next", "model")
}

/**
 * "Set up with my organization" (D225), the Android twin of `murmur-windows/src/org_setup.rs`: the
 * server's address and the person's Murmur key, and the phone is ready to dictate. Three steps, and
 * one that fails is tried again alone:
 *
 *  1. check the key and save the server and the AI server it names, with the key when that is for both (D237);
 *     then test that AI server: a failure is a note;
 *  2. the organization setup's settings ([OrgSettings]), once each time the person connects: later
 *     changes on the server reach nobody by themselves;
 *  3. its speech model and, when Hebrew runs on this phone, a Hebrew one (D242), from the server's
 *     library ([offer]: asked first with their size, D41).
 *
 * One run for the whole app: it goes on while the page is turned or closed, so other pages may be
 * open when it saves ([onMain]). It never holds the typed key ([Form] goes to the worker and is
 * gone), and no consent is given for the person: OpenRouter still asks ([asking]).
 */
class OrgSetup internal constructor(private val app: MurmurApp) {
    enum class Step { CONNECT, SETTINGS, MODEL, DONE }

    /** What the person typed. Not a data class: no key in `toString`. [plainOk] = the address they said yes to without encryption, [aiPlainOk] the AI server's. */
    class Form(val address: String, val key: String, val fingerprint: String, val plainOk: String, val aiPlainOk: String = "")

    /** A speech model to get: [left] bytes of it aren't on this phone. */
    class Part(val model: LibraryModel, val plan: Plan, val left: Long)

    /** The [parts] still to get, one after the other; [now] is the one that runs, those before it are in use. Only what is to download counts. [agreed]: the person tapped yes to it. */
    class Offer(val parts: List<Part>, val now: Int = 0, val agreed: Boolean = false) {
        private val fetched = parts.filter { it.left > 0 }
        val left = fetched.sumOf { it.left }
        val bytes = fetched.sumOf { it.plan.bytes }
        val title = parts.joinToString(" and ") { it.model.title }
        val part get() = parts[now]
        /** Of [bytes], what the parts before this one brought. */
        val before = parts.take(now).filter { it.left > 0 }.sumOf { it.plan.bytes }
    }

    /** What is saved: the server's address in one field, whether its setup was applied, the organization's name, a model still to install. */
    data class View(val address: String, val applied: Boolean, val name: String, val modelPending: Boolean)

    /** A step's failure with the line to show. */
    private class Failed(val err: AdminResult.Err) : Exception()

    /** The first step that isn't done. */
    @Volatile var step = Step.CONNECT; private set
    @Volatile var busy = false; private set
    @Volatile var error: AdminResult.Err? = null; private set
    /** Step 2 applies the settings, also if they were before: the person typed and connected, and it isn't done yet. */
    @Volatile var again = false; private set
    /** Something is set up here already: replacing it asks first. */
    @Volatile var replaces = false; private set
    /** The server this run goes on with after step 1. */
    @Volatile var at = ""; private set
    @Volatile var aiLine = ""; private set
    /** The AI server doesn't work with the key just saved for it. */
    @Volatile private var aiNote = ""
    @Volatile var offer: Offer? = null; private set
    /** Step 2's own [notes]; null until this process has looked at the setup. */
    @Volatile private var setupNotes: List<String>? = null
    @Volatile private var org = JSONObject()
    @Volatile var asking: List<Functions.Fn> = emptyList(); private set
    @Volatile var notes: List<String> = emptyList(); private set
    val name: String get() = org.optString("name")

    private var begun = false
    private val main = Handler(Looper.getMainLooper())
    /** The open page; called on the main thread after every change. */
    var listener: (() -> Unit)? = null
    private fun changed() { main.post { listener?.invoke() } }

    /** The pages read, change and save the settings on the main thread: [f] does so there too, so that neither writes over the other. */
    private fun <T> onMain(f: () -> T): T {
        val task = FutureTask(f)
        main.post(task)
        return try { task.get() } catch (e: ExecutionException) { throw e.cause ?: e }
    }

    private val state: String get() = File(app.filesDir, "organization.json").path
    private fun server(d: DevSettings = app.dev.load()) = d.toServerConfigJson()
    private fun address() = app.dev.load().run { "$host:$port" }

    /** Reads one small file; null without the native library. */
    fun view(): View? {
        val d = app.dev.load()
        val v = OrgNative.ask("view", "server" to server(d), "host" to d.host, "state" to state) as? AdminResult.Ok ?: return null
        return v.value.run { View(optString("address"), optBoolean("applied"), optString("name"), optBoolean("model_pending")) }
    }

    /** The page opened: a run that is going on, or stopped halfway, goes on; else a new one. [reset]: always a new one. */
    fun open(reset: Boolean) {
        if (busy || (!reset && begun && step != Step.CONNECT && step != Step.DONE && at == address())) return
        startOver()
        // Setup ended before its model was here.
        if (!reset && view()?.modelPending == true) step = Step.MODEL
    }

    /** After Android ended the app with the page open: go on at [saved] with the server [at]. */
    fun restore(saved: Step, again: Boolean, at: String) {
        if (begun) return
        startOver()
        // DONE too: what is left to do is worked out again.
        step = minOf(saved, Step.MODEL)
        this.again = again && saved == Step.SETTINGS
        this.at = at
    }

    /** From the first step, also when another address or key was typed. */
    fun startOver() {
        if (busy) return
        begun = true
        val d = app.dev.load()
        replaces = d.serverConfigured || d.cloud.customCleanup.baseUrl.isNotBlank() ||
            app.functionsSetup().run { ownAiKey || openRouterKey || phoneSpeech || hebrewModel || phoneAi }
        at = address()
        step = Step.CONNECT
        error = null; again = false; aiLine = ""; aiNote = ""; offer = null; setupNotes = null; org = JSONObject(); asking = emptyList(); notes = emptyList()
        changed()
    }

    /** The app's settings went back to their defaults: no setup is applied in them any more. */
    fun forget() { OrgNative.ask("forget", "state" to state) }

    /**
     * Go on from [step], the steps before it stay done. [form] is needed for the first one: the
     * person typed it and, where something is replaced, agreed to that.
     */
    fun run(form: Form? = null) {
        if (busy) return
        if (form != null) again = true
        // Another server was saved by hand since: nothing of this run goes on there.
        else if (at != address()) return startOver()
        busy = true; error = null
        changed()
        thread(name = "org-setup") {
            var going = false
            try {
                if (step == Step.CONNECT) { connect(form ?: return@thread); step = Step.SETTINGS; changed() }
                if (step == Step.SETTINGS || setupNotes == null) {
                    settings()
                    // Applied: from now on a retry changes nothing.
                    again = false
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

    private fun connect(form: Form) {
        val saved = app.dev.load()
        val typed = ask("split", "address" to form.address)
        if (typed.optString("host").isBlank()) fail("Type your organization's server address.")
        val checked = DevSettingsForm.validate(
            DevSettingsForm.Input.of(saved).copy(host = typed.getString("host"), port = typed.getInt("port").toString(), pin = form.fingerprint, token = ""),
        )
        val to = checked.settings ?: fail(checked.errors.values.first())
        val c = ask(
            "connect",
            "form" to JSONObject().put("address", form.address).put("key", form.key).put("fingerprint", form.fingerprint).put("plain_ok", form.plainOk).put("ai_plain_ok", form.aiPlainOk),
            "to" to server(to), "saved" to server(saved), "saved_ai" to saved.cloud.customCleanup.baseUrl, "ai_key_saved" to app.cloudKeys.has(LiteLLM.ID),
        )
        val url = if (c.isNull("ai_url")) null else c.getString("ai_url")
        val aiKey = if (c.isNull("ai_key")) null else c.getString("ai_key")
        onMain {
            // Read again: the server took its time.
            val d = app.dev.load().copy(
                host = to.host, port = to.port, token = c.getString("token"),
                tlsPinSha256 = if (c.isNull("tls_pin_sha256")) "" else c.getString("tls_pin_sha256"),
            )
            try {
                if (url != null && aiKey != null) saveWithKey(d, url, aiKey)
                else app.dev.save(if (url == null) d else movedAi(d, url))
            } catch (e: java.security.GeneralSecurityException) {
                fail("Could not store the key on this phone (${e.javaClass.simpleName}).")
            } catch (e: java.security.ProviderException) {
                fail("Could not store the key on this phone (${e.javaClass.simpleName}).")
            } finally {
                app.engine.applyDevSettings(app.dev.load())
                app.engine.keyChanged(LiteLLM.ID)
            }
        }
        at = address()
        // Another server has another team dictionary.
        app.team.refresh()
        aiLine = c.optString("ai_line")
        aiNote = if (url == null || aiKey == null) "" else
            (OrgNative.ask("test_ai", "url" to url, "key" to aiKey) as? AdminResult.Ok)?.value?.optString("note").orEmpty()
    }

    /**
     * The AI server at [url] with the Murmur [key], which is for it too. Both keys are sealed before anything is stored:
     * when the phone can't seal one, the old servers and their keys stay as they were (D228).
     */
    private fun saveWithKey(d: DevSettings, url: String, key: String) {
        val storeKey = app.cloudKeys.sealed(LiteLLM.ID, key, url)
        app.dev.save(CloudPage.withCustom(d) { copy(baseUrl = url).withConsent(System.currentTimeMillis()) })
        storeKey()
    }

    /** No new key for the AI server at [url]: a saved one stays with the host it was typed for (D121). */
    private fun movedAi(d: DevSettings, url: String): DevSettings {
        val custom = CustomCleanupSettings.fromJson(ask("move_ai", "custom" to d.cloud.customCleanup.toJson(), "url" to url))
        return CloudPage.implyOwnServerConsent(CloudPage.withCustom(d) { custom }, app.cloudKeys.has(LiteLLM.ID), System.currentTimeMillis())
    }

    // ---- 2 ----

    private fun settings() {
        val now = Functions.migrate(app.dev.load(), app.settings.load(), app.functionsSetup())
        val r = ask("next", "server" to server(), "state" to state, "again" to again, "now" to Functions.toJson(now), "runs" to OrgSettings.runs())
        org = r.getJSONObject("setup")
        onMain {
            val s = app.settings.load()
            val done = OrgSettings.apply(app.dev.load(), s, app.functionsSetup(s), org, Functions.fromJson(r.optJSONObject("engines")), System.currentTimeMillis())
            if (r.getBoolean("applies")) {
                save(done.dev, done.settings)
                ask("applied", "server" to server(), "state" to state, "setup" to org)
            }
            setupNotes = done.notes
            asking = done.ask
            sayWhatIsLeft(setOf(Functions.Fn.SPEECH, Functions.Fn.HEBREW_SPEECH))
        }
    }

    /** What is left for the person: step 2's lines and the models this phone lacks, said as soon as they are known. [coming]: step 3 is still to see to these. */
    private fun sayWhatIsLeft(coming: Set<Functions.Fn>) {
        val e = app.engine
        // Automatic with only a Hebrew model dictates, but everything in Hebrew.
        val onlyHebrew = app.settings.load().language == Settings.LANGUAGE_AUTO && e.hebrewModel() != null && !e.defaultModelInstalled()
        val setup = app.functionsSetup().run { copy(phoneSpeech = phoneSpeech && !onlyHebrew) }
        notes = listOf(aiNote).filter { it.isNotEmpty() } + setupNotes.orEmpty() + OrgSettings.phoneNotes(app.dev.load(), setup, org, coming)
    }

    private fun save(d: DevSettings, s: Settings) {
        val old = app.settings.load()
        app.dev.save(d)
        app.settings.save(s)
        // As in Settings: open screens are made again in the new theme, and recordings over the number go.
        if (s.theme != old.theme) ThemeMode.apply(app, s.theme)
        if (SettingsPages.effects(old, s).pruneRecordings) thread(name = "history-recordings") { runCatching { app.history.pruneAudio(s.retryAudioKeep) } }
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
        ServerDownloads.awaitOwn(app)
        offer?.let { return download(Offer(it.parts, it.now, agreed = true)) }
        val r = ask("model", "server" to server(), "state" to state)
        if (!r.has("models")) { finish(); return false }
        val all = (LibraryJson.parseList(r.put("ok", true).toString()) as? ListResult.Ok)?.models.orEmpty()
        val m = if (!r.isNull("id")) all.firstOrNull { it.id == r.getString("id") } ?: fail(NO_MODEL)
        // The setup names a folder on a PC. A phone that already has a speech model needs no other: for Hebrew alone the
        // Hebrew one, else the default one, though Automatic with only a Hebrew model can dictate too.
        else app.settings.load().language.let { l ->
            val ready = app.engine.phoneSpeechReady()
            if (ready && (HebrewModels.isHebrew(l) || app.engine.defaultModelInstalled())) null
            else pick(all, l) ?: if (ready) null else pick(all, app.loadLanguage()) ?: fail(NO_MODEL)
        }
        val main = m?.let { it to plan(it, all).getOrElse { e -> fail("Ask your admin for another model: ${e.message}.") } }
        val hebrew = if (main?.second?.slot?.screen == HEBREW) null else hebrew(r.getJSONArray("hebrew"), all)
        // What is here already goes first: it is only checked, as Use does.
        val parts = listOfNotNull(main, hebrew).map { (model, plan) -> part(model, plan) }.sortedBy { it.left > 0 }
        if (parts.isEmpty()) { installed(); return false }
        sayWhatIsLeft(setOfNotNull(Functions.Fn.SPEECH, Functions.Fn.HEBREW_SPEECH.takeIf { _ -> parts.any { it.plan.slot.screen == HEBREW } }))
        return go(Offer(parts))
    }

    /** Downloads ask first ([offer]), once; what is here doesn't. */
    private fun go(o: Offer): Boolean {
        if (o.agreed || o.part.left == 0L) return download(o)
        offer = o
        return false
    }

    private fun part(m: LibraryModel, plan: Plan) = Part(m, plan, plan.fetches.sumOf { it.left() })

    /** The first of the server's Hebrew models ([ids]) that this phone can run. One that is here already stays the one, and gets what tells Hebrew from other languages. */
    private fun hebrew(ids: JSONArray, all: List<LibraryModel>): Pair<LibraryModel, Plan>? {
        val here = app.engine.hebrewModel()?.let { (path, m) -> File(path) to m.engine }
        return (0 until ids.length()).firstNotNullOfOrNull { i ->
            val m = all.firstOrNull { it.id == ids.getString(i) }
            val plan = m?.let { plan(it, all).getOrNull() }
            if (plan == null || here != null && here.first != plan.target) null else m to plan
        } ?: here?.takeIf { automaticHebrew() }?.let { (dir, engine) ->
            val slot = if (engine == AsrEngine.PARAKEET) Slot.HEBREW_PARAKEET else Slot.HEBREW_ZIPFORMER
            ServerSlots.lidOnly(slot, dir, app.engine.modelDirs(), all)
        }
    }

    /** Automatic, with Hebrew on this phone. */
    private fun automaticHebrew() = app.settings.load().language == Settings.LANGUAGE_AUTO &&
        app.dev.load().functions[Functions.Fn.HEBREW_SPEECH] == Functions.Engine.DEVICE

    private fun plan(m: LibraryModel, all: List<LibraryModel>) = ServerSlots.plan(m, app.engine.modelDirs(), all)

    /** The first model of the server's that is for [language], in the order the app's own list has them. */
    private fun pick(all: List<LibraryModel>, language: String): LibraryModel? {
        val order = ServerCatalog.ALL.map { it.id }
        fun rank(m: LibraryModel) = order.indexOf(m.catalogueId).let { if (it < 0) order.size else it }
        fun fits(m: LibraryModel): Boolean = when (plan(m, all).getOrNull()?.slot) {
            // Parakeet is English only.
            Slot.STT_PARAKEET -> language == "en" || language == Settings.LANGUAGE_AUTO
            Slot.STT_WHISPER -> m.language == null || language == Settings.LANGUAGE_AUTO || m.language == language
            Slot.HEBREW_ZIPFORMER, Slot.HEBREW_PARAKEET -> HebrewModels.isHebrew(language)
            Slot.LLM, null -> false
        }
        return all.filter(::fits).minWithOrNull(compareBy({ it.kind != ModelKind.HEBREW }, ::rank))
    }

    private fun download(o: Offer): Boolean {
        val p = o.part
        if (p.left > 0) ServerDownloads.noSpace(p.plan, o.parts.drop(o.now + 1).sumOf { it.left })?.let { fail(it) }
        offer = o
        if (!ServerDownloads.start(app, p.model, p.plan, p.plan.slot.screen, server().toString()) { ended(o, it) }) fail("Another model is downloading.")
        return true
    }

    private fun ended(o: Offer, r: ServerInstaller.Outcome) {
        var going = false
        // What the next try has to get: not what is in use by now.
        fun rest(from: Int) = Offer(o.parts.drop(from).map { part(it.model, it.plan) })
        try {
            when (r) {
                is ServerInstaller.Outcome.Done -> {
                    onMain { app.engine.dictateWith(o.part.plan.slot, r.plan.target) }
                    val next = o.now + 1
                    going = when {
                        next == o.parts.size -> { installed(); false }
                        // The yes was to all of them.
                        o.agreed -> try { download(Offer(o.parts, next, agreed = true)) } catch (e: Failed) { offer = rest(next); throw e }
                        else -> go(rest(next))
                    }
                }
                is ServerInstaller.Outcome.Failed -> {
                    // Unless it only stopped, the next try asks the server again: an admin may have corrected it.
                    offer = if (r.resumable) rest(o.now) else null
                    error = AdminResult.Err(r.failure.kind, ServerModelPages.failed(r.failure, r.resumable))
                }
                ServerInstaller.Outcome.Cancelled -> offer = rest(o.now)
            }
        } catch (e: Failed) {
            failed(e.err)
        } finally {
            if (!going) busy = false
            changed()
        }
    }

    private fun installed() {
        ask("installed", "state" to state)
        finish()
    }

    private fun finish() {
        offer = null
        sayWhatIsLeft(emptySet())
        val e = app.engine
        if (automaticHebrew() && e.hebrewModel() != null && e.defaultModelInstalled() && e.lidPath() == null) notes = notes + NOT_APART
        step = Step.DONE
    }

    companion object {
        /** `org_connect::NO_SETUP`: connected, but the server has no setup to apply. */
        const val NO_SETUP = "no_setup"
        /** `org_connect`'s code for a public address without encryption: nothing was sent. */
        const val PLAINTEXT = "plaintext"
        /** The same for the AI server, which got nothing: the message is its address. */
        const val AI_PLAINTEXT = "ai_plaintext"
        private val HEBREW = Slot.HEBREW_ZIPFORMER.screen
        /** Without the language-ID model Automatic goes by the keyboard (D113). */
        const val NOT_APART = "Automatic can't tell Hebrew apart yet: it follows your keyboard."
        const val NO_MODEL = "The server has no speech model for this phone. Ask your admin."
    }
}
