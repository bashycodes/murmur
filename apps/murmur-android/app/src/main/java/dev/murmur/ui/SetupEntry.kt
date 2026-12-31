package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.FunctionStatus
import dev.murmur.data.SetupChecklist
import dev.murmur.data.SetupChecklist.Item
import dev.murmur.health.OemGuidance

/** What the phone still has to allow, and the way to each step, for every screen that asks. */
object SetupEntry {
    /** The pages of the missing steps. */
    fun finishIntent(ctx: Context): Intent = FirstRunActivity.finishIntent(ctx)

    /** The permission Android asks for itself, null for a step on one of its Settings pages. */
    fun permission(item: Item): String? = when (item) {
        Item.MIC -> Manifest.permission.RECORD_AUDIO
        Item.NOTIFICATIONS -> Manifest.permission.POST_NOTIFICATIONS
        else -> null
    }

    /** What a step's button does, here and in the first-run setup (D239). */
    fun act(a: Activity, item: Item) {
        val murmur = Uri.parse("package:${a.packageName}")
        when (item) {
            Item.MIC, Item.NOTIFICATIONS -> a.requestPermissions(arrayOf(permission(item)!!), 1)
            Item.OVERLAY -> openFirst(a, Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, murmur))
            Item.ACCESSIBILITY -> openFirst(a, Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
            Item.BATTERY -> openFirst(a, Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, murmur), Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
        }
    }

    /** Android's battery question, for a setup that ends: no other page when the phone has none. */
    fun askBattery(a: Activity) {
        if (keepRunningNeeded(a)) runCatching { a.startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${a.packageName}"))) }
    }

    /** Opens the first of [pages] this phone has, else its page about Murmur. */
    internal fun openFirst(a: Activity, vararg pages: Intent) {
        if (pages.none { runCatching { a.startActivity(it) }.isSuccess }) appInfo(a)
    }

    /** Android's own page about Murmur. */
    fun appInfo(a: Activity) {
        runCatching { a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }
    }

    private fun granted(c: Context, p: String) = c.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

    /** What the phone allows right now (setup, Home notice). */
    fun state(ctx: Context): SetupChecklist.State {
        val app = MurmurApp.of(ctx)
        return SetupChecklist.State(
            mic = granted(ctx, Manifest.permission.RECORD_AUDIO),
            overlay = Settings.canDrawOverlays(ctx),
            a11y = app.accessibilityHealth(),
            batteryExempt = !keepRunningNeeded(ctx),
            notifications = granted(ctx, Manifest.permission.POST_NOTIFICATIONS),
            audio = FunctionStatus.mic(app.dev.load(), app.settings.load(), app.debugAudioKept()),
        )
    }

    /** Android may stop Murmur in the background. */
    fun keepRunningNeeded(ctx: Context): Boolean =
        ctx.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(ctx.packageName) != true

    private fun maker() = OemGuidance.forManufacturer(Build.MANUFACTURER)

    /** This brand stops apps in its own way, which Android can't tell us about. */
    fun hasMakerSteps(): Boolean = maker() != OemGuidance.forManufacturer(null)

    /** "Keep Murmur running": Android's battery question while it is open, then the brand's own steps. */
    internal fun keepRunning(a: Activity, ui: DevUi): Unit = with(ui) {
        lateinit var dialog: AlertDialog
        val col = LinearLayout(a).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(a.dp(20), a.dp(8), a.dp(20), 0)
            if (keepRunningNeeded(a)) action("Allow in the background", DevUi.Style.PRIMARY) { dialog.dismiss(); act(a, Item.BATTERY) }
            if (hasMakerSteps()) {
                note(maker().steps, p.text)
                maker().extraWarning?.let { note(it, p.danger) }
            }
            action("Open phone settings") { dialog.dismiss(); openMaker(a, maker()) }
        }
        dialog = AlertDialog.Builder(a).setTitle("Keep Murmur running").setView(ScrollView(a).apply { addView(col) }).setNegativeButton("Close", null).show()
    }

    /** Vendor screens move between OS versions: try each, then fall back to the app details page. */
    internal fun openMaker(a: Activity, g: OemGuidance) {
        for (c in g.intents) {
            val i = Intent().setComponent(ComponentName(c.packageName, c.className)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            if (runCatching { a.startActivity(i) }.isSuccess) return
        }
        if (g.intents.isNotEmpty()) Toast.makeText(a, "Couldn't open that screen; opening app settings.", Toast.LENGTH_LONG).show()
        appInfo(a)
    }
}
