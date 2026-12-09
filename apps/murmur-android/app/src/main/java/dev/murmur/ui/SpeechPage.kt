package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.core.AsrEngine
import dev.murmur.data.DevSettings
import dev.murmur.data.Settings
import dev.murmur.data.SettingsSummary
import java.io.File

/**
 * Settings → Speech to text ([dev.murmur.data.SettingsPages.Page.SPEECH], AndroidSpeech.dc.html):
 *   Engine         D178: which engine transcribes is chosen on Settings → Functions; this row says
 *                  which and opens it (the ranked list and its switches are gone).
 *   On this phone  the model in use (name, language, size, import date) → engine choice and imports;
 *                  "Import another model"; "Hebrew model" (D37: visible here, not only on the engine
 *                  page); Keep both languages loaded (D54); keep it loaded (hybrid). Live
 *                  transcription has no switch: always on (D114).
 * "Use dictionary words" from the design is left out: D138 fixed it on (Parakeet always uses the
 * dictionary words), so there is no switch.
 */
internal class SpeechPage(
    private val activity: Activity,
    private val ui: DevUi,
    /** SettingsActivity.applyNow: writes [Settings] and runs its effects. */
    private val update: (Settings.() -> Settings) -> Unit,
    /** Opens the on-device engine page (whisper / Parakeet, imports). */
    private val openEngine: () -> Unit,
    /** Opens Settings → Functions. */
    private val openFunctions: () -> Unit,
) {
    private val app get() = MurmurApp.of(activity)
    private var engineRow: DevUi.NavRow? = null
    private var modelTitle: TextView? = null
    private var modelSub: TextView? = null
    private var modelRow: View? = null
    private var importButton: android.widget.Button? = null
    private var hebrewRow: DevUi.NavRow? = null
    private var keepWarm: DevUi.ToggleRow? = null
    private var keepBoth: DevUi.ToggleRow? = null

    private fun dp(v: Int) = (v * activity.resources.displayMetrics.density).toInt()

    fun render(col: LinearLayout) = with(ui) {
        col.note("One engine transcribes. If it fails, the dictation stops with a message naming it.")
        col.card { engineRow = navRow(R.drawable.ic_set_mic, SettingsSummary.ENGINE_ROW, "") { openFunctions() } }
        val s = app.settings.load()
        col.sectionLabel("On this phone")
        col.card {
            modelBlock()
            // D37: the Hebrew model was only reachable through the model block → engine page.
            hebrewRow = navRow(R.drawable.ic_set_language, "Hebrew model") { activity.startActivity(ModelImportActivity.hebrewIntent(activity)) }
            // D54: applies at the next dictation (it reloads once then).
            keepBoth = toggleRow("Keep both languages loaded", keepBothSummary(), s.keepBothLanguages)
                .also { it.onChange { on -> update { copy(keepBothLanguages = on) } } }
            keepWarm = toggleRow("Keep loaded while the server is used", "Ready at once when you switch to the phone, at the cost of memory", app.dev.load().keepLocalWarm)
                .also { it.onChange { on -> saveDev(app.dev.load().copy(keepLocalWarm = on)) } }
        }
        refresh()
    }

    /** Model name, language · size · import date; the block opens the engine page. Import button below. */
    private fun LinearLayout.modelBlock() = with(ui) {
        val title = tv("", TypeScale.ROW, p.text, TypeScale.W_MEDIUM)
        val sub = tv("", TypeScale.SUB, p.muted).apply { setPadding(0, dp(2), 0, 0) }
        val texts = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL; addView(title); addView(sub)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        }
        val chevron = ImageView(ctx).apply {
            setImageResource(R.drawable.ic_lw_chevron); imageTintList = android.content.res.ColorStateList.valueOf(p.text)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }
        val row = LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = dp(DevUi.ROW_MIN_DP)
            setPadding(dp(20), dp(16), dp(16), dp(8))
            isClickable = true; isFocusable = true
            background = android.graphics.drawable.RippleDrawable(android.content.res.ColorStateList.valueOf((p.text and 0x00FFFFFF) or 0x22000000), null, null)
            setOnClickListener { openEngine() }
            addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = dp(12) })
            addView(chevron, LinearLayout.LayoutParams(dp(22), dp(22)))
        }
        val button = outlinedButton("Import another model") {
            val pk = app.settings.load().asrEngine == AsrEngine.PARAKEET
            activity.startActivity(if (pk) ModelImportActivity.parakeetIntent(activity) else Intent(activity, ModelImportActivity::class.java))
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
        engineRow?.setSubtitle(SettingsSummary.functionLine(dev.murmur.data.Functions.Fn.SPEECH, d, s, app.functionsSetup(s)))
        refreshModel(s)
        keepWarm?.let { if (it.isChecked != d.keepLocalWarm) it.isChecked = d.keepLocalWarm }
        keepBoth?.let {
            if (it.isChecked != s.keepBothLanguages) it.isChecked = s.keepBothLanguages
            it.setDescription(keepBothSummary(s))
        }
    }

    private fun fileName(path: String?) = path?.let { File(it).name }

    private fun keepBothSummary(s: Settings = app.settings.load()) =
        SettingsSummary.keepBothLanguages(app.engine.hebrewModel() != null, app.engine.defaultModelInstalled(s))

    private fun refreshModel(s: Settings) {
        val title = modelTitle ?: return
        val pk = s.asrEngine == AsrEngine.PARAKEET && app.settings.parakeetPath != null
        val path = if (pk) app.settings.parakeetPath else app.settings.modelPath
        val f = path?.let(::File)?.takeIf { it.exists() }
        val engine = if (pk) AsrEngine.PARAKEET else AsrEngine.WHISPER
        if (f == null) {
            title.text = "No model imported"
            modelSub?.text = "Import one to dictate without your server or the internet"
            importButton?.text = "Import a model"
        } else {
            title.text = (if (pk) "Parakeet" else "Whisper") + " · " + (SettingsSummary.shortModel(f.name) ?: f.name)
            val bytes = if (f.isDirectory) f.walk().filter { it.isFile }.sumOf { it.length() } else f.length()
            modelSub?.text = SettingsSummary.modelLine(engine, f.name, bytes, f.lastModified()) {
                java.text.SimpleDateFormat("MMM d", java.util.Locale.getDefault()).format(java.util.Date(it))
            }
            importButton?.text = "Import another model"
        }
        modelRow?.contentDescription = "${title.text}, ${modelSub?.text}. Engine and models"
        hebrewRow?.setSubtitle(SettingsSummary.hebrewModel(app.engine.hebrewModel()?.second?.label))
    }

    // ---- changes (apply at once, store + live router) ----

    private fun saveDev(s: DevSettings) {
        app.dev.save(s)
        app.engine.applyDevSettings(app.dev.load())
        refresh()
    }
}
