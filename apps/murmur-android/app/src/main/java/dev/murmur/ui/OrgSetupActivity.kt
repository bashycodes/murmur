package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.widget.Button
import android.widget.LinearLayout
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.admin.AdminCode
import dev.murmur.admin.OrgSetup
import dev.murmur.admin.OrgSetup.Step
import dev.murmur.data.DevSettingsForm
import dev.murmur.data.Functions
import dev.murmur.data.HostRules
import dev.murmur.server.ServerDownloads
import dev.murmur.server.ServerModelPages

/**
 * "Set up with my organization" (D225): two fields, and the steps with how far each is. The run
 * itself is the app's ([OrgSetup]), so turning the phone or leaving the page stops nothing. The
 * typed key stays in its field until step 1 is done: never in saved state, only handed to the page
 * that replaces this one when the phone turns.
 */
class OrgSetupActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private val org get() = app.org
    private lateinit var ui: DevUi
    private lateinit var address: DevUi.FieldRow
    private lateinit var key: DevUi.FieldRow
    private lateinit var fingerprint: DevUi.FieldRow
    private lateinit var go: Button
    private lateinit var anyway: Button
    private lateinit var cancel: Button
    private lateinit var stop: Button
    private lateinit var skip: Button
    private lateinit var status: DevUi.Result
    /** The models to download: their size, and that it can use mobile data (D41). */
    private lateinit var size: DevUi.Result
    private lateinit var progress: DevUi.Progress
    private lateinit var steps: LinearLayout
    private lateinit var todo: LinearLayout
    /** The person agreed that what is saved is replaced, by the address and key that stood in the fields then. */
    private var agreed = false
    /** The public addresses the person said yes to without encryption: the server's, and the AI server's, which the server names once the key is checked. */
    private var plainOk = ""
    private var aiPlainOk = ""
    /** The fields as they were last read or filled; null while the page fills them. */
    private var typed: List<String>? = null
    private val reset get() = intent.getBooleanExtra(EXTRA_RESET, false)
    /** D239: opened by the first-run setup, which goes on at RESULT_OK: done, nothing to set up, or skipped. */
    private val firstRun get() = intent.getBooleanExtra(EXTRA_FIRST_RUN, false)
    private val onChange: () -> Unit = { if (!isDestroyed) refresh() }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = TITLE
        ui = DevUi(this)
        val b = savedInstanceState
        if (b == null) org.open(reset)
        else org.restore(Step.entries.getOrElse(b.getInt(STEP)) { Step.CONNECT }, b.getBoolean(AGAIN), b.getString(SERVER).orEmpty())
        agreed = b?.getBoolean(AGREED) ?: false
        plainOk = b?.getString(PLAIN_OK).orEmpty()
        aiPlainOk = b?.getString(AI_PLAIN_OK).orEmpty()
        render()
        fill {
            address.text = b?.getString(ADDRESS) ?: org.view()?.address.orEmpty()
            fingerprint.text = b?.getString(FINGERPRINT).orEmpty()
            (lastNonConfigurationInstance as? String)?.let { key.text = it }
        }
        org.listener = onChange
        ServerDownloads.listen(onChange)
        refresh()
        if (b == null && reset && !org.busy) connect()
    }

    override fun onDestroy() {
        if (org.listener === onChange) org.listener = null
        ServerDownloads.unlisten(onChange)
        super.onDestroy()
    }

    /** In memory only, for a page that is made again right away (the phone was turned). */
    override fun onRetainNonConfigurationInstance(): Any = key.text

    /** Never the key. */
    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(ADDRESS, address.text)
        outState.putString(FINGERPRINT, fingerprint.text)
        outState.putBoolean(AGREED, agreed)
        outState.putString(PLAIN_OK, plainOk)
        outState.putString(AI_PLAIN_OK, aiPlainOk)
        outState.putInt(STEP, org.step.ordinal)
        outState.putBoolean(AGAIN, org.again)
        outState.putString(SERVER, org.at)
    }

    private fun fields() = listOf(address, key, fingerprint)
    private fun fill(f: () -> Unit) { typed = null; f(); typed = fields().map { it.text } }

    /** Another address or key: what was done with the old one no longer counts. Masking the key reports an edit too, with the same text. */
    private fun edited() {
        val was = typed ?: return
        val now = fields().map { it.text }
        typed = now
        if (now.take(2) != was.take(2)) { agreed = false; aiPlainOk = "" }
        if (now != was && (org.step != Step.CONNECT || org.error != null)) org.startOver()
        showPlain()
    }

    /** D111's note for an address without https://, not while that is being typed or when the question about it is open. */
    private fun showPlain() {
        val a = address.text.trim()
        show(address.help, a.isNotEmpty() && !HostRules.tls(a) && !"https://".startsWith(a, ignoreCase = true) && org.error?.code != OrgSetup.PLAINTEXT)
    }

    private fun render() = with(ui) {
        // In the first-run setup it looks like the pages around it.
        lateinit var top: DevUi.TopBar
        var head: View? = null
        screen(header = { top = topBar(if (firstRun) "" else TITLE, DevUi.TopNav.BACK, onNav = ::finish) }) {
            if (firstRun) head = heading(TITLE)
            card {
                address = fieldRow("Server address", "", InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI, DevSettingsForm.PLAINTEXT, "https://murmur.example.com", onEdit = ::edited)
                    .apply { help.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE }
                key = secretRow("Murmur key", "", "", "key", onEdit = ::edited)
                fingerprint = fieldRow("Certificate fingerprint", "", InputType.TYPE_CLASS_TEXT, help = "SHA-256, from your admin", onEdit = ::edited)
            }
            imeChain(address, key)
            // Saved by this page itself, not by view ids, which differ after the app was ended.
            for (f in fields()) f.edit.isSaveEnabled = false
            go = action("Connect", DevUi.Style.PRIMARY, ::next)
            anyway = action("Connect anyway") {
                org.error?.let { if (it.code == OrgSetup.AI_PLAINTEXT) aiPlainOk = it.message else plainOk = address.text.trim() }
                connect()
            }
            cancel = action("Cancel", onClick = ::finish)
            status = result()
            size = result()
            progress = progress(0f)
            stop = action("Stop") { ServerDownloads.job?.cancel?.set(true) }
            steps = card {}
            todo = LinearLayout(this@OrgSetupActivity).apply { orientation = LinearLayout.VERTICAL }.also { addView(it) }
            skip = action("Skip", DevUi.Style.QUIET, ::done).apply { contentDescription = "Skip your organization's setup" }
        }
        head?.let { startAt(it, top) }
    }

    private fun show(v: View, on: Boolean) { v.visibility = if (on) View.VISIBLE else View.GONE }

    private fun refresh() {
        val e = org.error
        val asks = e?.code == OrgSetup.PLAINTEXT || e?.code == OrgSetup.AI_PLAINTEXT
        val at = org.step
        if (at != Step.CONNECT && key.text.isNotEmpty()) fill { key.text = "" }
        val o = org.offer
        val job = ServerDownloads.job?.takeIf { org.busy && it.modelId == o?.part?.model?.id }
        go.text = when {
            org.busy -> when (at) { Step.CONNECT -> "Connecting…"; Step.SETTINGS -> "Setting up…"; else -> "Getting the model…" }
            at == Step.DONE -> "Finish"
            e?.code == OrgSetup.NO_SETUP -> "Close"
            o != null -> if (o.left < o.bytes) "Resume" else "Download"
            e != null && !asks -> "Try again"
            at == Step.CONNECT -> "Connect"
            else -> "Continue"
        }
        go.isEnabled = !org.busy
        go.alpha = if (org.busy) 0.5f else 1f
        for (f in fields()) f.edit.isEnabled = !org.busy
        show(fingerprint.edit.parent as View, fingerprint.text.isNotEmpty() || e?.code == AdminCode.CERT_UNTRUSTED || e?.code == AdminCode.CERT_MISMATCH)
        showPlain()
        show(anyway, asks)
        show(cancel, asks)
        show(skip, firstRun && at != Step.DONE && e?.code != OrgSetup.NO_SETUP)
        show(progress.view, job != null)
        show(stop, job != null)
        if (job != null && o != null) {
            // One progress over all of them; what is only checked has its own.
            val (done, total) = if (o.part.left > 0) o.before + job.done to o.bytes else job.done to job.total
            progress.set(if (total > 0) done.toFloat() / total else 0f, ServerModelPages.progress(job.title, done, total))
        }
        when {
            org.busy -> status.show("")
            e?.code == OrgSetup.AI_PLAINTEXT -> status.show("AI server ${e.message} isn't encrypted: others could read your key and text.", Tone.WARN)
            e != null -> status.show(e.message, if (asks) Tone.WARN else Tone.BAD)
            at == Step.DONE -> status.show("Setup is done.", Tone.OK)
            else -> status.show("")
        }
        size.show(if (o != null && !org.busy) ServerModelPages.offer(o.left, o.bytes) else "")
        // Rebuilt only when it changed: a download's progress must not take TalkBack's place on the page.
        val now = listOf(at, org.busy, org.aiLine, org.name, o?.title, org.notes, org.asking)
        if (now != drawn) { drawn = now; drawSteps(); drawLeft() }
    }

    private var drawn: List<Any?>? = null

    private fun drawSteps() = with(ui) {
        steps.removeAllViews()
        fun step(s: Step, title: String, line: String) {
            val done = org.step > s
            steps.stateRow(null, title, line, if (done) "Done" else if (org.busy && org.step == s) "Working…" else "Not done", if (done) Tone.OK else Tone.NEUTRAL)
        }
        step(Step.CONNECT, "Connection", org.aiLine)
        step(Step.SETTINGS, "Settings", org.name)
        step(Step.MODEL, "Speech model", org.offer?.title.orEmpty())
    }

    /** What is left for the person: functions that wait for a yes to OpenRouter, and a line per missing piece. */
    private fun drawLeft() = with(ui) {
        todo.removeAllViews()
        if (org.asking.isNotEmpty()) {
            todo.note("Your organization uses OpenRouter. Allow it, or finish without it.")
            todo.card {
                for (f in org.asking) stateRow(null, f.title, "On OpenRouter", "", Tone.NEUTRAL, "Allow") { allow(f) }
            }
        }
        for (n in org.notes) todo.note(n)
    }

    /** The same consent dialog as a pick on the job's own page. */
    private fun allow(f: Functions.Fn) {
        val (title, body, button) = Functions.confirmText(Functions.openRouterPlan(f), app.dev.load().cloud.stt, f)
        ui.confirm(title, body, button, onYes = { org.allow(f) })
    }

    private fun next() {
        when {
            org.step == Step.DONE || org.error?.code == OrgSetup.NO_SETUP -> done()
            org.step == Step.CONNECT -> connect()
            else -> org.run()
        }
    }

    private fun done() { setResult(RESULT_OK); finish() }

    private fun connect() {
        if ((org.replaces || reset) && !agreed) {
            val keys = if (key.text.isBlank()) "" else "\n\nAlso your Murmur key, and the AI server key if the new key is for it. Admin keys stay."
            ui.confirm(
                "Use your organization's settings?", "Replaces the server, engines, language, models and app settings. May delete recordings.$keys", "Replace",
                onYes = { agreed = true; connect() }, onNo = { if (reset && key.text.isBlank()) finish() },
            )
            return
        }
        org.run(OrgSetup.Form(address.text.trim(), key.text, fingerprint.text, plainOk, aiPlainOk))
    }

    companion object {
        const val TITLE = "Set up with my organization"
        const val RESET = "Reset to organization defaults"
        const val SUBTITLE = "Sets the server, engines and speech model for you."
        private const val EXTRA_RESET = "reset"
        private const val EXTRA_FIRST_RUN = "first_run"
        private const val ADDRESS = "address"
        private const val FINGERPRINT = "fingerprint"
        private const val AGREED = "agreed"
        private const val PLAIN_OK = "plain_ok"
        private const val AI_PLAIN_OK = "ai_plain_ok"
        private const val STEP = "step"
        private const val AGAIN = "again"
        private const val SERVER = "server"

        fun intent(c: Context, reset: Boolean = false, firstRun: Boolean = false) =
            Intent(c, OrgSetupActivity::class.java).putExtra(EXTRA_RESET, reset).putExtra(EXTRA_FIRST_RUN, firstRun)

        /** The Murmur server page's Organization section: one row, setup until it was applied, then the reset; none with a server of one's own. The returned function updates it. */
        internal fun entry(a: Activity, ui: DevUi, parent: LinearLayout): () -> Unit {
            lateinit var set: DevUi.NavRow
            lateinit var again: DevUi.NavRow
            lateinit var label: View
            lateinit var card: View
            with(ui) {
                label = parent.sectionLabel("ORGANIZATION")
                card = parent.card {
                    set = navRow(R.drawable.ic_dev_server, TITLE, SUBTITLE) { a.startActivity(intent(a)) }
                    again = navRow(R.drawable.ic_dev_reset, RESET, "") { a.startActivity(intent(a, reset = true)) }
                }
            }
            return {
                val app = MurmurApp.of(a)
                val v = app.org.view()
                val applied = v?.applied == true
                // A server of one's own has no organization. One that doesn't answer may be a wrong address, and a setup that stopped halfway goes on here.
                val alone = !applied && app.dev.hasServer() && app.org.step.let { it == OrgSetup.Step.CONNECT || it == OrgSetup.Step.DONE } &&
                    app.serverReport(app.dev.load())?.ok != false
                for (part in listOf(label, card)) part.visibility = if (alone) View.GONE else View.VISIBLE
                set.view.visibility = if (applied) View.GONE else View.VISIBLE
                again.view.visibility = if (applied) View.VISIBLE else View.GONE
                again.setSubtitle(v?.name.orEmpty())
            }
        }
    }
}
