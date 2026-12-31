package dev.murmur.ui.settings

import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.data.LanguageDefault
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity

/** The dictation language, and which one the next dictation uses. */
internal class LanguagePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.LANGUAGE)
    private lateinit var effective: TextView

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        val phone = java.util.Locale.getDefault().getDisplayLanguage(java.util.Locale.ENGLISH)
        col.sectionLabel("DICTATION LANGUAGE")
        effective = col.note("")
        col.card {
            val choices = SettingsPages.languageChoices(s.language, phone, app.keyboardLanguage()).map { (code, name) ->
                DevUi.Choice(
                    code, name,
                    when (code) {
                        Settings.LANGUAGE_AUTO -> "Detected from your speech"
                        Settings.LANGUAGE_KEYBOARD -> "Follows your keyboard's language"
                        Settings.LANGUAGE_UNSET -> "If the speech model supports it, else Automatic"
                        else -> ""
                    },
                )
            }
            choiceRows(choices, s.language) { code -> host.applyNow { copy(language = code) } }
        }
    }

    override fun refresh() {
        val s = app.settings.load()
        val r = app.resolveLanguage(s, app.dictationGoesOffPhone())
        effective.text = "Next dictation: " + LanguageDefault.label(s.language, r.language, r.source)
    }
}
