package dev.murmur.ui

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Drawable
import dev.murmur.MurmurApp
import dev.murmur.data.AppStyles
import kotlin.concurrent.thread

/**
 * The apps on this phone for a page that lists them, with their icons, loaded off the main thread.
 *
 * App visibility: the manifest's `<queries>` launcher intent (not QUERY_ALL_PACKAGES), so an app
 * without a launcher icon reads like an uninstalled one (package name only).
 */
class InstalledApps(private val activity: Activity) {
    private val pm: PackageManager get() = activity.packageManager
    private val icons = HashMap<String, Drawable?>()
    private var loading = false

    /** Launchable apps, null until loaded ([load]). */
    var apps: List<AppStyles.App>? = null
        private set

    /** The apps dictated into lately, newest first (may repeat, or name apps that are gone). */
    var recent: List<String> = emptyList()
        private set

    /** Called on the main thread once [apps] and their icons are there. */
    var onLoaded: (() -> Unit)? = null

    /** [force]: again, e.g. apps were installed. */
    fun load(force: Boolean = false) {
        if (loading || (apps != null && !force)) return
        loading = true
        thread(name = "app-styles-load") {
            val found = runCatching { launchable() }.getOrDefault(emptyList())
            // Cheap: the last 500 history rows; empty when history is off.
            val r = runCatching { MurmurApp.of(activity).history.recent().mapNotNull { it.appId?.takeIf(String::isNotBlank) } }.getOrDefault(emptyList())
            activity.runOnUiThread {
                loading = false
                if (activity.isFinishing || activity.isDestroyed) return@runOnUiThread
                recent = r
                apps = found.map { it.first }
                for ((a, icon) in found) icons[a.pkg] = icon
                onLoaded?.invoke()
            }
        }
    }

    private fun launchable(): List<Pair<AppStyles.App, Drawable?>> {
        val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
        return pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
            .mapNotNull { ri ->
                val pkg = ri.activityInfo?.packageName ?: return@mapNotNull null
                if (pkg == activity.packageName) return@mapNotNull null
                AppStyles.App(pkg, ri.loadLabel(pm).toString().ifBlank { pkg }) to runCatching { ri.loadIcon(pm) }.getOrNull()
            }
            .distinctBy { it.first.pkg }
    }

    /** An app's name, looked up directly so a row doesn't wait for [load]; null = not on this phone. */
    fun label(pkg: String): String? = apps?.firstOrNull { it.pkg == pkg }?.label ?: runCatching {
        pm.getApplicationLabel(pm.getApplicationInfo(pkg, PackageManager.ApplicationInfoFlags.of(0))).toString()
    }.getOrNull()

    fun icon(pkg: String): Drawable? = icons.getOrPut(pkg) { runCatching { pm.getApplicationIcon(pkg) }.getOrNull() }
}
