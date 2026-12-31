package dev.murmur.ui.settings

import android.widget.LinearLayout
import dev.murmur.core.Style
import dev.murmur.core.Styles
import dev.murmur.data.AppStyles
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.WritingStyle
import dev.murmur.policy.AppCategorizer.Category
import dev.murmur.ui.AppStylesPage
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.styleRow

/** The writing style of each group of apps, and the apps moved to another group ([AppStylesPage]). */
internal class StylePage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.STYLE)
    private val apps = AppStylesPage(host, ui)
    private lateinit var groups: LinearLayout

    /** What [groups] shows. */
    private var shown: Styles? = null

    /** Styles the dialog doesn't offer again, by the group that left them here: Undo brings one back. */
    private val gone = LinkedHashMap<Category, Style>()

    override fun build(col: LinearLayout): Unit = with(ui) {
        shown = null
        groups = col.card { }
        col.sectionLabel("Apps")
        apps.build(col)
        fill()
    }

    override fun refresh() {
        fill()
        apps.refresh()
    }

    private fun fill(): Unit = with(ui) {
        val styles = app.settings.load().styles
        if (styles == shown) return
        shown = styles
        groups.removeAllViews()
        // Code has one style: nothing to choose.
        for (b in WritingStyle.BUCKETS) if (b.category != Category.CODE) {
            val name = AppStyles.groupName(b.category)
            groups.item {
                styleRow(ui, name, WritingStyle.name(b.get(styles))) { pick(b, name) }
                gone[b.category]?.let { was -> actionLine("$name was ${WritingStyle.name(was)}.", "Undo" to { gone -= b.category; set(b, was) }) }
            }
        }
    }

    private fun pick(b: WritingStyle.Bucket, name: String) {
        val now = b.get(app.settings.load().styles)
        ui.choose(name, WritingStyle.choicesFor(now).map { DevUi.Choice(it.style, it.name, it.preview) }, now) { style ->
            if (WritingStyle.CHOICES.none { it.style == now }) gone[b.category] = now
            set(b, style)
        }
    }

    private fun set(b: WritingStyle.Bucket, style: Style) = host.applyNow { copy(styles = b.set(styles, style)) }
}

/** Old links to the list of apps open the page that holds it now. */
internal typealias AppGroupsPage = StylePage
