package dev.murmur.ui.settings

import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.R
import dev.murmur.data.LanguageDefault
import dev.murmur.data.Settings
import dev.murmur.service.SpeechPlayer
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity

/** The [SettingsActivity.EXTRA_LANG] language's offline voices, Automatic first; each with a play-sample button at the Reading speed. */
internal class VoicePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    private val lang = host.intent.getStringExtra(SettingsActivity.EXTRA_LANG).orEmpty()
    override val title = "${LanguageDefault.name(lang)} voice"
    private val player = SpeechPlayer(host.applicationContext)
    private lateinit var list: LinearLayout
    private lateinit var empty: TextView

    override fun build(col: LinearLayout): Unit = with(ui) {
        list = col.card { }
        empty = col.note("").apply { visibility = View.GONE }
        rows(emptyList())
        SpeechPlayer.installedVoices(host) { if (!host.isDestroyed) rows(it) }
    }

    override fun onPause() = player.stop()

    private fun play(name: String) = player.speak(SpeechPlayer.sample(lang), lang, app.settings.load().readAloudSpeed, name, notice = {}) { error ->
        if (error != null && !host.isDestroyed) Toast.makeText(host, error, Toast.LENGTH_SHORT).show()
    }

    private fun rows(installed: List<SpeechPlayer.Installed>): Unit = with(ui) {
        list.removeAllViews()
        val mine = installed.filter { Settings.voiceLanguage(it.locale) == lang }
        val labels = SpeechPlayer.labels(mine)
        val current = app.settings.load().readAloudVoices[lang].orEmpty()
        val missing = current.takeIf { c -> c.isNotEmpty() && mine.none { it.name == c } }
        val choices = listOf(DevUi.Choice("", "Automatic", "A ${LanguageDefault.name(lang)} voice the phone picks")) +
            mine.map { DevUi.Choice(it.name, labels.getValue(it.name), it.name) } +
            listOfNotNull(missing?.let { DevUi.Choice(it, it, "Not installed now: reads as Automatic") })
        fun playButton(name: String) =
            iconButton(R.drawable.ic_scr_play, "Play a sample of ${if (name.isEmpty()) "Automatic" else labels[name] ?: name}") { play(name) }
        list.choiceRows(choices, current, trailing = ::playButton) { v ->
            host.applyNow { copy(readAloudVoices = if (v.isEmpty()) readAloudVoices - lang else readAloudVoices + (lang to v)) }
        }
        empty.text = "No ${LanguageDefault.name(lang)} voice. Add one in text-to-speech settings."
        empty.visibility = if (mine.isEmpty()) View.VISIBLE else View.GONE
    }
}
