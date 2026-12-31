package dev.murmur.ui.settings

import android.text.format.DateFormat
import android.view.View
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.data.CloudPage
import dev.murmur.data.DevSettings
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.ui.DevUi
import java.util.Date

/** A row's value: at its end, or under the title at a large font, where a value beside it breaks the title inside a word. */
internal class ValueLine(val view: View, val value: TextView, private val put: (String) -> Unit) {
    private var shown: String? = null

    /** Only touches a value that changed: TalkBack's place stays put. */
    fun show(v: String) { if (v != shown) { shown = v; put(v) } }
}

/** [onClick] null = not tappable. */
internal fun DevUi.valueLine(col: LinearLayout, title: String, value: String = "", sub: String = "", onClick: (() -> Unit)?): ValueLine = with(col) {
    if (ctx.resources.configuration.fontScale <= 1.3f) return valueRow(null, title, value, sub, onClick).let { r -> ValueLine(r.view, r.value, r::set).also { it.show(value) } }
    val r = navRow(null, title, chevron = onClick != null) { onClick?.invoke() }
    if (onClick == null) { r.view.isClickable = false; r.view.background = null }
    return ValueLine(r.view, r.subtitle) { v -> r.setSubtitle(listOf(v, sub).filter(String::isNotEmpty).joinToString("\n")) }.also { it.show(value) }
}

/** What [cantStart] says of the place itself: short, so that it fits beside a title. */
internal const val NEEDS = "Needs "

/** Why [f] doesn't even start at the place chosen for it; null = it is tried there. */
internal fun cantStart(d: DevSettings, setup: Functions.Setup, f: Fn): String? {
    val e = Functions.engine(d, f) ?: Engine.OFF
    return Functions.missing(d, setup, f, e) ?: when {
        f in Functions.unconsented(d.functions, d.openRouterConsent) -> "${NEEDS}your OK"
        e == Engine.OWN_AI && CloudPage.keyElsewhere(d, setup.ownAiKey) != null -> "${NEEDS}its key"
        else -> null
    }
}

/** "On", "Off" or "Hidden until 14:35", in the phone's own 12 or 24 h. */
internal fun bubbleValue(app: MurmurApp): String {
    val b = app.bubbleStatus.value
    val until = b.snoozedUntilMs?.takeIf { it > System.currentTimeMillis() }
    return when {
        !b.running -> "Off"
        until != null -> "Hidden until " + DateFormat.getTimeFormat(app).format(Date(until))
        else -> "On"
    }
}
