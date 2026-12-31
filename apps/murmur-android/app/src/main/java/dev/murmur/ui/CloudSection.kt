package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.view.View
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.core.NativeMurmurCore
import dev.murmur.data.CloudCatalog
import dev.murmur.data.CloudInput
import dev.murmur.data.CloudPage
import dev.murmur.data.CloudText
import dev.murmur.data.CloudUsage
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.OpenRouter
import kotlin.concurrent.thread

/**
 * OpenRouter's page under its key: this month's cost and its budget, the speech and the AI model (always there,
 * used or not), which providers may serve, and the rest under More. Every change applies at once. Which job
 * uses OpenRouter is chosen on the job's page, which asks its consent.
 */
internal class CloudSection(private val a: Activity, private val ui: DevUi, private val changed: () -> Unit) {
    private val app get() = MurmurApp.of(a)
    /** Redraws, each given the one settings value [refresh] loaded (one custom-address lookup per refresh, D52). */
    private val refreshers = ArrayList<(DevSettings) -> Unit>()
    /** Set while a switch is flipped back in code (a cancelled dialog), so its listener ignores it. */
    private var quiet = false

    companion object {
        /** This month's cost: the router's counters, before it has loaded the last ones stored. */
        fun usage(app: MurmurApp) = CloudUsage.decode(app.engine.router()?.cloudUsageJson() ?: app.dev.cloudUsageJson)
    }

    /** Adds the section to [col]. */
    fun render(col: LinearLayout) {
        col.build()
        refresh()
        // §2.2: the page opening is one of the two moments the catalogue may be fetched (24 h cache).
        if (app.cloudKeys.has(OpenRouter.ID)) refreshCatalog()
    }

    fun refresh() { val s = app.dev.load(); for (r in refreshers) r(s) }

    private fun LinearLayout.build(): Unit = with(ui) {
        val s0 = app.dev.load()
        noticeBanner()
        val month = note("")
        refreshers += { s ->
            month.text = CloudText.usageStats(usage(app), s.cloud).first().let { (n, unit) -> "$n $unit" }
        }
        card {
            value("Monthly budget", { it.cloud.monthlyBudgetUsd?.let(CloudText::usd) ?: "None" }) { editBudget() }
            // Under the title: beside it, a model's name leaves no room for either.
            for (use in CloudCatalog.Use.entries) {
                val row = navRow(null, if (use == CloudCatalog.Use.STT) "Speech model" else "AI model", "") { ModelPickerActivity.open(a, use) }
                refreshers += { s -> row.setSubtitle(CloudPage.model(s, use).substringAfter('/')) }
            }
            privacy(s0)
        }
        card {
            expandRow(null, "More", "") {
                value("Provider choice", { CloudInput.sortName(it.cloud.cleanup.sort) }) { editSort() }
                value("Language", { it.cloud.stt.language.ifEmpty { "As you dictate" } }) { editLanguage() }
                val dict = toggleRow("Send dictionary words", "Helps spell names (Whisper on Groq only)", s0.cloud.stt.sendDictionary)
                dict.onChange { v -> if (!quiet) change { CloudPage.withStt(it) { copy(sendDictionary = v) } } }
                refreshers += { s -> quietly { dict.isChecked = s.cloud.stt.sendDictionary } }
                val sent = infoRow("What is sent")
                refreshers += { s ->
                    val voice = "your voice" + if (s.cloud.stt.sendDictionary) " and your dictionary words" else ""
                    sent.text = "Speech: $voice. AI: ${CloudText.sends(Functions.Fn.entries)}."
                }
            }
        }
    }

    /** A row whose value follows the settings. */
    private fun LinearLayout.value(title: String, of: (DevSettings) -> String, onClick: () -> Unit) = with(ui) {
        val row = namedValue(this@value, title, "", onClick)
        refreshers += { s -> row(of(s)) }
    }

    /**
     * One switch for both of OpenRouter's privacy settings. While the two differ (set apart by an older version or a
     * backup) each has its own, so opening the page changes neither.
     */
    private fun LinearLayout.privacy(s0: DevSettings) = with(ui) {
        val p = s0.cloud.privacy
        val both = toggleRow("Only providers that keep nothing", "", p.zdr)
        val zdr = toggleRow("Zero-retention providers only", "Providers that keep no copy of your audio or text", p.zdr)
        val deny = toggleRow("Deny data collection", "Never use providers that may store or train on your data", p.denyDataCollection)
        both.onChange { on -> if (!quiet) onPrivacy(both, on, CloudText.ZDR_OFF_TITLE, CloudText.ZDR_OFF_BODY) { CloudPage.withPrivacy(it, on, on) } }
        zdr.onChange { on -> if (!quiet) onPrivacy(zdr, on, CloudText.ZDR_OFF_TITLE, CloudText.ZDR_OFF_BODY) { CloudPage.withPrivacy(it, zdr = on) } }
        deny.onChange { on ->
            if (!quiet) onPrivacy(deny, on, CloudText.COLLECTION_OFF_TITLE, CloudText.COLLECTION_OFF_BODY) { CloudPage.withPrivacy(it, denyCollection = on) }
        }
        refreshers += { s ->
            val now = s.cloud.privacy
            quietly { both.isChecked = now.zdr; zdr.isChecked = now.zdr; deny.isChecked = now.denyDataCollection }
            val agree = now.zdr == now.denyDataCollection
            both.row.visibility = if (agree) View.VISIBLE else View.GONE
            for (r in listOf(zdr, deny)) r.row.visibility = if (agree) View.GONE else View.VISIBLE
        }
    }

    /** One-time notice (D28 migration) until dismissed. */
    private fun LinearLayout.noticeBanner() = with(ui) {
        val text = app.dev.cloudNotice ?: return@with
        val b = banner()
        b.show(text, Tone.WARN)
        chipRow(chip("Dismiss") { app.dev.cloudNotice = null; b.show(""); it.visibility = View.GONE }.apply { contentDescription = "Dismiss the cloud notice" })
    }

    // ---- changes ----

    private fun quietly(f: () -> Unit) { quiet = true; try { f() } finally { quiet = false } }

    /** Store + live router, then the page redraws ([changed]), this section with it. */
    private fun change(f: (DevSettings) -> DevSettings) {
        val s = f(app.dev.load())
        app.dev.saveCloud(
            allowCloud = s.allowCloud, cloud = s.cloud, routeOrder = s.routeOrder,
            allowCloudCleanup = s.allowCloudCleanup, cleanupOrder = s.cleanupOrder, cleanupOff = s.cleanupOff,
        )
        app.engine.applyDevSettings(app.dev.load())
        changed()
    }

    /** Turning a privacy guard off asks first; turning it on never does. */
    private fun onPrivacy(row: DevUi.ToggleRow, on: Boolean, title: String, body: String, update: (DevSettings) -> DevSettings) {
        if (on) return change(update)
        ui.confirm(title, body, "Turn off", onYes = { change(update) }, onNo = { quietly { row.isChecked = true } })
    }

    // ---- small dialogs ----

    private fun editBudget() = ui.textDialog(
        "Monthly budget (USD)", CloudInput.budgetText(app.dev.load().cloud.monthlyBudgetUsd), "5",
        InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_FLAG_DECIMAL, "Speech pauses at it, AI just before, or if its price is unknown. Empty = none.",
        { CloudInput.budget(it).error },
    ) { raw -> val v = CloudInput.budget(raw).value; change { it.copy(cloud = it.cloud.copy(monthlyBudgetUsd = v)) } }

    private fun editLanguage() = ui.textDialog(
        "Speech-to-text language", app.dev.load().cloud.stt.language, "en", InputType.TYPE_CLASS_TEXT,
        "Empty = follow your dictation languages; e.g. en, de, pt-br", { CloudInput.language(it).error },
    ) { raw -> val v = CloudInput.language(raw).value!!; change { CloudPage.withStt(it) { copy(language = v) } } }

    private fun editSort() = ui.choose(
        "Provider choice", CloudInput.SORTS.map { (id, name) -> DevUi.Choice(id, name) }, app.dev.load().cloud.cleanup.sort,
    ) { v -> change { CloudPage.withCleanup(it) { copy(sort = v) } } }

    /** Background catalogue refresh (24 h cache: usually no network at all). */
    private fun refreshCatalog() {
        thread(name = "or-catalog") {
            runCatching { NativeMurmurCore.setCloudCacheDir(a.cacheDir.path) }
            val st = runCatching { app.engine.router()?.refreshCloudCatalog(false) ?: NativeMurmurCore.refreshCloudCatalog(false) }.getOrNull()
            st?.let { app.debugLog.event("cloud_catalog_refresh", it) }
        }
    }
}

/** One value typed in a dialog; [parse] says what is wrong with it (then it stays open), null = fine. */
internal fun DevUi.textDialog(title: String, value: String, hint: String, type: Int, help: String, parse: (String) -> String?, onOk: (String) -> Unit) {
    val box = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL; setPadding(dp(20), dp(8), dp(20), 0) }
    val edit = EditText(activity).apply { setText(value); this.hint = hint; inputType = type; isSingleLine = true; minHeight = dp(48) }
    val line = TextView(activity).apply { textSize = TypeScale.META; setTextColor(p.muted); text = help }
    box.addView(edit); box.addView(line)
    val d = AlertDialog.Builder(activity).setTitle(title).setView(box)
        .setNegativeButton("Cancel", null).setPositiveButton("Save", null).show()
    d.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener {
        val e = parse(edit.text.toString())
        if (e != null) { line.setTextColor(p.danger); line.text = e; return@setOnClickListener }
        onOk(edit.text.toString()); d.dismiss()
    }
}
