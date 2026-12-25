package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.AsrEngine
import dev.murmur.data.DevSettings
import dev.murmur.data.ModelPages.Screen
import dev.murmur.data.Settings
import dev.murmur.data.SettingsSummary
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerSlots
import java.io.File

/**
 * Engines › This phone (D193; formerly Settings → Speech to text, AndroidSpeech.dc.html, and its
 * "Model on this phone" page):
 *   Speech model   the model in use (name, language, size, import date); "Import another model";
 *                  "Hebrew model" (D37); Keep both languages loaded (D54); keep it loaded (hybrid).
 *                  Live transcription has no switch: always on (D114).
 *   On-device engine  Whisper / Parakeet (reloads the engine).
 *   Models         whisper, the Parakeet folder, the AI cleanup model (GGUF): import or download.
 * Which function runs on this phone is chosen on Functions.
 * "Use dictionary words" from the design is left out: D138 fixed it on (Parakeet always uses the
 * dictionary words), so there is no switch.
 */
internal class PhonePage(
    private val activity: Activity,
    private val ui: DevUi,
    /** [SettingsActivity.applySettings], then a redraw. */
    private val update: (Settings.() -> Settings) -> Unit,
) {
    private val app get() = MurmurApp.of(activity)
    private var asr: DevUi.ChoiceGroup<AsrEngine>? = null
    private var whisper: DevUi.NavRow? = null
    private var parakeet: DevUi.NavRow? = null
    private var llm: DevUi.NavRow? = null
    private var modelTitle: TextView? = null
    private var modelSub: TextView? = null
    private var modelRow: View? = null
    private var importButton: android.widget.Button? = null
    /** What [importButton] opens. */
    private var modelPage = Screen.WHISPER
    private var hebrewRow: DevUi.NavRow? = null
    private var keepWarm: DevUi.ToggleRow? = null
    private var keepBoth: DevUi.ToggleRow? = null

    private fun dp(v: Int) = (v * activity.resources.displayMetrics.density).toInt()

    fun render(col: LinearLayout) = with(ui) {
        val s = app.settings.load()
        col.sectionLabel("Speech model")
        col.card {
            modelBlock()
            // D37: the Hebrew model was only reachable through the model block → engine page.
            hebrewRow = navRow(R.drawable.ic_set_language, "Hebrew model") { activity.startActivity(ModelImportActivity.hebrewIntent(activity)) }
            // D54: applies at the next dictation (it reloads once then).
            keepBoth = toggleRow("Keep both languages loaded", keepBothSummary(), s.keepBothLanguages)
                .also { it.onChange { on -> update { copy(keepBothLanguages = on) } } }
            keepWarm = toggleRow("Keep loaded while the server is used", "Faster switch, more memory", app.dev.load().keepLocalWarm)
                .also { it.onChange { on -> saveDev(app.dev.load().copy(keepLocalWarm = on)) } }
        }
        col.sectionLabel("On-device engine")
        col.card {
            asr = choiceRows(
                listOf(
                    DevUi.Choice(AsrEngine.WHISPER, "Whisper", "Many languages"),
                    DevUi.Choice(AsrEngine.PARAKEET, "Parakeet", "English only, more accurate"),
                ),
                if (s.asrEngine == AsrEngine.PARAKEET) AsrEngine.PARAKEET else AsrEngine.WHISPER,
            ) { e -> update { copy(asrEngine = e) } }
        }
        col.sectionLabel("Models")
        col.card {
            whisper = navRow(R.drawable.ic_set_mic, "Speech model (whisper)") { activity.startActivity(Intent(activity, ModelImportActivity::class.java)) }
            parakeet = navRow(R.drawable.ic_set_mic, "Parakeet model folder") { activity.startActivity(ModelImportActivity.parakeetIntent(activity)) }
            llm = navRow(R.drawable.ic_set_sparkle, "AI cleanup model") { activity.startActivity(ModelImportActivity.llmIntent(activity)) }
            // The short name ("qwen2.5-0.5b") on one line: a long file name wrapped mid-word (the page shows the full name).
            llm?.subtitle?.apply { isSingleLine = true; ellipsize = android.text.TextUtils.TruncateAt.MIDDLE }
        }
        refresh()
    }

    /** Model name, language · size · import date. Import button below. */
    private fun LinearLayout.modelBlock() = with(ui) {
        val title = tv("", TypeScale.ROW, p.text, TypeScale.W_MEDIUM)
        val sub = tv("", TypeScale.SUB, p.muted).apply { setPadding(0, dp(2), 0, 0) }
        val texts = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL; addView(title); addView(sub)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(DevUi.ROW_MIN_DP)
            setPadding(dp(20), dp(16), dp(16), dp(8))
            isFocusable = true
            addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f))
        }
        val button = outlinedButton("Import another model") {
            activity.startActivity(when (modelPage) {
                Screen.PARAKEET -> ModelImportActivity.parakeetIntent(activity)
                Screen.HEBREW -> ModelImportActivity.hebrewIntent(activity)
                else -> Intent(activity, ModelImportActivity::class.java)
            })
        }
        // One block in the card (no divider between the model and its button).
        addView(LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL
            addView(row)
            addView(button, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                marginStart = dp(20); marginEnd = dp(20); topMargin = dp(4); bottomMargin = dp(16)
            })
        })
        modelTitle = title; modelSub = sub; modelRow = row; importButton = button
    }

    // ---- refresh ----

    fun refresh() {
        val d = app.dev.load()
        val s = app.settings.load()
        refreshModel(s)
        asr?.select(if (s.asrEngine == AsrEngine.PARAKEET) AsrEngine.PARAKEET else AsrEngine.WHISPER)
        whisper?.setSubtitle(fileName(app.settings.modelPath) ?: "None imported")
        parakeet?.setSubtitle(fileName(app.settings.parakeetPath) ?: "None imported")
        llm?.setSubtitle(SettingsSummary.shortModel(fileName(app.settings.llmModelPath)) ?: "None imported")
        keepWarm?.let { if (it.isChecked != d.keepLocalWarm) it.isChecked = d.keepLocalWarm }
        keepBoth?.let {
            if (it.isChecked != s.keepBothLanguages) it.isChecked = s.keepBothLanguages
            it.setDescription(keepBothSummary(s))
        }
    }

    private fun fileName(path: String?) = path?.let { File(it).name }

    private fun keepBothSummary(s: Settings = app.settings.load()) =
        SettingsSummary.keepBothLanguages(app.engine.hebrewModel() != null, app.engine.defaultModelInstalled(s))

    /** Without a Murmur server, the page with the model to begin with (D238); null: nothing to download. */
    private fun offered(): Screen? {
        if (app.dev.load().serverConfigured) return null
        val page = PhoneModels.recommended(app)?.let(ServerSlots::screenOf)
        return if (page == Screen.HEBREW && app.engine.hebrewModel() != null) Screen.WHISPER else page
    }

    private fun refreshModel(s: Settings) {
        val title = modelTitle ?: return
        val pk = s.asrEngine == AsrEngine.PARAKEET && app.settings.parakeetPath != null
        val path = if (pk) app.settings.parakeetPath else app.settings.modelPath
        val f = path?.let(::File)?.takeIf { it.exists() }
        val engine = if (pk) AsrEngine.PARAKEET else AsrEngine.WHISPER
        modelPage = if (s.asrEngine == AsrEngine.PARAKEET) Screen.PARAKEET else Screen.WHISPER
        if (f == null) {
            val offered = offered()
            offered?.let { modelPage = it }
            title.text = if (offered != null) "No model yet" else "No model imported"
            modelSub?.text = if (offered != null) "Download one to dictate on this phone, offline" else "Import one to dictate without the Murmur server or the internet"
            importButton?.text = if (offered != null) "Choose a model" else "Import a model"
        } else {
            title.text = (if (pk) "Parakeet" else "Whisper") + " · " + (SettingsSummary.shortModel(f.name) ?: f.name)
            val bytes = if (f.isDirectory) f.walk().filter { it.isFile }.sumOf { it.length() } else f.length()
            modelSub?.text = SettingsSummary.modelLine(engine, f.name, bytes, f.lastModified()) {
                java.text.SimpleDateFormat("MMM d", java.util.Locale.getDefault()).format(java.util.Date(it))
            }
            importButton?.text = "Import another model"
        }
        modelRow?.contentDescription = "${title.text}, ${modelSub?.text}"
        hebrewRow?.setSubtitle(SettingsSummary.hebrewModel(app.engine.hebrewModel()?.second?.label))
    }

    // ---- changes (apply at once, store + live router) ----

    private fun saveDev(s: DevSettings) {
        app.dev.save(s)
        app.engine.applyDevSettings(app.dev.load())
        refresh()
    }
}
