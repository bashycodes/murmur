package dev.murmur.ui

import android.content.ClipboardManager
import android.view.View
import dev.murmur.MurmurApp
import dev.murmur.admin.OrgNative
import dev.murmur.data.HistoryRow
import dev.murmur.data.Retention
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowPopupMenu
import org.robolectric.shadows.ShadowSettings

/** Home tab (AndroidHome): day-grouped dictation cards with route tag, Copy and ⋮ (details, delete), empty state, notices. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class MainUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @Before fun setUpDone() = UiTestKit.pastFirstRun()

    @After fun reset() { app.history.clear(); ShadowSettings.setCanDrawOverlays(false) }

    private fun add(text: String, route: String? = "remote", at: Long = System.currentTimeMillis()) =
        app.history.add(HistoryRow(0, at, "com.example.chat", "FORMATTED", text.lowercase(), text, true, 2_000, route = route), Retention.KEEP)

    private fun launch(): MainActivity {
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        val home = a.tab(dev.murmur.data.ShellPages.Tab.HOME) as HomeTab
        repeat(200) { idle(); if (home.loaded) return a; Thread.sleep(10) }
        idle(); return a
    }

    @Test fun topBarTitleAndEmptyState() {
        val a = launch()
        val t = texts(a)
        assertTrue(t.toString(), "Murmur" in t)
        assertTrue("No dictations yet" in t)
        for (want in listOf("Home", "Dictionary", "Plugins", "Settings")) assertTrue(want, want in t)
        // The old main screen's sections are gone (Permissions has its own page now).
        assertFalse("SETUP" in t)
        assertFalse("Microphone" in t)
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun cardsAreGroupedByDayAndTagOnlyAnUnusualRoute() {
        add("Running ten minutes late.", route = "remote")
        add("Water the plants tonight.", route = "remote")
        add("Send me the address again?", route = "local")
        add("Groceries on the way home?", route = null, at = System.currentTimeMillis() - 86_400_000L)
        val a = launch()
        val t = texts(a)
        assertTrue(t.toString(), "Today" in t)
        assertTrue("Yesterday" in t)
        assertTrue("Running ten minutes late." in t)
        assertFalse("the usual route gets no tag", "Murmur server" in t)
        assertTrue("This phone" in t)
        assertFalse("no separate Copy row", "Copy" in t)
        assertTrue("Today above its cards", t.indexOf("Today") < t.indexOf("Running ten minutes late."))
        assertTrue("newest first", t.indexOf("Send me the address again?") < t.indexOf("Running ten minutes late."))
        val card = walk(a.window.decorView).first { it.isFocusable && it.contentDescription?.startsWith("Send me the address again?") == true }
        assertTrue(card.contentDescription.toString(), card.contentDescription.endsWith(", This phone"))
        val info = android.view.accessibility.AccessibilityNodeInfo.obtain()
        card.onInitializeAccessibilityNodeInfo(info)
        assertTrue(info.actionList.toString(), info.actionList.any { it.id == android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK && it.label == "Copy" })
        UiTestKit.assertTouchTargets(a, "home")
        UiTestKit.shot(a, "home", "home.png")
    }

    @Test fun tappingACardCopiesItsText() {
        add("Copy me please.")
        val a = launch()
        walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith("Copy me please.") == true }.performClick()
        val clip = ctx.getSystemService(ClipboardManager::class.java).primaryClip
        assertEquals("Copy me please.", clip?.getItemAt(0)?.text?.toString())
        assertTrue(org.robolectric.shadows.ShadowToast.getTextOfLatestToast().startsWith("Copied"))
    }

    @Test fun tappingAnEmptyCardCopiesNothing() {
        app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.example.chat", "EMPTY", "", "", false, 800), Retention.KEEP)
        val a = launch()
        walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith("(no speech)") == true }.performClick()
        assertEquals(HomeTab.NOTHING, org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        assertEquals(null, ctx.getSystemService(ClipboardManager::class.java).primaryClip)
    }

    /** A5: the Home list ends with a row into History (all dictations, and search). */
    @Test fun olderDictationsRowOpensHistory() {
        add("Only one so far.")
        val a = launch()
        UiTestKit.rowTitled(a, HomeTab.OLDER).performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(HistoryActivity::class.java.name, i.component?.className)
        assertEquals(-1L, i.getLongExtra(HistoryActivity.EXTRA_ID, -1))
    }

    /** A5: the slim search field filters with History's matcher (inserted and raw text), × clears it. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun searchFiltersAndClears() {
        add("Water the plants tonight.")
        add("Running ten minutes late.")
        add("להשקות את העציצים בערב.")
        add("Plants need a bigger pot.", at = System.currentTimeMillis() - 86_400_000L)
        val a = launch()
        val search = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().single { it.contentDescription == HomeTab.SEARCH }
        fun clear() = walk(a.window.decorView).single { it.contentDescription == HomeTab.CLEAR }
        assertFalse("no × before typing", clear().isShown)
        fun typed(q: String, until: (List<String>) -> Boolean): List<String> {
            search.setText(q)
            repeat(200) { idle(); if (until(texts(a))) return texts(a); Thread.sleep(10) }
            return texts(a)
        }
        var t = typed("PLANTS") { "Running ten minutes late." !in it }
        assertTrue(t.toString(), "Water the plants tonight." in t && "Plants need a bigger pot." in t)
        assertFalse("Older dictations hides while searching", HomeTab.OLDER in t)
        assertTrue(clear().isShown)
        UiTestKit.assertTouchTargets(a, "home-search")
        // The test machine's notices (engine library path) stay out of the owner's screenshot.
        (a.tab(dev.murmur.data.ShellPages.Tab.HOME) as HomeTab).setNotices(emptyList())
        UiTestKit.shot(a, "home", "home-search.png")
        t = typed("עציצים") { "Water the plants tonight." !in it }
        assertTrue(t.toString(), "להשקות את העציצים בערב." in t)
        assertEquals(View.TEXT_DIRECTION_FIRST_STRONG, search.textDirection)
        t = typed("zebra") { it.any { s -> s.startsWith("Nothing matches") } }
        assertTrue(t.toString(), "Nothing matches “zebra”" in t)
        clear().performClick()
        t = typed(search.text.toString()) { "Running ten minutes late." in it }
        assertEquals("", search.text.toString())
        assertTrue(t.toString(), "Running ten minutes late." in t && HomeTab.OLDER in t)
        assertFalse(clear().isShown)
    }

    private fun searchBox(a: MainActivity) = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().single { it.contentDescription == HomeTab.SEARCH }
    private fun waitFor(a: MainActivity, until: (List<String>) -> Boolean): List<String> {
        repeat(200) { idle(); if (until(texts(a))) return texts(a); Thread.sleep(10) }
        return texts(a)
    }

    /** A5: deleting a card from search results redraws the filtered list. */
    @Test fun deleteFromASearchRefreshesIt() {
        add("Water the plants tonight.")
        add("Plants need a bigger pot.")
        add("Running ten minutes late.")
        val a = launch()
        searchBox(a).setText("plants")
        waitFor(a) { "Running ten minutes late." !in it }
        // Newest first: the first ⋮ is "Plants need a bigger pot."
        walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith("More actions for dictation from ") == true }.performClick()
        val m = ShadowPopupMenu.getLatestPopupMenu()
        shadowOf(m).onMenuItemClickListener.onMenuItemClick(m.menu.getItem(1))
        ShadowAlertDialog.getLatestAlertDialog().getButton(android.app.AlertDialog.BUTTON_POSITIVE).performClick()
        val t = waitFor(a) { "Plants need a bigger pot." !in it }
        assertTrue(t.toString(), "Water the plants tonight." in t)
        assertFalse(t.toString(), "Plants need a bigger pot." in t || "Running ten minutes late." in t)
    }

    /** A5: spaces alone are no search: every card, no ×, "Older dictations" stays. */
    @Test fun blankQueryIsNoSearch() {
        add("Water the plants tonight.")
        add("Running ten minutes late.")
        val a = launch()
        searchBox(a).setText("   ")
        val t = waitFor(a) { false }
        assertTrue(t.toString(), "Water the plants tonight." in t && "Running ten minutes late." in t && HomeTab.OLDER in t)
        assertFalse(walk(a.window.decorView).single { it.contentDescription == HomeTab.CLEAR }.isShown)
    }

    /** A5: a search draws at most HOME_LIMIT cards and then keeps "Older dictations" one tap away. */
    @Test fun aCappedSearchKeepsOlderDictations() {
        val now = System.currentTimeMillis()
        repeat(dev.murmur.data.ShellPages.HOME_LIMIT + 1) { add("Plant note $it.", at = now - it * 1_000L) }
        val a = launch()
        searchBox(a).setText("plant")
        val t = waitFor(a) { HomeTab.OLDER in it && "Plant note 0." in it }
        assertTrue(t.toString(), HomeTab.OLDER in t)
        assertFalse("the oldest match is cut", "Plant note ${dev.murmur.data.ShellPages.HOME_LIMIT}." in t)
    }

    @Test fun moreMenuOpensDetailsAndDeletes() {
        add("Delete me.")
        val a = launch()
        val id = app.history.recent().single().id
        val more = walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith("More actions for dictation from ") == true }
        more.performClick()
        val menu = ShadowPopupMenu.getLatestPopupMenu()
        val items = (0 until menu.menu.size()).map { menu.menu.getItem(it).title.toString() }
        assertEquals(listOf("Open details", "Delete"), items)
        assertFalse("no Retry: audio is never stored", items.any { it.startsWith("Retry") })
        shadowOf(menu).onMenuItemClickListener.onMenuItemClick(menu.menu.getItem(0))
        val i = shadowOf(a).nextStartedActivity
        assertEquals(HistoryActivity::class.java.name, i.component?.className)
        assertEquals(id, i.getLongExtra(HistoryActivity.EXTRA_ID, -1))

        more.performClick()
        val m2 = ShadowPopupMenu.getLatestPopupMenu()
        shadowOf(m2).onMenuItemClickListener.onMenuItemClick(m2.menu.getItem(1))
        ShadowAlertDialog.getLatestAlertDialog().getButton(android.app.AlertDialog.BUTTON_POSITIVE).performClick()
        repeat(200) { idle(); if ("No dictations yet" in texts(a)) return@repeat; Thread.sleep(10) }
        assertTrue(app.history.recent().isEmpty())
        assertTrue(texts(a).toString(), "No dictations yet" in texts(a))
    }

    @Test fun missingSetupShowsANoticeThatOpensPermissions() {
        val a = launch()
        val notice = walk(a.window.decorView).first { it.isClickable && (it as? android.widget.TextView)?.text?.startsWith("Dictation can't start yet.") == true }
        assertTrue(notice.toString(), (notice as android.widget.TextView).text.toString().endsWith("in Permissions."))
        notice.performClick()
        assertEquals(PermissionsActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }

    /** A phone where setup was put off: both notices, and the first names what is missing. */
    @Test fun aPhoneThatWasNeverSetUpSaysSo() {
        app.dev.setupCleanupDismissed = false
        val t = texts(launch())
        assertTrue(t.toString(), t.any { it.startsWith("Dictation can't start yet. Allow Microphone") })
        assertTrue(t.toString(), t.any { it.startsWith(HomeNotices.SETUP_CLEANUP) })
    }

    /** The organization's setup stopped before its speech model was here: Home leads back to it. */
    @Test fun aMissingOrganizationModelIsACard() {
        val (linked, call) = OrgNative.linked to OrgNative.call
        OrgNative.linked = { true }
        OrgNative.call = { """{"ok":true,"value":{"address":"murmur.example.com:443","applied":true,"name":"Example Org","model_pending":true}}""" }
        try {
            val a = launch()
            walk(a.window.decorView).first { it.isClickable && (it as? android.widget.TextView)?.text?.startsWith(MainActivity.FINISH_ORG) == true }.performClick()
            assertEquals(OrgSetupActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
        } finally { OrgNative.linked = linked; OrgNative.call = call }
    }

    @Test fun theTopBarOpensTheNotes() {
        val a = launch()
        walk(a.window.decorView).single { it.contentDescription == "Notes" }.performClick()
        assertEquals(NotesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }

    @Test fun setupCleanupCardOpensTheOwnServerSetupAndCanBeDismissed() {
        app.dev.setupCleanupDismissed = false
        val a = launch()
        fun card() = walk(a.window.decorView).firstOrNull { it.isClickable && (it as? android.widget.TextView)?.text?.startsWith(HomeNotices.SETUP_CLEANUP) == true }
        card()!!.performClick()
        val next = shadowOf(a).nextStartedActivity
        assertEquals(EnginesActivity::class.java.name, next.component?.className)
        assertEquals(dev.murmur.data.Functions.Engine.OWN_AI, EnginesActivity.engineOf(next))
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Dismiss" }.performClick(); idle()
        assertTrue(app.dev.setupCleanupDismissed)
        assertEquals(null, card())
        app.dev.setupCleanupDismissed = false
    }
}
