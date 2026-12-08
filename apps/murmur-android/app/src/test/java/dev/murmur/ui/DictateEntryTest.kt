package dev.murmur.ui

import android.app.AlertDialog
import android.app.KeyguardManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.data.SetupChecklist
import dev.murmur.health.AccessibilityHealth
import dev.murmur.service.MurmurService
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog
import java.io.File

/** D166 "Murmur: dictate": the exported alias of the plugin trampoline that starts a tap dictation. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DictateEntryTest {
    private val ALIAS = "dev.murmur.ui.DictateAlias" // the manifest's activity-alias
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val ready = SetupChecklist.State(mic = true, overlay = true, a11y = AccessibilityHealth.Status.OK, batteryExempt = true, notifications = true)
    private val setupBefore = PluginTrampolineActivity.setup

    @Before fun setUp() { PluginTrampolineActivity.setup = { ready }; MurmurService.micPromotion = null }
    @After fun restore() { PluginTrampolineActivity.setup = setupBefore; MurmurService.micPromotion = null }

    /** What RegiStar or the launcher sends; a plugin id slipped in by another app must be ignored. */
    private fun entry() = Intent("dev.murmur.action.DICTATE").setComponent(ComponentName(ctx, ALIAS))
        .putExtra(PluginTrampolineActivity.EXTRA_ID, "some_plugin")

    private fun lock(locked: Boolean) {
        val km = ctx.getSystemService(KeyguardManager::class.java)
        shadowOf(km).setKeyguardLocked(locked); shadowOf(km).setIsKeyguardSecure(locked)
    }

    @Test fun theEntryStartsTheServiceThenADictationNotAPlugin() {
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        // The service is not running in tests: the cold path.
        assertEquals(MurmurService.ACTION_SHOW, shadowOf(a).nextStartedService.action)
        val run = shadowOf(a).nextStartedService
        assertEquals(MurmurService.ACTION_DICTATE, run.action)
        assertNull(run.getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
        MurmurService.micPromotion = true
        shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(100))
        assertTrue("no screen of its own: finishes once the service has the microphone", a.isFinishing)
    }

    @Test fun warmSendsTheDictationAlone() {
        assertEquals(listOf(MurmurService.ACTION_DICTATE), PluginTrampolineActivity.starts(ctx, null, running = true).map { it.action })
    }

    @Test fun onTheLockScreenNothingStartsUntilUnlocked() {
        lock(true)
        val locked = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        assertNull(shadowOf(locked).nextStartedService)
        lock(false)
        val open = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        assertEquals(MurmurService.ACTION_SHOW, shadowOf(open).nextStartedService.action)
    }

    @Test fun unlockingStartsTheDictationCancellingFinishesWithNothing() {
        lock(true)
        val ok = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        lock(false) // the shadow reports the dismiss request as succeeded
        assertEquals(MurmurService.ACTION_SHOW, shadowOf(ok).nextStartedService.action)
        assertEquals(MurmurService.ACTION_DICTATE, shadowOf(ok).nextStartedService.action)

        lock(true)
        val no = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        lock(true) // still locked: the shadow reports the request as cancelled
        assertNull(shadowOf(no).nextStartedService)
        assertTrue(no.isFinishing)
    }

    @Test fun aMissingPermissionSaysWhatToDictateNeedsAndStartsNothing() {
        PluginTrampolineActivity.setup = { ready.copy(overlay = false) }
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, entry()).setup().get()
        val d = ShadowDialog.getLatestDialog() as AlertDialog
        val t = walk(d.window!!.decorView).filterIsInstance<TextView>().map { it.text.toString() }
        assertTrue(t.toString(), "To dictate, Murmur needs display over other apps." in t)
        assertNull(shadowOf(a).nextStartedService)
    }

    @Test fun theAliasIsALauncherEntryAndAnIntent() {
        val pm = ctx.packageManager
        val alias = ComponentName(ctx, ALIAS)
        assertEquals("Murmur: dictate", ctx.getString(R.string.dictate_label))
        val launcher = pm.queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(ctx.packageName), 0)
        assertTrue(launcher.map { it.activityInfo.name }.toString(), launcher.any { it.activityInfo.name == alias.className })
        val byAction = pm.queryIntentActivities(Intent("dev.murmur.action.DICTATE").setPackage(ctx.packageName), PackageManager.MATCH_DEFAULT_ONLY)
        assertTrue(byAction.any { it.activityInfo.name == alias.className })
        val main = File("src/main/AndroidManifest.xml").readText()
        val tag = Regex("""<activity-alias\s+android:name="\.ui\.DictateAlias"[^>]*>""").find(main)!!.value
        assertTrue(tag.contains("""android:exported="true""""))
        assertTrue(tag.contains("""android:targetActivity=".ui.PluginTrampolineActivity""""))
        shot()
    }

    /** The launcher's view of the new entry (icon + label), for the owner. */
    private fun shot() {
        val dp = ctx.resources.displayMetrics.density
        val cell = LinearLayout(ctx).apply {
            orientation = LinearLayout.VERTICAL; gravity = android.view.Gravity.CENTER_HORIZONTAL; setPadding((12 * dp).toInt(), (12 * dp).toInt(), (12 * dp).toInt(), (12 * dp).toInt())
            addView(ImageView(ctx).apply { setImageResource(R.mipmap.ic_launcher) }, LinearLayout.LayoutParams((56 * dp).toInt(), (56 * dp).toInt()))
            addView(TextView(ctx).apply { text = ctx.getString(R.string.dictate_label); setTextColor(android.graphics.Color.WHITE); textSize = 12f; gravity = android.view.Gravity.CENTER; maxLines = 2 }, LinearLayout.LayoutParams((88 * dp).toInt(), LinearLayout.LayoutParams.WRAP_CONTENT))
        }
        cell.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        cell.layout(0, 0, cell.measuredWidth, cell.measuredHeight)
        val bmp = Bitmap.createBitmap(cell.measuredWidth, cell.measuredHeight, Bitmap.Config.ARGB_8888)
        Canvas(bmp).apply { drawColor(0xFF202124.toInt()) }.also(cell::draw)
        val out = File("build/reports/screens/dictate").apply { mkdirs() }
        File(out, "01-launcher-entry.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
