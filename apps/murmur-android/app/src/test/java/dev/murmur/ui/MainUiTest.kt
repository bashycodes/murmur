package dev.murmur.ui

import android.content.ClipboardManager
import android.view.View
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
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
import org.robolectric.shadows.ShadowToast

/** Home tab: every dictation as a card by day (a tap copies or retries, the chevron opens it), search, empty state. Its notices: HomeNoticesUiTest. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class MainUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @Before fun setUpDone() = UiTestKit.pastFirstRun()

    @After fun reset() { app.history.clear() }

    private fun add(text: String, route: String? = "remote", at: Long = System.currentTimeMillis()) =
        app.history.add(HistoryRow(0, at, "com.example.chat", "FORMATTED", text.lowercase(), text, true, 2_000, route = route), Retention.KEEP)

    private fun launch(): MainActivity {
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        val home = a.tab(dev.murmur.data.ShellPages.Tab.HOME) as HomeTab
        repeat(1000) { idle(); if (home.loaded) return a; Thread.sleep(10) }
        idle(); return a
    }

    @Test fun topBarTitleAndEmptyState() {
        val a = launch()
        val t = texts(a)
        assertTrue(t.toString(), "Murmur" in t)
        assertTrue("Nothing here yet" in t)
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

    /** A5: the slim search field looks in every text of a dictation, × clears it. */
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
            return waitFor(a, until)
        }
        var t = typed("PLANTS") { "Running ten minutes late." !in it }
        assertTrue(t.toString(), "Water the plants tonight." in t && "Plants need a bigger pot." in t)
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
        assertTrue(t.toString(), "Running ten minutes late." in t)
        assertFalse(clear().isShown)
    }

    private fun searchBox(a: MainActivity) = walk(a.window.decorView).filterIsInstance<android.widget.EditText>().single { it.contentDescription == HomeTab.SEARCH }
    private fun waitFor(a: MainActivity, until: (List<String>) -> Boolean): List<String> {
        // The clock too: a search starts a moment after the last key.
        repeat(1000) { shadowOf(android.os.Looper.getMainLooper()).idleFor(java.time.Duration.ofMillis(10)); if (until(texts(a))) return texts(a); Thread.sleep(10) }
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
        act(card(a, "Plants need a bigger pot."), "Delete")
        ShadowAlertDialog.getLatestAlertDialog().getButton(android.app.AlertDialog.BUTTON_POSITIVE).performClick()
        val t = waitFor(a) { "Plants need a bigger pot." !in it }
        assertTrue(t.toString(), "Water the plants tonight." in t)
        assertFalse(t.toString(), "Plants need a bigger pot." in t || "Running ten minutes late." in t)
    }

    /** A5: spaces alone are no search: every card, no ×. */
    @Test fun blankQueryIsNoSearch() {
        add("Water the plants tonight.")
        add("Running ten minutes late.")
        val a = launch()
        searchBox(a).setText("   ")
        val t = waitFor(a) { false }
        assertTrue(t.toString(), "Water the plants tonight." in t && "Running ten minutes late." in t)
        assertFalse(walk(a.window.decorView).single { it.contentDescription == HomeTab.CLEAR }.isShown)
    }

    /** All of a card's extra actions are TalkBack's; for the eye it has one icon. */
    @Test fun aCardHasOneIconAndTalkBackCanCopyAndDelete() {
        val id = add("Delete me.")!!
        val a = launch()
        val icons = walk(a.window.decorView).filterIsInstance<android.widget.ImageButton>().filter { it.parent.parent is android.widget.LinearLayout && it.isShown && it.contentDescription != "Notes" }
        assertEquals(listOf(HomeTab.OPEN), icons.map { it.contentDescription.toString() })
        icons.single().performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(HistoryActivity::class.java.name, i.component?.className)
        assertEquals(id, i.getLongExtra(HistoryActivity.EXTRA_ID, -1))
        assertEquals("no Retry: its recording is not kept", listOf("Copy", "Delete"), actions(card(a, "Delete me.")))
        act(card(a, "Delete me."), "Copy")
        assertEquals("Delete me.", clip())
        act(card(a, "Delete me."), "Delete")
        assertFalse("asks first", app.history.recent().isEmpty())
        ShadowAlertDialog.getLatestAlertDialog().getButton(android.app.AlertDialog.BUTTON_POSITIVE).performClick()
        assertTrue(waitFor(a) { "Nothing here yet" in it }.toString(), "Nothing here yet" in texts(a))
        assertTrue(app.history.recent().isEmpty())
    }

    private fun card(a: MainActivity, text: String) = walk(a.window.decorView).first { it.isClickable && it.contentDescription?.startsWith(text) == true }
    private fun clip() = ctx.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString()
    /** The names of TalkBack's extra actions on [card], and one of them done. */
    private fun actions(card: View) = card.createAccessibilityNodeInfo().actionList.filter { it.label != null && it.id != android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK }.map { it.label.toString() }
    private fun act(card: View, name: String) { card.performAccessibilityAction(card.createAccessibilityNodeInfo().actionList.last { it.label == name }.id, null); idle() }
    private fun tapName(card: View) = card.createAccessibilityNodeInfo().actionList.last { it.id == android.view.accessibility.AccessibilityNodeInfo.ACTION_CLICK }.label

    private val now = System.currentTimeMillis()
    /** [n] dictations a minute apart, "Note 1." the oldest. */
    private fun many(n: Int) = app.history.replaceAll((1..n).map { HistoryRow(0, now - (n - it) * 60_000L, "com.example.chat", "FORMATTED", "note $it", "Note $it.", true, 2_000, route = "remote") }, Retention.KEEP)
    private fun scroll(a: MainActivity) = a.findViewById<android.widget.ScrollView>(dev.murmur.R.id.screen_scroll)

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun scrollingShowsEveryDictationAndTheSearchFindsTheOldest() {
        many(250)
        val a = launch()
        assertFalse("read in parts", "Note 1." in texts(a))
        repeat(1000) { if ("Note 1." !in texts(a)) { scroll(a).fullScroll(View.FOCUS_DOWN); idle(); Thread.sleep(5) } }
        assertEquals("each once", (250 downTo 1).map { "Note $it." }, texts(a).filter { it.startsWith("Note ") })
        assertEquals("one heading a day", texts(a).count { it == "Today" }, 1)
        searchBox(a).setText("note 1")
        assertTrue("Note 1." in waitFor(a) { "Note 2." !in it && "Note 1." in it })
    }

    private fun home(a: MainActivity) = a.tab(dev.murmur.data.ShellPages.Tab.HOME) as HomeTab
    /** The read under way is over; what it found is not drawn before the next [idle]. */
    private fun read(thread: String) = repeat(1000) { if (Thread.getAllStackTraces().keys.none { it.name == thread }) return; Thread.sleep(10) }
    private fun notes(a: MainActivity) = texts(a).filter { it.startsWith("Note ") }

    /** A dictation added while a page is read, or a page wanted while the list is read again: no gap, nothing twice. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun aRowAddedWhileAPageIsReadLeavesNoGap() {
        for (pageFirst in listOf(true, false)) {
            many(250)
            val a = launch(); repeat(5) { idle() }
            assertEquals(100, notes(a).size)
            fun page() { scroll(a).scrollTo(0, 1_000_000); read("home-more") }
            fun again() { home(a).onShow(); read("home-load") }
            if (pageFirst) page()
            app.history.add(HistoryRow(0, now + 60_000L, "com.example.chat", "FORMATTED", "note 251", "Note 251.", true, 2_000, route = "remote"), Retention.KEEP)
            again()
            if (!pageFirst) page()
            repeat(1000) { if ("Note 1." !in texts(a)) { idle(); scroll(a).scrollTo(0, 1_000_000); Thread.sleep(5) } }
            assertEquals("page first: $pageFirst", (251 downTo 1).map { "Note $it." }, notes(a))
        }
    }

    /** A long list is not built again for one new dictation, a retry or a correction. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun aCardThatSaysTheSameIsKept() {
        many(50)
        val a = launch()
        fun cards() = walk(scroll(a)).filter { it.tag is HistoryRow }.associateBy { (it.tag as HistoryRow).finalText }
        val before = cards()
        app.history.add(HistoryRow(0, now + 1, "com.example.chat", "FORMATTED", "new", "Note new.", true, 2_000, route = "remote"), Retention.KEEP)
        app.history.applyCorrection(app.history.all().first { it.finalText == "Note 20." }.id, "Note 20 b.")
        app.history.delete(app.history.all().first { it.finalText == "Note 30." }.id)
        app.historyRevision.value += 1
        waitFor(a) { "Note new." in it }
        assertEquals(listOf("Note new.") + (50 downTo 1).filter { it != 30 }.map { if (it == 20) "Note 20 b." else "Note $it." }, notes(a))
        assertEquals(1, texts(a).count { it == "Today" })
        val after = cards()
        for ((text, v) in before) if (text != "Note 20." && text != "Note 30.") assertTrue(text, after[text] === v)
    }

    /** Each search reads every row: one starts after the last key, not at each. */
    @Test fun aSearchWaitsForTheLastKey() {
        add("Water the plants tonight."); add("Running ten minutes late.")
        val a = launch(); repeat(5) { idle() }
        for (q in listOf("w", "wa", "wat")) { searchBox(a).setText(q); idle(); assertTrue(q, Thread.getAllStackTraces().keys.none { it.name == "home-load" }) }
        assertTrue("Running ten minutes late." in texts(a))
        val t = waitFor(a) { "Running ten minutes late." !in it }
        assertTrue(t.toString(), "Water the plants tonight." in t && "Running ten minutes late." !in t)
    }

    /** The cards are read after Android has set the scroll position: another window, or a new process, still shows the same card. */
    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Test fun thePlaceInTheListAndTheSearchSurviveANewWindow() {
        many(250)
        fun top(a: MainActivity): String {
            val at = IntArray(2).also(scroll(a)::getLocationOnScreen)[1]
            return walk(scroll(a)).first { v -> v.tag is HistoryRow && IntArray(2).also(v::getLocationOnScreen)[1] + v.height > at }.contentDescription.toString()
        }
        fun ready(a: MainActivity, text: String): MainActivity { waitFor(a) { t -> t.any { it == text } }; repeat(5) { idle() }; return a }
        val c = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        ready(c.get(), "Note 250.")
        repeat(1000) { if ("Note 90." !in texts(c.get())) { scroll(c.get()).fullScroll(View.FOCUS_DOWN); idle(); Thread.sleep(5) } }
        val card = walk(scroll(c.get())).first { (it.tag as? HistoryRow)?.finalText == "Note 90." }
        scroll(c.get()).scrollTo(0, (card.parent as View).top + card.top + 20); idle()
        assertTrue(top(c.get()), top(c.get()).startsWith("Note 90."))
        val saved = android.os.Bundle()
        c.saveInstanceState(saved)

        c.recreate(); idle()
        ready(c.get(), "Note 90.")
        assertTrue("rotated: ${top(c.get())}", top(c.get()).startsWith("Note 90."))

        val next = ready(Robolectric.buildActivity(MainActivity::class.java).setup(saved).visible().get(), "Note 90.")
        assertTrue("a new process: ${top(next)}", top(next).startsWith("Note 90."))

        // A search comes back with its results, at the top where it was.
        val s = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        ready(s.get(), "Note 250.")
        searchBox(s.get()).setText("note 17")
        waitFor(s.get()) { "Note 250." !in it }
        s.recreate(); idle()
        val t = waitFor(s.get()) { "Note 17." in it && "Note 250." !in it }
        assertTrue(t.toString(), "Note 17." in t && "Note 250." !in t)
        assertEquals("note 17", searchBox(s.get()).text.toString())
        assertEquals(0, scroll(s.get()).scrollY)
    }

    @Test fun aListThatCannotBeReadKeepsItsCards() {
        add("Water the plants tonight.")
        val a = launch()
        val db = app.history.writableDatabase
        db.execSQL("ALTER TABLE history RENAME TO gone")
        try {
            a.tab(dev.murmur.data.ShellPages.Tab.HOME).onShow()
            assertTrue("Water the plants tonight." in waitFor(a) { false })
        } finally { db.execSQL("ALTER TABLE gone RENAME TO history") }
    }

    /** What was typed is what the card shows, copies and is found by; a long one ends after six lines. */
    @Test fun aTranslatedCardShowsAndCopiesTheTranslation() {
        app.history.add(HistoryRow(0, now, "com.example.chat", "FORMATTED", "see you soon", "See you soon.", true, 900, transform = "Translate to French", transformed = "À bientôt."), Retention.KEEP)
        val a = launch()
        assertFalse("See you soon." in texts(a))
        card(a, "À bientôt.").performClick()
        assertEquals("À bientôt.", clip())
        val text = walk(a.window.decorView).filterIsInstance<android.widget.TextView>().single { it.text.toString() == "À bientôt." }
        assertEquals(6 to android.text.TextUtils.TruncateAt.END, text.maxLines to text.ellipsize)
        searchBox(a).setText("BIENTÔT")
        assertTrue("À bientôt." in waitFor(a) { false })
    }

    private fun failed(audio: Boolean): Long {
        val id = app.history.add(HistoryRow(0, now, "com.example.chat", "ERROR", "", "", false, 1_500, fallbackReason = "It took too long."), Retention.KEEP)!!
        if (audio) app.history.recordAudio(id, ShortArray(1_600) { 100 }, 20)
        return id
    }

    @Test fun aFailedCardIsTriedAgainByATap() {
        failed(audio = true)
        val a = launch()
        assertTrue(texts(a).toString(), "Not transcribed. It took too long." in texts(a) && HomeTab.TRY_AGAIN in texts(a))
        val card = card(a, "Not transcribed.")
        assertEquals("Retry", tapName(card))
        assertEquals("nothing to copy", listOf("Retry", "Delete"), actions(card))
        card.performClick()
        // The service does it, and none runs in a unit test.
        assertEquals(RetryUi.NEEDS_SERVICE, ShadowToast.getTextOfLatestToast())
        assertEquals(null, shadowOf(a).nextStartedActivity)
    }

    @Test fun aFailedCardWithoutARecordingOpensItsPage() {
        val id = failed(audio = false)
        val a = launch()
        assertFalse(HomeTab.TRY_AGAIN in texts(a))
        val card = card(a, "Not transcribed.")
        assertEquals(HomeTab.OPEN, tapName(card))
        card.performClick()
        assertEquals(id, shadowOf(a).nextStartedActivity.getLongExtra(HistoryActivity.EXTRA_ID, -1))
    }

    @Test fun aCardSaysThatItWasNotTypedInUntilItIs() {
        val id = app.history.add(HistoryRow(0, now, "com.example.chat", "FORMATTED", "call the shop", "Call the shop.", false, 900, insertOutcome = "target_changed"), Retention.KEEP)!!
        val a = launch()
        assertTrue(texts(a).toString(), texts(a).any { it.endsWith("Not typed in. Tap to copy.") })
        assertTrue(card(a, "Call the shop.").contentDescription.endsWith("Not typed in. Tap to copy."))
        app.history.setOutcome(id, dev.murmur.debug.InsertOutcome.INSERTED)
        app.historyRevision.value += 1
        val t = waitFor(a) { it.none { s -> "Not typed in" in s } }
        assertTrue(t.toString(), t.none { "Not typed in" in it })
    }

    @Test fun nothingIsSavedSaysWhereToChangeIt() {
        app.settings.save(app.settings.load().copy(retention = Retention.NEVER))
        val t = texts(launch())
        assertTrue(t.toString(), "Dictations are not saved" in t && "Change this in Settings › Privacy & backup." in t)
    }

    @org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
    @Config(qualifiers = "w360dp-h640dp-xxhdpi")
    @Test fun theCardsFitAtTheLargestFont() {
        RuntimeEnvironment.setFontScale(2f)
        try {
            add("Send me the address again?", route = "remote"); add("Water the plants tonight.", route = "remote")
            app.history.add(HistoryRow(0, now, "com.example.chat", "FORMATTED", "call the shop", "Call the shop.", false, 900, insertOutcome = "target_changed", route = "local"), Retention.KEEP)
            failed(audio = true)
            val a = launch()
            UiTestKit.assertTouchTargets(a, "home, largest")
            val right = a.resources.displayMetrics.widthPixels
            for (v in walk(scroll(a)).filter { it.isShown && it.width > 0 }) assertTrue("$v", IntArray(2).also(v::getLocationOnScreen)[0] + v.width <= right)
            for (v in walk(scroll(a)).filterIsInstance<android.widget.TextView>().filter { it.isShown && it !is android.widget.EditText }) assertTrue("${v.text}", v.layout.height <= v.height && v.lineCount <= HomeTab.MAX_LINES + 2)
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @Test fun theTopBarOpensTheNotes() {
        val a = launch()
        walk(a.window.decorView).single { it.contentDescription == "Notes" }.performClick()
        assertEquals(NotesActivity::class.java.name, shadowOf(a).nextStartedActivity.component?.className)
    }
}
