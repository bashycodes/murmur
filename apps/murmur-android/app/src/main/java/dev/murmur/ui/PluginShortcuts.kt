package dev.murmur.ui

import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Icon
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins

/**
 * Plugins as launcher shortcuts (docs/proposals/android-plugins.md, slice 5): the most used plugins
 * in the app icon's long-press menu (dynamic shortcuts), "Add to home screen" per plugin (pinned),
 * each opening [PluginTrampolineActivity]. Shortcut ids are `plugin:<plugin id>`. A webhook or card
 * plugin's shortcut is also a direct-share target ([PluginShareActivity]).
 */
object PluginShortcuts {
    const val PREFIX = "plugin:"
    const val DELETED = "Plugin deleted"
    /**
     * Published for RegiStar, automation apps and pinning. Dictate and Auto ([fixed]) and the 2 static shortcuts
     * (New note, Quick note) fill a long-press menu cut at ~4, so there these may not show.
     */
    const val MAX = 2

    /** The menu's plugins: on and runnable here, most used first, list order on a tie. */
    fun top(rows: List<PluginRow>, uses: Map<String, Int>, max: Int = MAX): List<PluginRow> =
        rows.filter { it.offered }.sortedByDescending { uses[it.id] ?: 0 }.take(max)

    /**
     * Re-publishes the menu after a plugin change or use, and renames pinned shortcuts with their
     * plugin. Never throws: a shortcut problem must not break saving a plugin.
     * Synchronized: the start-up thread and a plugin change can sync at once (read-compare-write).
     */
    @Synchronized
    fun sync(ctx: Context) {
        runCatching {
            val sm = ctx.getSystemService(ShortcutManager::class.java) ?: return
            val s = MurmurApp.of(ctx).settings
            val fixed = fixed(ctx)
            // D195: plugins unreadable: Dictate and Auto still publish; the plugin shortcuts stay as they are.
            val rows = Plugins.rows(s.voiceActions).getOrNull()
            if (rows == null) {
                if (!sm.dynamicShortcuts.map { key(it) }.containsAll(fixed.map { key(it) })) sm.addDynamicShortcuts(fixed)
                return
            }
            val room = (sm.maxShortcutCountPerActivity - sm.manifestShortcuts.size - fixed.size).coerceIn(0, MAX)
            val want = fixed + top(rows, MurmurApp.of(ctx).dev.pluginUsage(), room).mapIndexed { i, r -> info(ctx, r, fixed.size + i) }
            // Calls are rate-limited in the background: only when the menu's plugins, order or names change.
            // The output is in the key too: it decides the glyph and the share-target category (an older install's have none).
            val have = sm.dynamicShortcuts.sortedBy { it.rank }.map { key(it) }
            if (want.map { key(it) } != have) sm.setDynamicShortcuts(want)
            // A pinned shortcut follows its plugin's name and output (glyph, share-target category).
            val names = rows.associate { PREFIX + it.id to it }
            val renamed = sm.pinnedShortcuts.mapNotNull { p -> names[p.id]?.takeIf { key(it) != key(p) } }
            if (renamed.isNotEmpty()) sm.updateShortcuts(renamed.map { info(ctx, it) })
            // A deleted plugin's pinned shortcut greys out with a reason; it comes back if the plugin does (a restore).
            val (gone, back) = pinnedChanges(sm.pinnedShortcuts.associate { it.id to it.isEnabled }, names.keys)
            if (gone.isNotEmpty()) sm.disableShortcuts(gone, DELETED)
            if (back.isNotEmpty()) sm.enableShortcuts(back)
        }.onFailure { android.util.Log.w("PluginShortcuts", "sync failed", it) }
    }

    /**
     * D195: the icon's Dictate and Auto, first of the dynamic shortcuts. New ids: a manifest shortcut that was pinned
     * stays pinned and immutable under its old id (`dictate`, `auto`), and reusing that id would make every publish fail. Dynamic, not in shortcuts.xml: Android gives a manifest shortcut FLAG_ACTIVITY_TASK_ON_HOME, which raises
     * the home screen behind the trampoline, so the app you were in went away. A dynamic one starts with NEW_TASK only.
     */
    fun fixed(ctx: Context): List<ShortcutInfo> = listOf(
        ShortcutInfo.Builder(ctx, DICTATE).setShortLabel(ctx.getString(R.string.shortcut_dictate_short))
            .setLongLabel(ctx.getString(R.string.shortcut_dictate_long)).setIcon(Icon.createWithResource(ctx, R.mipmap.ic_launcher))
            .setIntent(Intent(ctx, PluginTrampolineActivity::class.java).setAction(Intent.ACTION_VIEW)).setRank(0).build(),
        ShortcutInfo.Builder(ctx, AUTO).setShortLabel(ctx.getString(R.string.shortcut_auto_short))
            .setLongLabel(ctx.getString(R.string.shortcut_auto_long)).setIcon(Icon.createWithResource(ctx, R.drawable.ic_shortcut_auto))
            .setIntent(PluginTrampolineActivity.intent(ctx, Plugins.AUTO)).setRank(1).build(),
    )
    const val DICTATE = "dictate_now"
    const val AUTO = "auto_run"

    /** Of the pinned shortcuts (id → enabled), our ones to disable (plugin gone) and to enable again (plugin back). */
    fun pinnedChanges(pinned: Map<String, Boolean>, plugins: Set<String>): Pair<List<String>, List<String>> {
        val ours = pinned.filterKeys { it.startsWith(PREFIX) }
        return ours.filter { (id, on) -> on && id !in plugins }.keys.toList() to ours.filter { (id, on) -> !on && id in plugins }.keys.toList()
    }

    /** The launcher can pin a shortcut ("Add to home screen" is offered). */
    fun canPin(ctx: Context): Boolean = ctx.getSystemService(ShortcutManager::class.java)?.isRequestPinShortcutSupported == true

    /** Opens the launcher's "Add to home screen" dialog for [r]. */
    fun pin(ctx: Context, r: PluginRow): Boolean =
        runCatching { ctx.getSystemService(ShortcutManager::class.java).requestPinShortcut(info(ctx, r), null) }.getOrDefault(false)

    /** Tells the launcher plugin [id] was used (its own ranking of shortcuts). */
    fun used(ctx: Context, id: String) {
        runCatching { ctx.getSystemService(ShortcutManager::class.java)?.reportShortcutUsed(PREFIX + id) }
    }

    /** What a published shortcut shows: id, label, output (kept in its extras). */
    // The icon (D191) rides on the output's extra, so a new icon republishes the shortcut.
    internal fun key(r: PluginRow) = Triple(PREFIX + r.id, r.name, look(r))
    internal fun key(s: ShortcutInfo) = Triple(s.id, s.shortLabel.toString(), s.extras?.getString(SINK))
    private const val SINK = "sink"
    private fun look(r: PluginRow) = if (r.icon.isEmpty()) r.sink else "${r.sink}/${r.icon}"

    fun info(ctx: Context, r: PluginRow, rank: Int = 0): ShortcutInfo = ShortcutInfo.Builder(ctx, PREFIX + r.id)
        .setShortLabel(r.name)
        .setLongLabel(r.name)
        .setIcon(icon(ctx, r))
        .setIntent(PluginTrampolineActivity.intent(ctx, r.id))
        .setRank(rank)
        .setExtras(android.os.PersistableBundle().apply { putString(SINK, look(r)) })
        // A webhook or card plugin is also a direct-share target (shortcuts.xml's share-target).
        .apply { if (PluginShareActivity.shareable(r)) setCategories(setOf(PluginShareActivity.CATEGORY)) }
        .build()

    /** The list's look: the output's glyph on the plugin's colour, as an adaptive icon (108dp, glyph in the safe zone). */
    internal fun icon(ctx: Context, r: PluginRow): Icon {
        val d = ctx.resources.displayMetrics.density
        val size = (108 * d).toInt()
        val (bg, fg) = PluginsActivity.colors(Tokens.LIGHT, r)
        val b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val c = Canvas(b).apply { drawColor(bg) }
        val g = (40 * d).toInt()
        // The glyph is a nicety: a colour-only icon beats no shortcut.
        runCatching { ctx.getDrawable(PluginsActivity.iconFor(r)) }.getOrNull()?.mutate()?.apply {
            setTint(fg)
            setBounds((size - g) / 2, (size - g) / 2, (size + g) / 2, (size + g) / 2)
            draw(c)
        }
        return Icon.createWithAdaptiveBitmap(b)
    }
}
