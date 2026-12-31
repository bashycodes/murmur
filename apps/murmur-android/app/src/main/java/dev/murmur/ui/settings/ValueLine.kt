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

/** A row's value. */
internal class ValueLine(val view: View, val value: TextView, private val put: (String) -> Unit) {
    private var shown: String? = null

    /** Only touches a value that changed: TalkBack's place stays put. */
    fun show(v: String) { if (v != shown) { shown = v; put(v) } }
}

/** [onClick] null = not tappable. */
internal fun DevUi.valueLine(col: LinearLayout, title: String, value: String = "", sub: String = "", onClick: (() -> Unit)?): ValueLine = with(col) {
    val r = valueRow(null, title, value, sub, onClick)
    ValueLine(r.view, r.value, r::set).also { it.show(value) }
}

/** What [cantStart] says of the place itself: short, so that it fits beside a title. */
internal const val NEEDS = "Needs "
private const val NEEDS_OK = "${NEEDS}your OK"

/** Where [f] runs, or that it waits there for OpenRouter's OK. */
internal fun placeOrOk(d: DevSettings, f: Fn): String = if (f in Functions.waiting(d, f)) NEEDS_OK else (Functions.engine(d, f) ?: Engine.OFF).label

/** Why [f] doesn't even start at the place chosen for it; null = it is tried there. */
internal fun cantStart(d: DevSettings, setup: Functions.Setup, f: Fn): String? {
    val e = Functions.engine(d, f) ?: Engine.OFF
    return Functions.missing(d, setup, f, e) ?: when {
        f in Functions.unconsented(d.functions, d.openRouterConsent) -> NEEDS_OK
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
