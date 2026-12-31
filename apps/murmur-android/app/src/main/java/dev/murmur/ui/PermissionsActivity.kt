package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.FunctionStatus
import dev.murmur.data.Plugins
import dev.murmur.data.SetupChecklist
import dev.murmur.data.SetupChecklist.Item
import dev.murmur.data.ShellPages
import dev.murmur.health.OemGuidance

/**
 * Permissions (drawer → Permissions; AndroidSetup.dc.html): "3 of 5 done" progress, the problem
 * callout, the first missing required step in its own card with a filled button, then one card
 * per step with its state badge or the action that fixes it ([SetupChecklist], onboarding order),
 * the phone-specific "Keep it running" steps, and a footer of what leaves the phone ([FunctionStatus];
 * the engine status card lives on Server & diagnostics, A20). Re-checks every 2 s while open (the user comes
 * back from system screens) and announces what became done.
 */
class PermissionsActivity : Activity() {
    private lateinit var ui: DevUi
    private val app get() = MurmurApp.of(this)
    private val main = Handler(Looper.getMainLooper())
    private var shown: String? = null
    private var lastSetup: SetupChecklist.State? = null
    /** The OEM steps stay open across re-renders. */
    private var oemOpen = false

    private val refresh = object : Runnable {
        override fun run() {
            val s = setupState(this@PermissionsActivity)
            val sig = "$s|${app.engine.state.value}"
            if (sig != shown) { shown = sig; render(s) }
            main.postDelayed(this, 2_000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ui = DevUi(this)
    }

    override fun onResume() {
        super.onResume()
        shown = null
        refresh.run()
    }

    override fun onPause() {
        main.removeCallbacks(refresh)
        super.onPause()
    }

    private fun render(s: SetupChecklist.State): Unit = with(ui) {
        val rows = SetupChecklist.rows(s)
        val featured = ShellPages.featured(rows)
        rebuild(t.bgSettings) {
            topBar("Permissions", DevUi.TopNav.BACK, { finish() })
            progress(ShellPages.doneFraction(rows), SetupChecklist.progress(s))
            SetupChecklist.banner(s)?.let { b ->
                val (lead, text) = ShellPages.callout(b.text)
                callout(text, lead.ifEmpty { null })
            }
            if (featured != null) featuredCard(featured)
            for (r in rows) if (r !== featured) card { stateRow(null, r.title, r.subtitle, r.state, tone(r), r.action) { act(this@PermissionsActivity, r.item) } }
            val oem = OemGuidance.forManufacturer(Build.MANUFACTURER)
            card {
                val ex = expandRow(R.drawable.ic_scr_phone, "Keep it running: ${oem.title}", "Phone-specific steps so Android doesn't stop Murmur", oemOpen) {
                    note(oem.steps, p.text, 14f)
                    oem.extraWarning?.let { note(it, p.danger, 14f) }
                    if (oem.intents.isNotEmpty()) chipRow(chip("Open phone settings") { openOem(oem) })
                }
                ex.header.setOnClickListener { ex.expanded = !ex.expanded; oemOpen = ex.expanded }
            }
            // What leaves the phone, from Functions (the mic row says where speech goes).
            val web = FunctionStatus.webPlugins(runCatching { Plugins.rows(app.settings.voiceActions).getOrNull() }.getOrNull().orEmpty())
            note(FunctionStatus.leaves(app.dev.load(), web))
        }
        announce(SetupChecklist.newlyDone(lastSetup, s).joinToString(". "))
        lastSetup = s
    }

    private fun tone(r: SetupChecklist.Row) = when {
        r.ok -> Tone.OK
        r.action == null -> Tone.NEUTRAL
        r.need == SetupChecklist.Need.REQUIRED -> Tone.BAD
        r.need == SetupChecklist.Need.RECOMMENDED -> Tone.WARN
        else -> Tone.NEUTRAL
    }

    /** The step that blocks dictation first: title, explanation, its state badge and a full-width filled button. */
    private fun LinearLayout.featuredCard(r: SetupChecklist.Row): Unit = with(ui) {
        card {
            val col = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(dp(20), dp(18), dp(20), dp(18))
            }
            val texts = LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                addView(tv(r.title, TypeScale.ROW, p.text, TypeScale.W_MEDIUM))
                addView(tv(r.subtitle, TypeScale.SUB, p.muted).apply { setPadding(0, dp(4), 0, 0) })
            }
            val head = LinearLayout(context).apply {
                orientation = LinearLayout.HORIZONTAL; gravity = Gravity.TOP
                addView(texts, LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1f).apply { marginEnd = dp(12) })
                addView(badge(r.state, DevUi.BadgeTone.WARNING))
                isFocusable = true
                contentDescription = "${r.title}, ${r.state}. ${r.subtitle}"
                for (i in 0 until childCount) getChildAt(i).importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
            }
            col.addView(head)
            val btn = filledButton(r.action ?: "") { act(this@PermissionsActivity, r.item) }.apply { contentDescription = "${r.action} ${r.title}" }
            col.addView(btn, LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(48)).apply { topMargin = dp(12) })
            addView(col)
        }
    }

    /** Vendor screens move between OS versions: try each, then fall back to the app details page. */
    private fun openOem(g: OemGuidance) {
        for (c in g.intents) {
            val i = Intent().setComponent(ComponentName(c.packageName, c.className)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            if (runCatching { startActivity(i) }.isSuccess) return
        }
        Toast.makeText(this, "Couldn't open that screen; opening app settings.", Toast.LENGTH_LONG).show()
        appInfo(this)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        shown = null
        refresh.run()
    }

    companion object {
        fun intent(c: Context) = Intent(c, PermissionsActivity::class.java)

        /** The permission Android asks for itself, null for a step on one of its Settings pages. */
        internal fun permission(item: Item): String? = when (item) {
            Item.MIC -> Manifest.permission.RECORD_AUDIO
            Item.NOTIFICATIONS -> Manifest.permission.POST_NOTIFICATIONS
            else -> null
        }

        /** What a step's button does, here and in the first-run setup (D239). */
        internal fun act(a: Activity, item: Item) {
            val murmur = Uri.parse("package:${a.packageName}")
            when (item) {
                Item.MIC, Item.NOTIFICATIONS -> a.requestPermissions(arrayOf(permission(item)!!), 1)
                Item.OVERLAY -> openFirst(a, Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, murmur))
                Item.ACCESSIBILITY -> openFirst(a, Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                Item.BATTERY -> openFirst(a, Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, murmur), Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
            }
        }

        /** Opens the first of [pages] this phone has, else its page about Murmur. */
        internal fun openFirst(a: Activity, vararg pages: Intent) {
            if (pages.none { runCatching { a.startActivity(it) }.isSuccess }) appInfo(a)
        }

        /** Android's own page about Murmur. */
        internal fun appInfo(a: Activity) {
            runCatching { a.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${a.packageName}"))) }
        }

        private fun granted(c: Context, p: String) = c.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED

        /** What the phone allows right now (Permissions page, drawer badge, Home notice). */
        internal fun setupState(c: Context): SetupChecklist.State {
            val app = MurmurApp.of(c)
            return SetupChecklist.State(
                mic = granted(c, Manifest.permission.RECORD_AUDIO),
                overlay = Settings.canDrawOverlays(c),
                a11y = app.accessibilityHealth(),
                batteryExempt = c.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(c.packageName) == true,
                notifications = granted(c, Manifest.permission.POST_NOTIFICATIONS),
                audio = FunctionStatus.mic(app.dev.load(), app.settings.load(), app.dev.keepDebugAudio),
            )
        }
    }
}
