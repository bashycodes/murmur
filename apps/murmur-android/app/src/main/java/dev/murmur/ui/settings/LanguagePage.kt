package dev.murmur.ui.settings

import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HebrewModels
import dev.murmur.data.LanguageDefault
import dev.murmur.data.ModelPages
import dev.murmur.data.PhoneLanguages
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.ui.DevUi
import dev.murmur.ui.GetModel
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.Tone
import java.util.Locale

/** The dictation language: the likely ones, then every other one, with the speech model a language still needs. */
internal class LanguagePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.LANGUAGE)

    private class Row(val code: String, val box: LinearLayout, val group: DevUi.ChoiceGroup<String>)

    /** The lists keep the order they opened with, also when the phone is turned: a row that is picked stays under the finger. */
    private val opened = host.intent.getStringExtra(OPENED) ?: app.settings.load().language.also { host.intent.putExtra(OPENED, it) }
    private var firstRows = emptyList<Row>()
    private var listRows = emptyList<Row>()
    private lateinit var firstBox: LinearLayout
    private lateinit var listBox: LinearLayout
    private var query = ""
    /** What the first card is drawn from; drawn again only when it changed. */
    private var drawn: Any? = null
    private var offers = emptyList<Offer>()
    /** Where each of [offers] stands; null = its language is not in the list now. */
    private var offerViews = emptyList<Pair<LinearLayout, ViewGroup>?>()
    private val onDownload = { update() }

    override fun build(col: LinearLayout): Unit = with(ui) {
        drawn = null
        firstBox = col.item { }
        col.searchField("Search languages", query) { q -> query = q.trim(); fillList(); showOffers() }
        listBox = col.item { }
        update()
    }

    override fun refresh() {
        ServerDownloads.listen(onDownload)
        update()
    }

    override fun onPause() = ServerDownloads.unlisten(onDownload)

    /** "Keyboard language" and "Phone language" are offered only while one is chosen. */
    private fun followed(code: String) = code == Settings.LANGUAGE_KEYBOARD || code == Settings.LANGUAGE_UNSET

    private fun languages() = SettingsPages.languageRows(opened, app.keyboardLanguages(), Locale.getDefault().language)

    private fun update() {
        val s = app.settings.load()
        val left = opened.takeIf { followed(it) && it != s.language }
        val first = languages().first.filter { it.first != left }
        val now = listOf(first, left, automatic(s))
        if (now != drawn) {
            drawn = now
            firstBox.removeAllViews()
            with(ui) {
                firstBox.card {
                    firstRows = rows(first)
                    left?.let { code -> actionLine("${languages().first.last().second} is off.", "Undo" to { host.applyNow { copy(language = code) } }) }
                }
            }
            fillList()
        }
        for (r in firstRows + listRows) r.group.select(s.language)
        showOffers()
    }

    private fun LinearLayout.rows(items: List<Pair<String, String>>): List<Row> = with(ui) {
        val s = app.settings.load()
        items.map { (code, name) ->
            lateinit var group: DevUi.ChoiceGroup<String>
            val box = item {
                val line = if (code == Settings.LANGUAGE_AUTO) automatic(s) else ""
                group = choiceRows(listOf(DevUi.Choice(code, name, line)), s.language) { host.applyNow { copy(language = it) } }
            }
            Row(code, box, group)
        }
    }

    private fun fillList() = with(ui) {
        listBox.removeAllViews()
        val all = languages()
        val found = if (query.isEmpty()) all.rest
        else (all.first.filter { !followed(it.first) } + all.rest).filter { it.second.contains(query, ignoreCase = true) }.sortedBy { it.second }
        listRows = emptyList()
        if (found.isEmpty()) listBox.note("No language called “$query”") else listBox.card { listRows = rows(found) }
    }

    private fun runsOnPhone(code: String): Boolean {
        val d = app.dev.load()
        val own = if (HebrewModels.isHebrew(code)) Functions.engine(d, Fn.HEBREW_SPEECH) else null
        return (own ?: Functions.engine(d, Fn.SPEECH)) == Engine.DEVICE
    }

    /** What Automatic does with the models that are here. */
    private fun automatic(s: Settings): String {
        val speech = Functions.engine(app.dev.load(), Fn.SPEECH)
        val model = PhoneLanguages.current(app)
        val hebrew = app.engine.hebrewModel() != null
        return when {
            speech != null && speech != Engine.DEVICE && speech != Engine.OFF -> HEARS
            model?.multilingual == true || app.engine.lidPath(s.copy(language = Settings.LANGUAGE_AUTO)) != null -> HEARS
            model != null && !hebrew -> "English only with this speech model"
            model == null && hebrew -> "Hebrew only with this speech model"
            else -> "Follows your keyboard"
        }
    }

    // ---- the speech model a language needs ----

    /** [button] null = nothing to tap. */
    private data class Offer(val under: String, val code: String, val text: String, val button: String?, val running: Boolean = false) {
        fun row() = if (running) copy(text = "") else this
    }

    private fun offers(): List<Offer> {
        val s = app.settings.load()
        if (s.language != Settings.LANGUAGE_AUTO) return listOfNotNull(PhoneLanguages.missing(app)?.let { offer(it, it) })
        return app.keyboardLanguages().mapNotNull(LanguageDefault::normalize).distinct()
            .filter { it in LanguageDefault.WHISPER_LANGUAGES && runsOnPhone(it) && !PhoneLanguages.runs(app, it) }
            .map { offer(Settings.LANGUAGE_AUTO, it) }
    }

    private fun offer(under: String, code: String): Offer {
        val name = LanguageDefault.name(code)
        val model = PhoneModels.recommended(app, LanguageDefault.normalize(code))
        val job = ServerDownloads.job
        if (job != null && job.modelId == model?.id)
            return Offer(under, code, "Downloading the $name model, ${if (job.total > 0) job.done * 100 / job.total else 0}%", "Stop", running = true)
        PhoneLanguages.installedFor(app, code)?.let { return Offer(under, code, "$name needs a speech model.", "Use $it") }
        val size = GetModel.size(app, code)
        if (size == 0L) return Offer(under, code, "No $name speech model fits this phone.", null)
        val failed = ServerDownloads.last?.takeIf { it.modelId == model?.id && it.tone == Tone.BAD }?.text
        return Offer(under, code, failed ?: "$name needs a speech model.", "Get ${ModelPages.size(size)}")
    }

    private fun showOffers() {
        val now = offers()
        val boxes = now.map { o -> (firstRows + listRows).firstOrNull { it.code == o.under }?.box }
        // A download's progress changes only the words: read out once, not at every percent.
        if (now.map(Offer::row) == offers.map(Offer::row) && boxes == offerViews.map { it?.first }) {
            now.zip(offerViews) { o, v -> (v?.second?.getChildAt(0) as? TextView)?.text = o.text }
            return
        }
        for (v in offerViews.filterNotNull()) v.first.removeView(v.second)
        offers = now
        offerViews = now.zip(boxes) { o, box ->
            val button = o.button?.let { it to { tap(o) } }
            box?.let { it to with(ui) { it.actionLine(o.text, *listOfNotNull(button).toTypedArray()) } as ViewGroup }
        }
    }

    private fun tap(o: Offer) {
        if (o.running) ServerDownloads.job?.cancel?.set(true) else GetModel.start(ui, o.code, ::update)
    }

    private companion object {
        const val HEARS = "Murmur hears which one"
        const val OPENED = "opened_language"
    }
}
