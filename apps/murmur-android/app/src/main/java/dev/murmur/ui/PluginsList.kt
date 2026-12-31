package dev.murmur.ui

import android.app.Activity
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.LinearLayout
import android.widget.PopupMenu
import android.widget.Switch
import dev.murmur.MurmurApp
import dev.murmur.data.Functions
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import kotlin.concurrent.thread

/** Commands & plugins, the job a plugin's AI step runs on, has a place that can run it. */
internal fun pluginsAiReady(app: MurmurApp): Boolean {
    val d = app.dev.load()
    val e = Functions.engine(d, Functions.Fn.COMMANDS) ?: Functions.Engine.OFF
    return e != Functions.Engine.OFF && Functions.missing(d, app.functionsSetup(), Functions.Fn.COMMANDS, e) == null &&
        Functions.Fn.COMMANDS !in Functions.unconsented(d.functions, d.openRouterConsent)
}

/**
 * Every plugin as a row (its icon on a colour from its id, the name, what it still needs, its switch), and the ⋮
 * [menu]: the content of the Plugins tab and of [PluginsActivity]. A row opens [PluginEditorActivity]. The store is the
 * PC's `voice_actions` block, read and changed only through [Plugins]; the host calls [load] whenever it shows, so an
 * edit is there when you come back.
 */
internal class PluginsList(private val activity: Activity, private val ui: DevUi) {
    private val app get() = MurmurApp.of(activity)
    val view = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    private var pcOnly: DevUi.Expander? = null
    /** The plugins without their key when last checked: said at once, so a row seldom changes after it shows. */
    private var keyless = emptySet<String>()
    /** Each row's line saying what it needs, written again. */
    private val says = HashMap<String, () -> Unit>()
    private var loads = 0

    /** For the host, whenever it shows: the plugins as stored now. */
    fun load(): Unit = with(ui) {
        val box = view
        val open = pcOnly?.expanded == true
        pcOnly = null
        box.removeAllViews()
        says.clear()
        val rows = Plugins.rows(app.settings.voiceActions).getOrElse { e ->
            box.banner().show(e.message.orEmpty(), Tone.BAD)
            return@with
        }
        if (rows.isEmpty()) box.card { emptyState(PluginsActivity.EMPTY, PluginsActivity.EMPTY_HINT) }
        val aiReady = rows.none { it.hasAi } || pluginsAiReady(app)
        // One the phone can fix stays with the others, though it can't run yet.
        val (here, pc) = rows.partition { it.runnable || it.editable }
        if (here.isNotEmpty()) box.card { here.forEach { addView(row(it, aiReady)) } }
        if (pc.isNotEmpty()) box.card { pcOnly = expandRow(null, PluginsActivity.PC_ONLY, "", open) { pc.forEach { addView(row(it, aiReady)) } } }
        findKeyless(rows.filter { it.keyHeader.isNotEmpty() })
    }

    /** Which of [rows] miss their key: each is a decryption, so off the main thread. */
    private fun findKeyless(rows: List<PluginRow>) {
        val load = ++loads
        if (rows.isEmpty()) { keyless = emptySet(); return }
        thread(name = "plugin-keys") {
            val now = rows.filter { Plugins.needsKey(app.cloudKeys, it) }.map { it.id }.toSet()
            activity.runOnUiThread {
                if (load != loads) return@runOnUiThread
                val changed = (now - keyless) + (keyless - now)
                keyless = now
                for (id in changed) says[id]?.invoke()
            }
        }
    }

    /** What [r] still needs before it can run, in a word or two; "" = nothing. */
    private fun problem(r: PluginRow, aiReady: Boolean) = when {
        r.problem.isNotEmpty() -> r.problem
        r.id in keyless -> PluginsActivity.NEEDS_KEY
        r.hasAi && !aiReady -> PluginsActivity.NEEDS_AI
        else -> ""
    }

    /** One plugin: icon, name (two lines, no preview), what it needs, and its switch (off-limits when it can't run here). */
    private fun row(r: PluginRow, aiReady: Boolean): View = with(ui) {
        val glyph = PluginsActivity.glyph(ui, r)
        val name = tv(r.name, TypeScale.ROW, if (r.runnable) p.text else p.muted, TypeScale.W_MEDIUM).apply {
            maxLines = 2; ellipsize = android.text.TextUtils.TruncateAt.END
            textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        }
        val texts = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL; addView(name) }
        val sw: Switch = designSwitch(r.enabled && r.runnable).apply {
            isEnabled = r.runnable
            minHeight = dp(48); minimumHeight = dp(48)
            contentDescription = r.name
            setOnCheckedChangeListener { _, on -> setOn(r, on) }
        }
        LinearLayout(activity).apply {
            orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL
            setPadding(dp(20), dp(14), dp(20), dp(14))
            minimumHeight = dp(72)
            background = ripple(null)
            isClickable = true; isFocusable = true
            setOnClickListener { activity.startActivity(PluginEditorActivity.edit(activity, r.id)) }
            addView(glyph, LinearLayout.LayoutParams(dp(40), dp(40)).apply { marginEnd = dp(14) })
            addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = dp(12) })
            addView(sw)
            says[r.id] = {
                val problem = problem(r, aiReady)
                if (texts.childCount > 1) texts.removeViewAt(1)
                if (problem.isNotEmpty()) texts.addView(badge(problem, if (problem == PluginsActivity.WINDOWS_ONLY) DevUi.BadgeTone.WARNING else DevUi.BadgeTone.NEUTRAL),
                    LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply { topMargin = dp(3) })
                contentDescription = listOf(r.name, problem).filter { it.isNotEmpty() }.joinToString(", ")
            }.also { it() }
            for (i in 0 until childCount) if (getChildAt(i) !== sw) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            accessibilityDelegate = object : View.AccessibilityDelegate() {
                override fun onInitializeAccessibilityNodeInfo(host: View, info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(host, info)
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction(AccessibilityNodeInfo.ACTION_CLICK, "Edit"))
                }
            }
        }
    }

    private fun setOn(r: PluginRow, on: Boolean) {
        val s = app.settings
        Plugins.save(s.voiceActions, Plugins.enable(r.id, on))
            .onSuccess { s.voiceActions = it.first }
            .onFailure { ui.announce(it.message.orEmpty()); load() }
    }

    /** The host's ⋮, opened at its button [anchor]. */
    fun menu(anchor: View) {
        val offered = Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty().filter { it.offered }
        val items = listOfNotNull(
            PluginsActivity.IMPORT to { activity.startActivity(PluginsActivity.transfer(activity, PluginsActivity.IMPORT)) },
            PluginsActivity.EXPORT to { activity.startActivity(PluginsActivity.transfer(activity, PluginsActivity.EXPORT)) },
            (PluginsActivity.TILE to { pickTile(offered) }).takeIf { offered.isNotEmpty() },
            PluginsActivity.AUTOMATION_PAGE to { activity.startActivity(PluginsActivity.page(activity, PluginsActivity.AUTOMATION_PAGE)) },
        )
        PopupMenu(activity, anchor).apply {
            items.forEachIndexed { i, (label, _) -> menu.add(0, i, i, label) }
            setOnMenuItemClickListener { items[it.itemId].second(); true }
        }.show()
    }

    /** Screen 11: the plugin the Quick Settings tile runs (until one is picked, the most used). */
    private fun pickTile(offered: List<PluginRow>) {
        val top = PluginTileService.chosen(offered, null, app.dev.pluginUsage())?.name.orEmpty()
        val choices = listOf("" to "${PluginsActivity.MOST_USED} ($top)") + offered.map { it.id to it.name }
        // A picked plugin now off or deleted: none is checked (-1).
        val now = choices.indexOfFirst { it.first == app.dev.tilePlugin.orEmpty() }
        android.app.AlertDialog.Builder(activity).setTitle(PluginsActivity.TILE)
            .setSingleChoiceItems(choices.map { it.second }.toTypedArray(), now) { d, i -> app.dev.tilePlugin = choices[i].first.ifEmpty { null }; d.dismiss() }
            .setNegativeButton("Cancel", null).show()
    }

    /** "+": the page with the templates. */
    fun pickTemplate() = activity.startActivity(PluginsActivity.page(activity, PluginsActivity.NEW))
}
