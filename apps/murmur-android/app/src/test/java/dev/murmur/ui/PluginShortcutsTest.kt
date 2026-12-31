package dev.murmur.ui

import android.app.AlertDialog
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.SetupChecklist
import dev.murmur.health.AccessibilityHealth
import dev.murmur.service.MurmurService
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
import org.robolectric.shadows.ShadowDialog
import java.io.File

/** Launcher shortcuts (android-plugins.md slice 5): the long-press menu, "Add to home screen" and the trampoline. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class PluginShortcutsTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val sm get() = ctx.getSystemService(ShortcutManager::class.java)

    private fun row(id: String, name: String = id, enabled: Boolean = true, runnable: Boolean = true) =
        PluginRow(id, name, enabled, "popup", runnable = runnable, json = "{}")

    private val ready = SetupChecklist.State(mic = true, overlay = true, a11y = AccessibilityHealth.Status.OK, batteryExempt = true, notifications = true)
    private val setupBefore = PluginTrampolineActivity.setup

    @Before fun limits() {
        shadowOf(sm).setMaxShortcutCountPerActivity(15)
        shadowOf(sm).setIsRequestPinShortcutSupported(true)
        PluginTrampolineActivity.setup = { ready }
        MurmurService.micPromotion = null
    }

    @After fun restore() { Plugins.native = before; PluginTrampolineActivity.setup = setupBefore; MurmurService.micPromotion = null }

    private fun waitMs(ms: Long) = shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(ms))

    /** The plugins in the menu (after D195's fixed Dictate and Auto). */
    private fun menu() = sm.dynamicShortcuts.sortedBy { it.rank }.map { it.shortLabel.toString() }.drop(2)

    private fun plugin() = sm.dynamicShortcuts.single { it.id.startsWith(PluginShortcuts.PREFIX) }

    /**
     * D195: Dictate and Auto are dynamic shortcuts, first in the menu. Android adds FLAG_ACTIVITY_TASK_ON_HOME to a
     * manifest shortcut, which brought the home screen up over the app in use.
     */
    @Test fun dictateAndAutoAreDynamicSoTheAppInUseStaysInFront() {
        change(listOf(row("a", "Alpha")))
        val s = sm.dynamicShortcuts.sortedBy { it.rank }
        assertEquals(listOf(PluginShortcuts.DICTATE, PluginShortcuts.AUTO, PluginShortcuts.PREFIX + "a"), s.map { it.id })
        assertNull(s[0].intent!!.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
        assertEquals(Plugins.AUTO, s[1].intent!!.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
        s.take(2).forEach { assertEquals(PluginTrampolineActivity::class.java.name, it.intent!!.component!!.className) }
        val xml = File("src/main/res/xml/shortcuts.xml").readText()
        assertFalse("a manifest Dictate or Auto would start on top of home again", Regex("shortcutId=\"(dictate|auto)").containsMatchIn(xml))
    }

    /** D195: a pinned D175 manifest shortcut stays immutable under its id; reusing `dictate` or `auto` would fail every publish. */
    @Test fun dictateAndAutoNeverReuseTheOldManifestIds() {
        assertTrue(PluginShortcuts.fixed(ctx).none { it.id in setOf("dictate", "auto", "new_note", "scratchpad") })
    }

    /** D195: plugins that can't be read still leave Dictate and Auto published, and the plugin shortcuts as they were. */
    @Test fun unreadablePluginsStillPublishDictateAndAuto() {
        val old = PluginShortcuts.info(ctx, row("a", "Alpha"), 0)
        sm.setDynamicShortcuts(listOf(old))
        Plugins.native = object : dev.murmur.data.PluginsNative by fake {
            override fun summary(actionsJson: String) = """{"ok":false,"error":"broken"}"""
        }
        PluginShortcuts.sync(ctx)
        assertEquals(setOf(PluginShortcuts.PREFIX + "a", PluginShortcuts.DICTATE, PluginShortcuts.AUTO), sm.dynamicShortcuts.map { it.id }.toSet())
    }

    /** A plugin change as the editor and list make it: the store's setter. */
    private fun change(rows: List<PluginRow>) { fake.rows = rows; app.settings.voiceActions = "v${rows.hashCode()}" }

    @Test fun topIsMostUsedFirstOnlyOfferedAndAtMostMax() {
        val rows = listOf(row("a"), row("b"), row("off", enabled = false), row("pc", runnable = false), row("c"), row("d"), row("e"))
        val top = PluginShortcuts.top(rows, mapOf("c" to 5, "e" to 2, "off" to 99, "pc" to 99), max = 4)
        assertEquals("ties keep the list's order", listOf("c", "e", "a", "b"), top.map { it.id })
        assertEquals("two next to the note shortcuts", listOf("c", "a"), PluginShortcuts.top(rows, mapOf("c" to 5)).map { it.id })
        assertTrue(PluginShortcuts.top(rows, emptyMap(), max = 0).isEmpty())
    }

    @Test fun theMenuFollowsAddRenameToggleDeleteAndUse() {
        change(listOf(row("a", "Alpha")))
        assertEquals(listOf("Alpha"), menu())
        change(listOf(row("a", "Alpha 2"), row("b", "Beta")))
        assertEquals("rename and add", listOf("Alpha 2", "Beta"), menu())
        change(listOf(row("a", "Alpha 2"), row("b", "Beta", enabled = false), row("c", "Gamma")))
        assertEquals("switched off leaves", listOf("Alpha 2", "Gamma"), menu())
        change(listOf(row("c", "Gamma")))
        assertEquals("deleted leaves", listOf("Gamma"), menu())
        change(listOf(row("a", "Alpha"), row("c", "Gamma")))
        app.dev.countPluginRun("c"); PluginShortcuts.sync(ctx)
        assertEquals("most used first", listOf("Gamma", "Alpha"), menu())
        assertEquals(PluginShortcuts.PREFIX + "c", sm.dynamicShortcuts.first { it.rank == 2 }.id)
    }

    @Test fun anOlderInstallsShortcutsGetTheShareCategoryAndFollowAnOutputChange() {
        // Published before the share target: same id and label, no output, no category.
        val old = ShortcutInfo.Builder(ctx, PluginShortcuts.PREFIX + "a").setShortLabel("Alpha").setIntent(PluginTrampolineActivity.intent(ctx, "a")).build()
        sm.setDynamicShortcuts(listOf(old))
        change(listOf(row("a", "Alpha")))
        assertEquals(setOf(PluginShareActivity.CATEGORY), plugin().categories)
        change(listOf(PluginRow("a", "Alpha", true, "paste", json = "{}")))
        assertEquals("D190: a paste plugin is a share target too", setOf(PluginShareActivity.CATEGORY), plugin().categories)
    }

    @Test fun theMenuLeavesRoomForTheStaticShortcutsAndStopsAtMax() {
        val static = listOf("new_note", "scratchpad").map { ShortcutInfo.Builder(ctx, it).setShortLabel(it).setIntent(android.content.Intent(android.content.Intent.ACTION_VIEW)).build() }
        shadowOf(sm).setManifestShortcuts(static)
        change((1..6).map { row("p$it") })
        assertEquals(2 + PluginShortcuts.MAX, sm.dynamicShortcuts.size)
        shadowOf(sm).setMaxShortcutCountPerActivity(5)
        change((1..6).map { row("p$it", "P$it") })
        assertEquals("5 slots with 2 static and Dictate, Auto: 1 plugin", 3, sm.dynamicShortcuts.size)
    }

    @Test fun aShortcutOpensTheTrampolineForItsPlugin() {
        change(listOf(row("a", "Alpha")))
        val i = plugin().intent!!
        assertEquals(PluginTrampolineActivity::class.java.name, i.component!!.className)
        assertEquals("a", i.getStringExtra(PluginTrampolineActivity.EXTRA_ID))
    }

    @Test fun addToHomeScreenPinsTheEditedPluginAndAPinnedOneFollowsARename() {
        fake.rows = listOf(row("a", "Alpha"))
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "a")).setup().get()
        UiTestKit.moreMenu(a, PluginEditorActivity.MORE, pick = PluginEditorActivity.ADD_TO_HOME)
        assertEquals(listOf(PluginShortcuts.PREFIX + "a"), sm.pinnedShortcuts.map { it.id })
        change(listOf(row("a", "Renamed")))
        assertEquals("Renamed", sm.pinnedShortcuts.single().shortLabel.toString())
    }

    @Test fun aDeletedPluginsPinnedShortcutGreysOutAndComesBackWithIt() {
        val P = PluginShortcuts.PREFIX
        val pinned = mapOf(P + "gone" to true, P + "kept" to true, P + "back" to false, P + "still-gone" to false, "new_note" to true)
        val (off, on) = PluginShortcuts.pinnedChanges(pinned, setOf(P + "kept", P + "back"))
        assertEquals("only ours, only enabled ones whose plugin is gone", listOf(P + "gone"), off)
        assertEquals(listOf(P + "back"), on)
    }

    @Test fun noAddToHomeScreenForAnOffPluginOrALauncherThatCantPin() {
        fake.rows = listOf(row("a", "Alpha", enabled = false), row("b", "Beta"))
        val off = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "a")).setup().get()
        assertEquals(listOf("Delete"), UiTestKit.moreMenu(off, PluginEditorActivity.MORE))
        shadowOf(sm).setIsRequestPinShortcutSupported(false)
        val on = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, "b")).setup().get()
        assertEquals(listOf("Delete"), UiTestKit.moreMenu(on, PluginEditorActivity.MORE))
    }

    @Test fun problemsSayWhy() {
        assertEquals(PluginTrampolineActivity.GONE_TITLE, PluginTrampolineActivity.problem(null)!!.first)
        assertEquals("Alpha is off", PluginTrampolineActivity.problem(row("a", "Alpha", enabled = false))!!.first)
        assertEquals("Alpha can't run here" to "It runs only on your PC.", PluginTrampolineActivity.problem(row("a", "Alpha", runnable = false)))
        assertNull(PluginTrampolineActivity.problem(row("a")))
    }

    @Test fun warmSendsTheRunAloneColdStartsTheServiceFirst() {
        val warm = PluginTrampolineActivity.starts(ctx, "a", running = true)
        assertEquals(listOf(MurmurService.ACTION_RUN_PLUGIN), warm.map { it.action })
        val cold = PluginTrampolineActivity.starts(ctx, "a", running = false)
        assertEquals(listOf(MurmurService.ACTION_SHOW, MurmurService.ACTION_RUN_PLUGIN), cold.map { it.action })
        assertEquals("a", cold.last().getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun setupProblemsNameWhatIsMissing() {
        assertNull(PluginTrampolineActivity.setupProblem(ready))
        val m = PluginTrampolineActivity.setupProblem(ready.copy(mic = false, a11y = AccessibilityHealth.Status.DISABLED))!!
        assertEquals(PluginTrampolineActivity.SETUP_TITLE, m.first)
        assertEquals("To run plugins, Murmur needs the microphone and the accessibility service.", m.second)
        assertEquals("To run plugins, Murmur needs display over other apps.", PluginTrampolineActivity.setupProblem(ready.copy(overlay = false))!!.second)
    }

    @Test fun aMissingPermissionOpensThePermissionsPageAndStartsNothing() {
        fake.rows = listOf(row("a"))
        PluginTrampolineActivity.setup = { ready.copy(overlay = false) }
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, PluginTrampolineActivity.intent(ctx, "a")).setup().get()
        val d = ShadowDialog.getLatestDialog() as AlertDialog
        assertNull(shadowOf(ctx).nextStartedService)
        d.getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(PermissionsActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
    }

    @Test fun theTrampolineStaysVisibleUntilTheServiceHasTheMicrophone() {
        fake.rows = listOf(row("a"))
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, PluginTrampolineActivity.intent(ctx, "a")).setup()
        waitMs(200)
        assertFalse("still waiting for the promotion", c.get().isFinishing)
        MurmurService.micPromotion = true
        waitMs(100)
        assertTrue(c.get().isFinishing)
        val shadow = shadowOf(ctx)
        // The service is not running in tests: the cold path.
        assertEquals(MurmurService.ACTION_SHOW, shadow.nextStartedService.action)
        val run = shadow.nextStartedService
        assertEquals(MurmurService.ACTION_RUN_PLUGIN, run.action)
        assertEquals("a", run.getStringExtra(MurmurService.EXTRA_PLUGIN_ID))
    }

    @Test fun theTrampolineGivesUpWaitingAfterASecond() {
        fake.rows = listOf(row("a"))
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, PluginTrampolineActivity.intent(ctx, "a")).setup()
        waitMs(PluginTrampolineActivity.MIC_WAIT_MS + 100)
        assertTrue(c.get().isFinishing)
    }

    @Test fun aRefusedPromotionEndsTheWaitTheServiceSaysWhy() {
        fake.rows = listOf(row("a"))
        val c = Robolectric.buildActivity(PluginTrampolineActivity::class.java, PluginTrampolineActivity.intent(ctx, "a")).setup()
        MurmurService.micPromotion = false
        waitMs(100)
        assertTrue(c.get().isFinishing)
    }

    @Test fun aDeletedPluginsShortcutSaysSoAndStartsNothing() {
        fake.rows = listOf(row("other"))
        val a = Robolectric.buildActivity(PluginTrampolineActivity::class.java, PluginTrampolineActivity.intent(ctx, "gone")).setup().get()
        val d = ShadowDialog.getLatestDialog() as AlertDialog
        assertTrue(d.isShowing)
        val t = walk(d.window!!.decorView).filterIsInstance<android.widget.TextView>().map { it.text.toString() }
        assertTrue(t.toString(), PluginTrampolineActivity.GONE_TITLE in t && PluginTrampolineActivity.GONE_BODY in t)
        assertNull(shadowOf(ctx).nextStartedService)
        assertFalse(a.isFinishing)
        d.getButton(AlertDialog.BUTTON_POSITIVE).performClick(); idle()
        assertEquals(PluginsActivity::class.java.name, shadowOf(a).nextStartedActivity.component!!.className)
        assertTrue("closing the message closes the trampoline", a.isFinishing)
    }

    @Test fun theTrampolineIsNotExported() {
        val main = File("src/main/AndroidManifest.xml").readText()
        val tag = Regex("""<activity\s+android:name="\.ui\.PluginTrampolineActivity"[^>]*>""").find(main)?.value
        assertTrue("trampoline declared", tag != null)
        assertTrue(tag!!.contains("""android:exported="false""""))
        assertTrue("self-closing, so no intent filter: only our own shortcuts reach it", tag.endsWith("/>"))
    }
}
