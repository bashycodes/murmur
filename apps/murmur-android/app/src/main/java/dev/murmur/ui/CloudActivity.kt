package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.text.InputType
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.DevText
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CloudInput
import dev.murmur.data.CloudText
import dev.murmur.data.CloudUsage
import dev.murmur.data.CleanupProvider
import dev.murmur.data.LiteLLM
import dev.murmur.data.DevSettings
import dev.murmur.data.OpenRouter
import dev.murmur.data.CloudPage
import dev.murmur.data.SettingsSummary
import java.text.DateFormat
import java.util.Date
import kotlin.concurrent.thread

/**
 * "Cloud" (D78): the one page for online models, in the app design's look (desktop
 * SettingsOpenRouter.dc.html adapted to the phone). Reached from Settings → Connections "Cloud"
 * and from Developer settings. The credentials (OpenRouter's key, your own AI server's address,
 * key and model) are set up in Settings → Engines ([EnginesActivity]); a row here opens it.
 *   PROVIDER         your own AI server | OpenRouter switch (one provider at a time, [CloudPage.withProvider]),
 *                    what each one is and offers, and "Set up in Engines →"
 *   PRIVACY          OpenRouter: zero-retention providers only, deny data collection (confirm to turn off)
 *   SPEECH-TO-TEXT   opt-in + its consent dialog, model → picker, language, dictionary; Test.
 *                    "Not available" with your own AI server (cleanup only)
 *   TEXT CLEANUP     opt-in + the provider's own consent dialog, model → picker, provider choice,
 *                    time limit, what is sent (PromptScope), live status
 *   USAGE            this month's cost (total / speech / cleanup), requests, budget, reset; your own server's line
 * Every change applies at once (store + live router).
 */
class CloudActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    private lateinit var ui: DevUi
    /** Redraws, each given the one settings value [refresh] loaded (one custom-address lookup per refresh, D52). */
    private val refreshers = ArrayList<(DevSettings) -> Unit>()
    /** Set while a switch is flipped back in code (a cancelled dialog), so its listener ignores it. */
    private var quiet = false

    private lateinit var providerResult: DevUi.Result
    private lateinit var testResult: DevUi.Result

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        title = TITLE
        ui = DevUi(this)
        app.migrateCloud()
        render()
        refresh()
        // §2.2: the page opening is one of the two moments the catalogue may be fetched (24 h cache).
        refreshCatalog()
    }

    override fun onResume() {
        super.onResume()
        refresh()
    }

    /** The page under the design's top bar (back, "Cloud"). */
    private fun page(build: LinearLayout.() -> Unit) = with(ui) {
        screen(header = { topBar(TITLE, DevUi.TopNav.BACK, onNav = ::finish) }, build = build)
    }

    private fun refresh() { val s = app.dev.load(); for (r in refreshers) r(s) }

    /** [views] shown only while [provider] is the Cloud provider. */
    private fun onlyFor(provider: CleanupProvider, vararg views: View) {
        refreshers += { s -> val v = if (s.cloud.cleanupProvider == provider) View.VISIBLE else View.GONE; for (x in views) x.visibility = v }
    }

    private fun render() = with(ui) {
        val s0 = app.dev.load()
        page {
            noticeBanner()
            note(CloudText.INTRO)

            providerCard(s0)

            val privacyLabel = sectionLabel("PRIVACY")
            val privacyCard = card {
                val zdr = toggleRow("Zero-retention providers only", "Providers that keep no copy of your audio or text", s0.cloud.privacy.zdr)
                val deny = toggleRow("Deny data collection", "Never use providers that may store or train on your data", s0.cloud.privacy.denyDataCollection)
                note(CloudText.PRIVACY_NOTE)
                zdr.onChange { on -> if (!quiet) onPrivacy(zdr, on, isZdr = true) }
                deny.onChange { on -> if (!quiet) onPrivacy(deny, on, isZdr = false) }
                refreshers += { s -> quietly { zdr.isChecked = s.cloud.privacy.zdr; deny.isChecked = s.cloud.privacy.denyDataCollection } }
            }
            onlyFor(CleanupProvider.OPENROUTER, privacyLabel, privacyCard)

            sttCard(s0)
            cleanupCard(s0)

            sectionLabel("USAGE")
            val stats = statRow(listOf("$0" to "this month", "$0" to "speech", "$0" to "cleanup"))
            card {
                val usage = infoRow("Requests and budget (counted on this phone only, never sent anywhere)")
                val budget = navRow(R.drawable.ic_dev_cloud, "Monthly budget") { editBudget() }
                chipRow(chip("Reset counters") { onResetUsage() }.apply { contentDescription = "Reset cloud usage counters" })
                refreshers += { s ->
                    val u = CloudUsage.decode(app.engine.router()?.cloudUsageJson() ?: app.dev.cloudUsageJson)
                    CloudText.usageStats(u, s.cloud).forEachIndexed { i, (n, unit) -> stats.set(i, n, unit) }
                    usage.text = CloudText.usageLines(u, s.cloud).drop(1).joinToString("\n")
                    budget.setSubtitle(s.cloud.monthlyBudgetUsd?.let { "${CloudText.usd(it)} per month for OpenRouter speech and cleanup together; both pause once it is reached" } ?: "None")
                }
            }
            note("The cloud's place among your server and the phone: Server & diagnostics → Engine test.")
        }
    }

    /** One-time notice (D28 migration, D78 one provider) until dismissed. */
    private fun LinearLayout.noticeBanner() = with(ui) {
        val text = app.dev.cloudNotice ?: return@with
        val b = banner()
        b.show(text, Tone.WARN)
        chipRow(chip("Dismiss") { app.dev.cloudNotice = null; b.show(""); it.visibility = View.GONE }.apply { contentDescription = "Dismiss the cloud notice" })
    }

    /** D78: the LiteLLM | OpenRouter switch. */
    private fun LinearLayout.providerCard(s0: DevSettings) = with(ui) {
        sectionLabel("PROVIDER")
        card {
            val seg = segmented(PROVIDERS.map { it.second }, PROVIDERS.indexOfFirst { it.first == s0.cloud.cleanupProvider }) { i -> selectProvider(PROVIDERS[i].first) }
            seg.view.contentDescription = "Cloud provider"
            val desc = note("")
            val offers = note("")
            // The provider's credentials are on Engines (D167): this row shows whether they are set.
            val setup = navRow(R.drawable.ic_dev_cloud, EnginesActivity.SET_UP_IN_ENGINES) { EnginesActivity.open(this@CloudActivity) }
            refreshers += { s ->
                setup.setSubtitle(CloudPage.setupLine(s, app.cloudKeys.has(OpenRouter.ID)))
                val custom = s.cloud.customProvider
                seg.select(PROVIDERS.indexOfFirst { it.first == s.cloud.cleanupProvider })
                desc.text = if (custom) CloudText.LITELLM_DESC else CloudText.OPENROUTER_DESC
                offers.text = if (custom) CloudText.LITELLM_OFFERS else CloudText.OPENROUTER_OFFERS
            }
        }
        providerResult = result()
    }

    private fun LinearLayout.sttCard(s0: DevSettings) = with(ui) {
        sectionLabel("SPEECH-TO-TEXT")
        card {
            val on = toggleRow(STT_SWITCH, STT_DESC, s0.allowCloud)
            val notAvailable = note(CloudText.CUSTOM_STT_NOTE)
            val model = navRow(R.drawable.ic_set_mic, "Model") { ModelPickerActivity.open(this@CloudActivity, CloudCatalog.Use.STT) }
            val lang = navRow(R.drawable.ic_set_language, "Language") { editLanguage() }
            val dict = toggleRow("Send dictionary words", "Helps spell names (Whisper on Groq only)", s0.cloud.stt.sendDictionary)
            val consent = infoRow("Consent to send audio")
            on.onChange { v -> if (!quiet) onStt(on, v) }
            dict.onChange { v -> if (!quiet) change { CloudPage.withStt(it) { copy(sendDictionary = v) } } }
            refreshers += { s ->
                // D78: the own server does cleanup only; the switch stays off and says why.
                val available = CloudPage.sttAvailable(s)
                quietly { on.isChecked = s.allowCloud && available; dict.isChecked = s.cloud.stt.sendDictionary }
                on.isEnabled = available
                on.setDescription(if (available) STT_DESC else CloudText.STT_NOT_AVAILABLE)
                notAvailable.visibility = if (available) View.GONE else View.VISIBLE
                for (row in listOf(model.view, lang.view, dict.row, consent.parent as View)) row.visibility = if (available) View.VISIBLE else View.GONE
                model.setSubtitle(CloudCatalog.modelSummary(s.cloud.stt.model, s.cloud.stt.sttPath))
                lang.setSubtitle(s.cloud.stt.language.ifEmpty { "Follow your dictation languages" })
                consent.text = CloudPage.consentLine(s.cloud.stt.consentAtMs, s.cloud.stt.consentOk, "speech-to-text", ::date)
            }
        }
        val test = action("Test speech-to-text") { onTestStt() }
        testResult = result()
        val testNote = note("Uploads a 3 s public-domain clip to OpenRouter with the model above (costs a fraction of a cent).")
        onlyFor(CleanupProvider.OPENROUTER, test, testNote)
    }

    private fun LinearLayout.cleanupCard(s0: DevSettings) = with(ui) {
        sectionLabel("TEXT CLEANUP")
        card {
            val on = toggleRow(CLEANUP_SWITCH, "Sends the dictated text (not your voice) after each dictation; off by default", s0.allowCloudCleanup)
            val model = navRow(R.drawable.ic_set_sparkle, "Model") { ModelPickerActivity.open(this@CloudActivity, CloudCatalog.Use.CLEANUP) }
            val sort = navRow(R.drawable.ic_dev_route, "Provider choice") { editSort() }
            val timeout = navRow(R.drawable.ic_set_timer, "Time limit") { openGiveUpAfter() }
            val consent = infoRow("Consent to send text")
            val status = infoRow("Status")
            on.onChange { v -> if (!quiet) onCleanup(on, v) }
            refreshers += { s ->
                val custom = s.cloud.customProvider
                quietly { on.isChecked = s.allowCloudCleanup }
                // The own server's model is on Engines, its time limit is AI cleanup's.
                for (row in listOf(model, sort, timeout)) row.view.visibility = if (custom) View.GONE else View.VISIBLE
                model.setSubtitle(CloudCatalog.modelSummary(s.cloud.cleanup.model))
                sort.setSubtitle(CloudInput.sortName(s.cloud.cleanup.sort))
                timeout.setSubtitle(CloudText.giveUpAfterLine(s.cloud.cleanup.timeoutMs))
                consent.text = CloudPage.cleanupConsentLine(s.cloud, ::date)
                // D52: the router got no cleanup consent for an unusable proxy; say so here.
                status.text = if (s.cloud.customNotSetUp) LiteLLM.NOT_SET_UP
                    else app.engine.router()?.let { DevText.cleanupStatus(it.cleanupStatus()) } ?: "Speech engine not loaded"
            }
        }
        sectionLabel("WHAT CLEANUP SENDS")
        card {
            note(
                "Sent with each cleanup: ${CloudText.cleanupSends()}. The text around the cursor is up to 300 characters " +
                    "before and 150 after, and a selection; the words on screen are up to 2000 characters. Never the app's name.",
            )
        }
        note("Which engine cleans first (this phone, your server or the cloud) is set in Settings → AI cleanup. About half of dictations need no AI and send nothing.")
    }

    // ---- changes ----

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

    private fun onStt(row: DevUi.ToggleRow, on: Boolean) {
        if (!on) { change(CloudPage::disableStt); return }
        val s = app.dev.load()
        // D78: the switch is disabled with the own server; a stale tap still says why instead of turning it on.
        if (!CloudPage.sttAvailable(s)) { quietly { row.isChecked = false }; providerResult.show(CloudText.LITELLM_NO_STT, Tone.WARN); return }
        val enable = { change { CloudPage.enableStt(it, System.currentTimeMillis()) }; refreshCatalog(); warnNoKey() }
        if (!CloudPage.sttNeedsConsent(s)) { enable(); return }
        ui.confirm(CloudText.STT_CONSENT_TITLE, CloudText.sttConsentBody(s.cloud.stt), CloudText.STT_CONSENT_BUTTON, onYes = enable,
            onNo = { quietly { row.isChecked = false } })
    }

    private fun onCleanup(row: DevUi.ToggleRow, on: Boolean) {
        if (!on) { change(CloudPage::disableCleanup); return }
        val s = app.dev.load()
        if (s.cloud.customNotSetUp) {
            quietly { row.isChecked = false }
            providerResult.show((CloudPage.customMissing(s.cloud.customCleanup) ?: "Check the time limit") + " in Engines, then turn cleanup on.", Tone.WARN)
            return
        }
        if (keyElsewhere(s) { quietly { row.isChecked = false } }) return
        val enable = {
            change { CloudPage.enableCleanup(it, System.currentTimeMillis()) }
            if (!app.dev.load().cloud.customProvider) { refreshCatalog(); warnNoKey() }
        }
        if (!CloudPage.cleanupNeedsConsent(s)) { enable(); return }
        val (title, body, button) = CloudText.cleanupConsent()
        ui.confirm(title, body, button, onYes = enable, onNo = { quietly { row.isChecked = false } })
    }

    /**
     * D52: after the provider changed while cleanup is on, OpenRouter's consent is asked; declining
     * turns cleanup off. D121: the own server's is implied, unless its saved key is for another
     * address (cleanup off, and the page asks for this server's key).
     */
    private fun askConsentIfNeeded() {
        val s = app.dev.load()
        if (!s.allowCloudCleanup || s.cloud.customNotSetUp || s.cloud.cleanupConsentOk) return
        if (s.cloud.customProvider) {
            if (!keyElsewhere(s) { change(CloudPage::disableCleanup) }) change { CloudPage.enableCleanup(it, System.currentTimeMillis()) }
            return
        }
        val (title, body, button) = CloudText.cleanupConsent()
        ui.confirm(title, body, button,
            onYes = { change { CloudPage.enableCleanup(it, System.currentTimeMillis()) } },
            onNo = { change(CloudPage::disableCleanup) })
    }

    /** D121: the own server's saved key is for another address: [off] keeps cleanup off and the page says why. */
    private fun keyElsewhere(s: DevSettings, off: () -> Unit): Boolean {
        val line = CloudPage.keyElsewhere(s, app.cloudKeys.has(LiteLLM.ID)) ?: return false
        off(); providerResult.show("$line (Engines)", Tone.WARN)
        return true
    }

    private fun warnNoKey() {
        if (!app.cloudKeys.has(OpenRouter.ID)) providerResult.show(NO_KEY, Tone.WARN)
    }

    // ---- provider (D78) and the user's own AI server (D52) ----

    private fun selectProvider(p: CleanupProvider) {
        val cur = app.dev.load()
        if (cur.cloud.cleanupProvider == p) return
        val next = CloudPage.withProvider(cur, p)
        change { next }
        providerResult.show(
            listOfNotNull(
                CloudText.LITELLM_STT_OFF_NOTICE.takeIf { cur.allowCloud && !next.allowCloud },
                next.cloud.customNotSetUp.takeIf { it }?.let {
                    (CloudPage.customMissing(next.cloud.customCleanup) ?: "Check the time limit") + " in Engines; cleanup uses your own AI server once its address and model are set."
                },
            ).joinToString("\n"),
            Tone.WARN,
        )
        askConsentIfNeeded()
    }

    /** The cloud's time limit is AI cleanup › Give up after's (one limit for every engine, as on Windows). */
    private fun openGiveUpAfter() =
        startActivity(SettingsActivity.intent(this, dev.murmur.data.SettingsPages.Page.CLEANUP))

    /** Turning a privacy guard off asks first; turning it on never does. */
    private fun onPrivacy(row: DevUi.ToggleRow, on: Boolean, isZdr: Boolean) {
        val update = { change { if (isZdr) CloudPage.withPrivacy(it, zdr = on) else CloudPage.withPrivacy(it, denyCollection = on) } }
        if (on) { update(); return }
        ui.confirm(
            if (isZdr) CloudText.ZDR_OFF_TITLE else CloudText.COLLECTION_OFF_TITLE,
            if (isZdr) CloudText.ZDR_OFF_BODY else CloudText.COLLECTION_OFF_BODY,
            "Turn off", onYes = update, onNo = { quietly { row.isChecked = true } },
        )
    }

    // ---- test ----

    private fun onTestStt() {
        val s = app.dev.load()
        val key = app.cloudKeys.get(OpenRouter.ID) ?: run { testResult.show("No API key stored.", Tone.BAD); return }
        testResult.show("Testing ${s.cloud.stt.model}…")
        val json = s.cloud.openRouterJson().toString()
        thread(name = "or-probe") {
            val h = app.engine.router()?.probeCloud(json, key) ?: NativeMurmurCore.probeCloud(json, key)
            if (!h.ok) app.debugLog.event("cloud_probe", DevText.cloudProbe(h))
            runOnUiThread { if (!isFinishing) { testResult.show(DevText.cloudProbe(h), if (h.ok) Tone.OK else Tone.BAD); refresh() } }
        }
    }

    // ---- small dialogs ----

    private fun textDialog(title: String, value: String, hint: String, type: Int, help: String, parse: (String) -> String?, onOk: (String) -> Unit) {
        val box = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(20), dp(8), dp(20), 0) }
        val edit = EditText(this).apply { setText(value); this.hint = hint; inputType = type; isSingleLine = true; minHeight = dp(48) }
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

    private fun editBudget() = textDialog(
        "Monthly budget (USD)", CloudInput.budgetText(app.dev.load().cloud.monthlyBudgetUsd), "5",
        InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL, "Empty = none. OpenRouter speech and cleanup share it; your own AI server is not counted.",
        { CloudInput.budget(it).error },
    ) { raw -> val v = CloudInput.budget(raw).value; change { it.copy(cloud = it.cloud.copy(monthlyBudgetUsd = v)) } }

    private fun editLanguage() = textDialog(
        "Speech-to-text language", app.dev.load().cloud.stt.language, "en", InputType.TYPE_CLASS_TEXT,
        "Empty = follow your dictation languages; e.g. en, de, pt-br", { CloudInput.language(it).error },
    ) { raw -> val v = CloudInput.language(raw).value!!; change { CloudPage.withStt(it) { copy(language = v) } } }

    private fun editSort() {
        val cur = app.dev.load().cloud.cleanup.sort
        val opts = CloudInput.SORTS
        AlertDialog.Builder(this).setTitle("Provider choice")
            .setSingleChoiceItems(opts.map { it.second }.toTypedArray(), opts.indexOfFirst { it.first == cur }) { d, i ->
                val v = opts[i].first
                change { CloudPage.withCleanup(it) { copy(sort = v) } }
                d.dismiss()
            }
            .setNegativeButton("Cancel", null).show()
    }

    private fun onResetUsage() {
        ui.confirm("Reset the counters?", "Sets this month's speech and cleanup cost on this phone to $0. The budget then counts from zero.", "Reset", onYes = {
            val r = app.engine.router()
            if (r != null) { r.resetCloudUsage(); app.engine.persistCloudUsage() } else app.dev.cloudUsageJson = null
            refresh()
        })
    }

    /** Background catalogue refresh (24 h cache: usually no network at all). */
    private fun refreshCatalog() {
        thread(name = "or-catalog") {
            runCatching { NativeMurmurCore.setCloudCacheDir(cacheDir.path) }
            val st = runCatching { app.engine.router()?.refreshCloudCatalog(false) ?: NativeMurmurCore.refreshCloudCatalog(false) }.getOrNull()
            st?.let { app.debugLog.event("cloud_catalog_refresh", it) }
        }
    }

    private fun date(ms: Long) = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms))
    private fun dp(v: Int) = (v * resources.displayMetrics.density).toInt()

    companion object {
        /** D78: the umbrella name; the provider is named only in the switch and its fields. */
        const val TITLE = SettingsSummary.CLOUD
        const val STT_SWITCH = "Use the cloud for speech"
        /** The cleanup switch keeps one title whichever provider is picked. */
        const val CLEANUP_SWITCH = "Use the cloud for cleanup"
        private const val STT_DESC = "Sends the audio of your dictations to OpenRouter; off by default"
        const val NO_KEY = "Add your OpenRouter API key in Engines: nothing is sent without one."
        /** The switch's segments, in order: the own AI server above the cloud. */
        val PROVIDERS = listOf(CleanupProvider.CUSTOM to LiteLLM.NAME, CleanupProvider.OPENROUTER to OpenRouter.NAME)
        fun open(ctx: Context) = ctx.startActivity(Intent(ctx, CloudActivity::class.java))
    }
}
