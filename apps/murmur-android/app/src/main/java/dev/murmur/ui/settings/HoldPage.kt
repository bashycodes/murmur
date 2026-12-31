package dev.murmur.ui.settings

import android.view.Gravity
import android.view.View
import android.widget.LinearLayout
import dev.murmur.R
import dev.murmur.data.Carousel
import dev.murmur.data.Plugins
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.TypeScale

/** What the wheel over a held bubble shows, and in what order (D168). */
internal class HoldPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.HOLD)
    /** "Change order" shows ↑ / ↓ instead of the switches. */
    private var reordering = false

    override fun build(col: LinearLayout): Unit = with(ui) {
        col.note(INTRO)
        col.sectionLabel("ON THE CAROUSEL")
        lateinit var box: LinearLayout
        lateinit var order: DevUi.OrderRow
        col.card {
            box = LinearLayout(ctx).apply {
                orientation = LinearLayout.VERTICAL
                dividerDrawable = this@card.dividerDrawable
                showDividers = LinearLayout.SHOW_DIVIDER_MIDDLE
            }.also(::addView)
            order = OrderRow { reordering = !reordering; fillCarousel(box); order.show(reordering); reordering }
            addView(order.view)
        }
        fillCarousel(box)
    }

    /** The Carousel's rows: a show / hide switch each (Translate with its language), or ↑ / ↓ while reordering. */
    private fun fillCarousel(box: LinearLayout): Unit = with(ui) {
        box.removeAllViews()
        val plugins = Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty().filter { it.offered }
        // D170: Auto goes last the first time it is listed, and stays there.
        val routable = plugins.size
        val s = app.settings.load().let { s -> s.carousel.withAutoPlaced(plugins.map { it.id }, routable)?.let { s.copy(carousel = it).also(app.settings::save) } ?: s }
        val keys = s.carousel.keys(plugins.map { it.id }, routable)
        keys.forEachIndexed { i, key ->
            val p = plugins.firstOrNull { Carousel.plugin(it.id) == key }
            val (title, desc) = when (key) {
                Carousel.READ_ALOUD -> "Read aloud" to "With selected text: reads it to you"
                Carousel.COMMAND -> "Command Mode" to "Say what to write or change"
                Carousel.TRANSLATE -> "Translate" to "Types what you say, translated"
                Carousel.COPY_LAST -> "Copy last" to "Copies your last dictation again"
                Carousel.AUTO -> "Auto" to "Picks the plugin that fits what you say"
                else -> (p?.name ?: key) to (p?.let(Plugins::does) ?: "")
            }
            if (reordering) box.addView(orderRow(i, keys.size, title) { dir ->
                host.applyNow { copy(carousel = carousel.moved(keys, key, dir)) }
                fillCarousel(box)
            }) else {
                box.toggleRow(title, desc, s.carousel.shows(key)).onChange { on -> host.applyNow { copy(carousel = carousel.withShown(key, on)) } }
                if (key == Carousel.TRANSLATE) box.navRow(null, "Translate into", host.translateName(s.translateTo)) { host.pickTranslateTo { fillCarousel(box) } }
            }
        }
    }

    /** One item while reordering: its place, its name, ↑ and ↓. */
    private fun orderRow(i: Int, n: Int, title: String, move: (Int) -> Unit): View = with(ui) {
        LinearLayout(ctx).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            minimumHeight = (DevUi.ROW_MIN_DP * host.resources.displayMetrics.density).toInt()
            val d = host.resources.displayMetrics.density
            setPadding((20 * d).toInt(), (10 * d).toInt(), (8 * d).toInt(), (10 * d).toInt())
            addView(rankSquare(i + 1).apply { (layoutParams as? LinearLayout.LayoutParams)?.marginEnd = (14 * d).toInt() })
            addView(tv(title, TypeScale.ROW, p.text, TypeScale.W_MEDIUM).apply {
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }, LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f))
            addView(iconButton(R.drawable.ic_dev_up, "Move $title up") { move(-1) }.apply { isEnabled = i > 0; alpha = if (i > 0) 1f else 0.3f })
            addView(iconButton(R.drawable.ic_dev_down, "Move $title down") { move(+1) }.apply { isEnabled = i < n - 1; alpha = if (i < n - 1) 1f else 0.3f })
            isFocusable = true
            contentDescription = "${i + 1}. $title"
        }
    }

    companion object {
        /** UX A13: the first line, above the list. */
        const val INTRO = "Hold the bubble to open the Carousel: these items, in this order."
    }
}
