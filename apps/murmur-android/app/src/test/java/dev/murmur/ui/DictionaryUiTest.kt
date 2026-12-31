package dev.murmur.ui

import android.content.DialogInterface
import android.content.Intent
import android.view.View
import android.view.WindowManager
import android.widget.EditText
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.admin.AdminCode
import dev.murmur.admin.AdminResult
import dev.murmur.admin.TeamDictionary
import dev.murmur.admin.TeamDictionaryApi
import dev.murmur.admin.TeamRefresh
import dev.murmur.core.DictEntry
import dev.murmur.data.DictionaryPages.Kind
import dev.murmur.data.ShellPages.Tab
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import dev.murmur.ui.UiTestKit.Look
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.tabs.DictionaryTab
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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
import org.robolectric.shadows.ShadowAlertDialog

/**
 * The Dictionary tab (search, rows, FAB, delete, suggestions, import / export) and the
 * add / edit page (Save, Delete, inline errors, Discard prompt).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w360dp-h640dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class DictionaryUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val store get() = app.dictionary

    private val savedTeam = TeamDictionary.factory

    @Before fun startUp() { UiTestKit.awaitStartUp(); UiTestKit.pastFirstRun() }

    @After fun clear() {
        store.replaceAll(emptyList())
        app.suggestions.update { Suggestions() }
        TeamDictionary.factory = { null }
        app.team.refreshNow()
        TeamDictionary.factory = savedTeam
    }

    /** A server whose team dictionary holds [entries] (no natives). */
    private fun teamServer(entries: List<DictEntry>) {
        val api = object : TeamDictionaryApi {
            override fun cached(): AdminResult<List<DictEntry>> = AdminResult.Ok(entries)
            override fun refresh(): AdminResult<TeamRefresh> = AdminResult.Ok(TeamRefresh(entries, true))
            override fun add(word: String, replacement: String): AdminResult<List<DictEntry>> = AdminResult.Err(AdminCode.FORBIDDEN)
            override fun remove(word: String): AdminResult<List<DictEntry>> = AdminResult.Err(AdminCode.FORBIDDEN)
        }
        TeamDictionary.factory = { api }
        app.team.refreshNow()
    }

    private fun launch(i: Intent) = Robolectric.buildActivity(DictionaryActivity::class.java, i).setup().visible().get()

    private fun tab(t: Tab): Pair<MainActivity, DictionaryTab> {
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        idle()
        a.frame.navView(t).performClick(); idle()
        assertEquals(t, a.current)
        return a to a.tab(t) as DictionaryTab
    }

    private fun byDescription(a: android.app.Activity, d: String): View = walk(a.window.decorView).first { it.contentDescription?.toString() == d && UiTestKit.visible(it) }

    // ---- tabs ----

    @Test fun wordsFixesAndSnippetsAreOneSortedList() {
        store.replaceAll(listOf(DictEntry("Wolt", null, false), DictEntry("jason", "JSON", false), DictEntry("my address", "12 Elm Road,\n4th floor", true)))
        val (a, t) = tab(Tab.DICTIONARY)
        assertTrue(a.frame.navView(Tab.DICTIONARY).isSelected)
        val tx = texts(a)
        val rows = listOf("jason", "becomes JSON", "my address", "12 Elm Road, 4th floor", "Wolt")
        assertEquals(rows, tx.filter { it in rows })
        for (gone in listOf("Yours", "Snippets", "Suggested", "Words")) assertFalse(gone, gone in tx)
        assertEquals("Add", t.fab.contentDescription)
        // The FAB floats at the bottom right of the tab host, i.e. above the bottom nav.
        val lp = t.fab.layoutParams as android.widget.FrameLayout.LayoutParams
        assertEquals(android.view.Gravity.END or android.view.Gravity.BOTTOM, lp.gravity)
        assertTrue(generateSequence(t.fab.parent as View?) { it.parent as? View }.any { it === a.frame.host })
        // One TalkBack stop per row.
        byDescription(a, "jason, replaced with JSON"); byDescription(a, "my address, inserts 12 Elm Road, 4th floor")
        UiTestKit.assertTouchTargets(a, "dictionary tab")
        t.fab.performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(DictionaryActivity::class.java.name, i.component?.className)
        assertFalse(i.hasExtra(DictionaryActivity.EXTRA_WORD))
    }

    @Test fun searchIsThereFromEightEntries() {
        val eight = (1..8).map { DictEntry("Example $it") }
        store.replaceAll(eight.take(7))
        assertFalse(UiTestKit.visible(tab(Tab.DICTIONARY).second.search))
        store.replaceAll(eight)
        val (a, t) = tab(Tab.DICTIONARY)
        assertTrue(UiTestKit.visible(t.search))
        assertEquals("Search dictionary" to "Search", t.search.contentDescription to t.search.hint.toString())
        UiTestKit.assertTouchTargets(a, "dictionary tab with search")
        // Deleting one of the found entries doesn't take the box away while its text still filters.
        t.search.setText("Example 8")
        val row = byDescription(a, "Example 8")
        row.performLongClick()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(UiTestKit.visible(t.search) && "Nothing matches “Example 8”" in texts(a))
    }

    @Test fun searchFiltersByWordOrReplacementAndShowsNoMatch() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L))) }
        store.replaceAll(listOf(DictEntry("jason", "JSON", false), DictEntry("Wolt", null, false)) + (1..6).map { DictEntry("Example $it") })
        val (a, t) = tab(Tab.DICTIONARY)
        t.search.setText("json")
        assertTrue("becomes JSON" in texts(a)); assertFalse("Wolt" in texts(a))
        assertFalse("only what was searched", "Hetzner" in texts(a) || "Yours" in texts(a))
        t.search.setText("zzz")
        assertTrue("Nothing matches “zzz”" in texts(a))
        t.search.setText("")
        assertTrue("Wolt" in texts(a) && "Hetzner" in texts(a))
    }

    @Test fun emptyDictionaryShowsItsEmptyState() {
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue(DictionaryTab.EMPTY in texts(a))
        store.replaceAll(listOf(DictEntry("sig", "Best", true)))
        assertFalse("a snippet alone is not empty", DictionaryTab.EMPTY in texts(tab(Tab.DICTIONARY).first))
    }

    @Test fun learnFromMyEditsIsTheLastRow() {
        val (a, _) = tab(Tab.DICTIONARY)
        val was = app.settings.load().learnFromEdits
        val row = UiTestKit.rowTitled(a, DictionaryTab.LEARN)
        assertEquals(was, row.createAccessibilityNodeInfo().isChecked)
        row.performClick()
        assertEquals(!was, app.settings.load().learnFromEdits)
        assertEquals(SettingsActivity.SAVED, org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        row.performClick()
    }

    @Test fun tapEditsAndDeleteIsATalkBackActionThatAsksFirst() {
        store.replaceAll(listOf(DictEntry("kubectl", null, false)))
        val (a, _) = tab(Tab.DICTIONARY)
        val row = byDescription(a, "kubectl")
        row.performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(DictionaryActivity.PAGE_EDIT, i.getStringExtra(DictionaryActivity.EXTRA_PAGE))
        assertEquals("kubectl", i.getStringExtra(DictionaryActivity.EXTRA_WORD))
        val del = row.createAccessibilityNodeInfo().actionList.first { it.label == "Delete" }
        row.performAccessibilityAction(del.id, null)
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d)
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(store.all().isEmpty())
        assertTrue(DictionaryTab.EMPTY in texts(a))
    }

    @Test fun snippetsAreCardsThatSearchFindsAndATapEdits() {
        store.replaceAll(listOf(DictEntry("my sign-off", "Thanks,\nAlex", true), DictEntry("on my way", "On my way, be there in 15 minutes.", true), DictEntry("Wolt", null, false)))
        val (a, t) = tab(Tab.DICTIONARY)
        val tx = texts(a)
        assertTrue(tx.toString(), "my sign-off" in tx && "Thanks, Alex" in tx && "on my way" in tx)
        byDescription(a, "my sign-off, inserts Thanks, Alex")
        UiTestKit.assertTouchTargets(a, "snippets")
        t.search.setText("15 min")
        assertTrue("on my way" in texts(a)); assertFalse("my sign-off" in texts(a) || "Wolt" in texts(a))
        byDescription(a, "on my way, inserts On my way, be there in 15 minutes.").performClick()
        assertEquals(Kind.SNIPPETS.name, shadowOf(a).nextStartedActivity.getStringExtra(DictionaryActivity.EXTRA_KIND))
    }

    @Test fun tabReloadsWhenTheShellResumes() {
        val ctl = Robolectric.buildActivity(MainActivity::class.java).setup().visible()
        val a = ctl.get(); idle()
        a.frame.navView(Tab.DICTIONARY).performClick(); idle()
        ctl.pause()
        store.replaceAll(listOf(DictEntry("Tailscale", null, false)))
        ctl.resume(); idle()
        assertTrue("Tailscale" in texts(a))
    }

    @Test fun suggestionsShowAboveTheWordsAndTheTickAddsTheWordWithoutAQuestion() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L))) }
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue(texts(a).toString(), "Suggested" in texts(a) && "Hetzner" in texts(a) && "Yours" in texts(a))
        UiTestKit.assertTouchTargets(a, "suggestions")
        assertFalse("One suggestion has no Dismiss all", "Dismiss all" in texts(a))
        byDescription(a, "Add Hetzner").performClick(); idle()
        assertNull(ShadowAlertDialog.getLatestAlertDialog())
        assertEquals(listOf(DictEntry("Hetzner")), store.all())
        assertFalse("Suggested" in texts(a) || "Yours" in texts(a))
    }

    @Test fun aSuggestionTheDictionaryAlreadyProducesIsNotShown() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L), Suggestion("Quillon", "quill on", "pkg", 1L))) }
        store.replaceAll(listOf(DictEntry("hets ner", "Hetzner")))
        teamServer(listOf(DictEntry("Velloria")))
        app.suggestions.update { it.copy(pending = it.pending + Suggestion("Velloria", "vell oria", "pkg", 1L)) }
        val before = app.suggestions.load()
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue("Quillon" in texts(a)); assertFalse("Hetzner" in texts(a))
        assertFalse("the team's word is no suggestion", "Dismiss Velloria" in walk(a.window.decorView).map { it.contentDescription?.toString() })
        // Hidden, not dropped: the team may take its word back.
        assertEquals("looking writes nothing", before, app.suggestions.load())
        teamServer(emptyList()); idle()
        byDescription(a, "Dismiss Velloria")
    }

    @Test fun dismissAllTakesOnlyTheWordsShownAndUndoKeepsWhatWasLearnedSince() {
        val (hetzner, quillon) = Suggestion("Hetzner", "hetsner", "pkg", 1L) to Suggestion("Quillon", "quill on", "pkg", 1L)
        val (zorbit, vexmar) = Suggestion("Zorbit", "zor bit", "pkg", 2L) to Suggestion("Vexmar", "vex mar", "pkg", 3L)
        fun learn(s: Suggestion) = app.suggestions.update { it.copy(pending = listOf(s) + it.pending) }
        app.suggestions.update { Suggestions(listOf(hetzner, quillon), listOf("teh")) }
        val (a, _) = tab(Tab.DICTIONARY)
        val button = { label: String -> walk(a.window.decorView).first { it is android.widget.Button && it.text.toString() == label } }
        learn(zorbit)
        button("Dismiss all").performClick(); idle()
        assertEquals(Suggestions(listOf(zorbit), listOf("teh", "hetzner", "quillon")), app.suggestions.load())
        assertTrue("Zorbit" in texts(a))
        learn(vexmar)
        button("Undo").performClick(); idle()
        assertEquals(Suggestions(listOf(vexmar, zorbit, hetzner, quillon), listOf("teh")), app.suggestions.load())
        // A second "Dismiss all" before the Undo: it brings back both.
        app.suggestions.update { Suggestions(listOf(hetzner, quillon)) }
        a.frame.navView(Tab.HOME).performClick(); idle(); a.frame.navView(Tab.DICTIONARY).performClick(); idle()
        button("Dismiss all").performClick(); idle()
        learn(zorbit); learn(vexmar)
        // Draws the tab again.
        teamServer(listOf(DictEntry("Velloria"))); idle()
        button("Dismiss all").performClick(); idle()
        button("Undo").performClick(); idle()
        assertEquals(setOf(hetzner, quillon, zorbit, vexmar), app.suggestions.load().pending.toSet())
        assertTrue(app.suggestions.load().dismissed.isEmpty())
    }

    @Test fun dismissAllClearsEverySuggestionAndUndoStaysUntilTheTabIsLeft() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L), Suggestion("Quillon", "quill on", "pkg", 1L))) }
        val before = app.suggestions.load()
        val (a, _) = tab(Tab.DICTIONARY)
        byDescription(a, "Dismiss Quillon")
        UiTestKit.assertTouchTargets(a, "suggestions with Dismiss all")
        val button = { label: String -> walk(a.window.decorView).first { it is android.widget.Button && it.text.toString() == label } }
        button("Dismiss all").performClick(); idle()
        assertFalse("Suggested" in texts(a))
        assertEquals(listOf("hetzner", "quillon"), app.suggestions.load().dismissed)
        assertTrue(store.all().isEmpty())
        // Undo restores both lists.
        UiTestKit.assertTouchTargets(a, "dismiss all undo")
        button("Undo").performClick(); idle()
        assertEquals(before, app.suggestions.load())
        assertTrue("Hetzner" in texts(a) && DictionaryTab.DISMISSED !in texts(a))
        button("Dismiss all").performClick(); idle()
        org.robolectric.shadows.ShadowLooper.idleMainLooper(60, java.util.concurrent.TimeUnit.SECONDS)
        assertTrue(DictionaryTab.DISMISSED in texts(a))
        a.frame.navView(Tab.HOME).performClick(); idle()
        a.frame.navView(Tab.DICTIONARY).performClick(); idle()
        assertFalse(DictionaryTab.DISMISSED in texts(a))
        assertEquals(listOf("hetzner", "quillon"), app.suggestions.load().dismissed)
    }

    @Test fun importExportActionOpensTheFilePicker() {
        val (a, _) = tab(Tab.DICTIONARY)
        byDescription(a, "Import or export").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        shadowOf(d).clickOnItem(1)
        val i = shadowOf(a).nextStartedActivity
        assertEquals(DictionaryActivity.PAGE_EXPORT, i.getStringExtra(DictionaryActivity.EXTRA_PAGE))
        val t = launch(i)
        val req = shadowOf(t).nextStartedActivityForResult
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, req.intent.action)
        shadowOf(t).receiveResult(req.intent, android.app.Activity.RESULT_CANCELED, null)
        assertTrue(t.isFinishing)
    }

    // ---- add / edit page ----

    private fun fields(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<EditText>().let { it[0] to it[1] }
    private fun exact(a: android.app.Activity) = walk(a.window.decorView).filterIsInstance<TextView>().single { it.text.toString() == "Insert exactly as written" }

    @Test fun newEntryStartsInTheFirstFieldWithTheKeyboard() {
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        assertEquals("New entry", a.title.toString())
        assertTrue(texts(a).containsAll(listOf("New entry", "Word or text", "When I say (optional)", "Save")))
        val (text, say) = fields(a)
        assertTrue(text.isFocused)
        assertEquals(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE, a.window.attributes.softInputMode and WindowManager.LayoutParams.SOFT_INPUT_MASK_STATE)
        // The keyboard's Next goes to the second field.
        text.onEditorAction(android.view.inputmethod.EditorInfo.IME_ACTION_NEXT)
        assertTrue(say.isFocused)
        UiTestKit.assertTouchTargets(a, "new entry")
        val save = a.saveButton!!
        assertFalse("pristine", save.isEnabled)
        assertFalse("no Delete on a new entry", "Delete" in texts(a))
        text.setText("Tailscale")
        assertTrue(save.isEnabled)
        save.performClick()
        assertEquals(listOf(DictEntry("Tailscale")), store.all())
        assertTrue(a.isFinishing)
    }

    @Test fun whenISayIsWhatIsHeard() {
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        val (text, say) = fields(a)
        say.setText("tail scale")
        assertFalse("nothing to write for it", a.saveButton!!.isEnabled)
        text.setText("Tailscale")
        a.saveButton!!.performClick()
        assertEquals(listOf(DictEntry("tail scale", "Tailscale")), store.all())
    }

    @Test fun aWordThatIsThereIsRefusedUnderItsFieldAndNothingIsReplaced() {
        store.replaceAll(listOf(DictEntry("tailscail", "Tailscale", false)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        val (text, say) = fields(a)
        text.setText("Tailscail")
        assertTrue(texts(a).toString(), "\"Tailscail\" is already in the dictionary." in texts(a))
        a.saveButton!!.performClick()
        text.setText("Tailscale"); say.setText("tailscail")
        assertTrue("\"tailscail\" is already in the dictionary." in texts(a))
        a.saveButton!!.performClick()
        assertFalse(a.isFinishing)
        assertEquals(listOf(DictEntry("tailscail", "Tailscale", false)), store.all())
    }

    @Test fun insertExactlyShowsOnceSomethingIsSaidAndTakesLines() {
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        val (text, say) = fields(a)
        assertFalse(UiTestKit.visible(exact(a)))
        text.setText("Best,"); say.setText("sign off")
        val row = rowTitled(a, "Insert exactly as written")
        assertEquals(android.widget.Switch::class.java.name, row.createAccessibilityNodeInfo().className)
        assertTrue("a word is one line", text.isSingleLine)
        row.performClick()
        assertFalse(text.isSingleLine)
        text.append("\nAlex")
        a.saveButton!!.performClick()
        assertEquals(listOf(DictEntry("sign off", "Best,\nAlex", true)), store.all())
    }

    /** Opened and left, and opened, saved and left: the file has the same bytes; an edit keeps the use count. */
    @Test fun anUnchangedEntryKeepsItsBytesAndAnEditItsRank() {
        val file = java.io.File(ctx.filesDir, "dictionary.json")
        store.replaceAll(listOf(DictEntry("sign off", "Best,\nAlex", true, uses = 9), DictEntry("Quillford", uses = 14), DictEntry("two  spaces", "Two spaces ", uses = 2)))
        val bytes = file.readText()
        for (w in store.all().map { it.word }) {
            val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, w))
            assertEquals("Edit entry", a.title.toString())
            assertFalse(w, a.saveButton!!.isEnabled)
            a.saveButton!!.performClick()
            byDescription(a, "Back").performClick()
            assertTrue("$w: nothing to discard", a.isFinishing)
            assertEquals(bytes, file.readText())
        }
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "sign off"))
        assertTrue(rowTitled(a, "Insert exactly as written").createAccessibilityNodeInfo().isChecked)
        assertEquals("Best,\nAlex", fields(a).first.text.toString())
        fields(a).first.append("andra")
        a.saveButton!!.performClick()
        assertEquals(DictEntry("sign off", "Best,\nAlexandra", true, uses = 9), store.all().first())
    }

    @Test fun backOnAChangedFormAsks() {
        store.replaceAll(listOf(DictEntry("my address", "12 Elm Road", true)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "my address"))
        fields(a).second.setText("")
        // A long text would turn into a word: refused, and the switch stays in reach.
        assertTrue(dev.murmur.data.DictionaryForm.NEEDS_SAY in texts(a) && UiTestKit.visible(exact(a)))
        assertFalse(a.saveButton!!.isEnabled)
        byDescription(a, "Back").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertTrue(d.isShowing)
        assertEquals("Discard your change?", shadowOf(d).title)
        assertFalse(a.isFinishing)
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(a.isFinishing)
        assertEquals(listOf(DictEntry("my address", "12 Elm Road", true)), store.all())
    }

    /** Rotation, a theme change, or Android ending the app in the background. */
    @Test fun whatIsTypedOutlivesTheWindow() {
        store.replaceAll(listOf(DictEntry("kubectl"), DictEntry("sign off", "Best,\nAlex", true)))
        fun again(word: String?, type: (android.app.Activity) -> Unit): DictionaryActivity {
            val c = Robolectric.buildActivity(DictionaryActivity::class.java, DictionaryActivity.editIntent(ctx, Kind.WORDS, word)).setup().visible()
            type(c.get()); idle()
            return c.recreate().get().also { idle() }
        }
        val a = again(null) { fields(it).first.setText("Best,"); fields(it).second.setText("bye now"); rowTitled(it, "Insert exactly as written").performClick(); fields(it).first.append("\nAlex"); fields(it).second.requestFocus() }
        assertEquals("Best,\nAlex" to "bye now", fields(a).let { (t, s) -> t.text.toString() to s.text.toString() })
        assertTrue(rowTitled(a, "Insert exactly as written").createAccessibilityNodeInfo().isChecked)
        assertTrue("typing goes on where it was", fields(a).second.isFocused && fields(a).second.selectionEnd == "bye now".length)
        byDescription(a, "Back").performClick()
        assertFalse(a.isFinishing)
        assertEquals("Discard your change?", shadowOf(ShadowAlertDialog.getLatestAlertDialog()).title)
        a.saveButton!!.performClick()
        assertEquals(DictEntry("bye now", "Best,\nAlex", true), store.all().last())

        val edited = again("kubectl") { fields(it).second.setText("cube control") }
        edited.saveButton!!.performClick()
        assertEquals(DictEntry("cube control", "kubectl"), store.all().first())
        val untouched = again("sign off") { }
        assertFalse(untouched.saveButton!!.isEnabled)
        byDescription(untouched, "Back").performClick()
        assertTrue(untouched.isFinishing)
    }

    @Test fun backOnACleanFormLeaves() {
        store.replaceAll(listOf(DictEntry("kubectl", null, false)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, "kubectl"))
        byDescription(a, "Back").performClick()
        assertTrue(a.isFinishing)
    }

    @Test fun deleteAsksAndTouchTargets() {
        store.replaceAll(listOf(DictEntry("sig", "Best,\nAlex", true)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "sig"))
        UiTestKit.assertTouchTargets(a, "edit")
        walk(a.window.decorView).single { it is android.widget.Button && it.text.toString() == "Delete" }.performClick()
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(store.all().isEmpty())
        assertTrue(a.isFinishing)
    }

    // ---- team dictionary ----

    @Test fun teamWordsShowReadOnlyUnderTheOwnList() {
        store.replaceAll(listOf(DictEntry("zephyr", "Zephyr", false)))
        teamServer(listOf(DictEntry("Quillon"), DictEntry("brixwell", "Brixwell")))
        val (a, t) = tab(Tab.DICTIONARY)
        val tx = texts(a)
        assertTrue(tx.toString(), DictionaryTab.TEAM in tx && "Yours" in tx)
        assertTrue(tx.toString(), "Quillon" in tx && "brixwell" in tx && "becomes Brixwell" in tx)
        // Read-only: no tap target, no Delete action, nothing in the personal store.
        val row = byDescription(a, "brixwell, replaced with Brixwell")
        assertFalse(row.isClickable)
        assertTrue(row.createAccessibilityNodeInfo().actionList.none { it.label == "Delete" })
        assertEquals(1, store.all().size)
        // Search covers the team words too.
        t.search.setText("quil")
        assertTrue("Quillon" in texts(a)); assertFalse("becomes Brixwell" in texts(a) || "Yours" in texts(a) || "Nothing matches “quil”" in texts(a))
        UiTestKit.assertTouchTargets(a, "dictionary tab with team words")
    }

    @Test fun aRefreshWhileTheTabShowsRedraws() {
        val (a, _) = tab(Tab.DICTIONARY)
        assertFalse(DictionaryTab.TEAM in texts(a))
        teamServer(listOf(DictEntry("Velloria")))
        idle()
        assertTrue("Velloria" in texts(a))
    }

    /** A 401 clears the cached list (`murmur_remote::team_dict`): the section goes, nothing claims a saved copy. */
    @Test fun aRefusedKeyLeavesNoTeamListInUse() {
        teamServer(listOf(DictEntry("Quillon")))
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue("Quillon" in texts(a))
        val refused = object : TeamDictionaryApi {
            override fun cached(): AdminResult<List<DictEntry>> = AdminResult.Ok(emptyList())
            override fun refresh(): AdminResult<TeamRefresh> =
                AdminResult.Ok(TeamRefresh(emptyList(), true, AdminResult.Err(AdminCode.UNAUTHORIZED)))
            override fun add(word: String, replacement: String): AdminResult<List<DictEntry>> = AdminResult.Err(AdminCode.UNAUTHORIZED)
            override fun remove(word: String): AdminResult<List<DictEntry>> = AdminResult.Err(AdminCode.UNAUTHORIZED)
        }
        TeamDictionary.factory = { refused }
        app.team.refreshNow()
        idle()
        val tx = texts(a)
        assertFalse(tx.toString(), DictionaryTab.TEAM in tx || "Quillon" in tx)
        assertTrue(tx.toString(), tx.none { it.contains("saved copy", ignoreCase = true) })
        assertEquals(emptyList<DictEntry>(), app.dictationDictionary())
    }

    @Test fun noServerNoTeamSection() {
        teamServer(listOf(DictEntry("Quillon")))
        TeamDictionary.factory = { null }
        app.team.refreshNow()
        val (a, _) = tab(Tab.DICTIONARY)
        assertFalse(DictionaryTab.TEAM in texts(a))
        assertFalse("Quillon" in texts(a))
        assertEquals(emptyList<DictEntry>(), app.dictationDictionary())
    }

    @Test fun dictationGetsTheTeamWordsUnderTheOwnOnes() {
        store.replaceAll(listOf(DictEntry("zephyr", "Zephyr", false)))
        teamServer(listOf(DictEntry("Zephyr", "ZephyrCo"), DictEntry("Quillon")))
        assertEquals(listOf(DictEntry("zephyr", "Zephyr", false), DictEntry("Quillon")), app.dictationDictionary())
        // Never written into the personal store, its export or backups.
        assertFalse("Quillon" in store.exportJson())
    }

    @Test fun editingAMissingEntryCloses() {
        val ctl = Robolectric.buildActivity(DictionaryActivity::class.java, DictionaryActivity.editIntent(ctx, Kind.WORDS, "gone")).setup()
        assertTrue(ctl.get().isFinishing)
    }

    /** System Back asks like the arrow: it used to drop what was typed. */
    @Suppress("DEPRECATION")
    @Test fun systemBackAsksBeforeTypedTextIsLost() {
        val a = Robolectric.buildActivity(DictionaryActivity::class.java, DictionaryActivity.editIntent(ctx, Kind.WORDS, null)).setup().visible().get()
        walk(a.window.decorView).filterIsInstance<EditText>().first().setText("Quillford")
        a.onBackPressed(); idle()
        assertFalse(a.isFinishing)
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(a.isFinishing)
    }

    // ---- Hebrew and mixed entries, the largest font, pictures ----

    private val hebrew = listOf(
        DictEntry("קוברנטיס"), DictEntry("טייל סקייל", "Tailscale"), DictEntry("Aroma", "ארומה!"), DictEntry("הכתובת שלי", "רחוב הדוגמה 12, קומה 4, דלת שמאל", true),
        DictEntry("my address", "12 Elm Road, 4th floor, ring twice", true), DictEntry("tail scale", "Tailscale"), DictEntry("Kubernetes"), DictEntry("Zürich"),
    )

    private fun text(a: android.app.Activity, s: String): TextView = walk(a.window.decorView).filterIsInstance<TextView>().first { UiTestKit.visible(it) && plain(it.text) == s }
    /** Without the invisible marks that keep a Hebrew part in its place in an English sentence. */
    private fun plain(t: CharSequence) = t.replace(Regex("[\u200e\u200f\u202a-\u202e]"), "")
    private fun rtl(v: TextView) = v.layout.getParagraphDirection(0) == android.text.Layout.DIR_RIGHT_TO_LEFT
    private fun left(v: TextView) = IntArray(2).also(v::getLocationInWindow)[0] + v.layout.getLineLeft(0)

    @Test fun hebrewEntriesReadRightToLeftAndStartWhereTheOthersDo() {
        store.replaceAll(hebrew)
        val (a, t) = tab(Tab.DICTIONARY)
        for (w in listOf("קוברנטיס", "טייל סקייל", "הכתובת שלי", "רחוב הדוגמה 12, קומה 4, דלת שמאל")) assertTrue(w, rtl(text(a, w)))
        for (w in listOf("קוברנטיס", "טייל סקייל", "הכתובת שלי")) assertEquals(w, left(text(a, "Kubernetes")), left(text(a, w)), 2f)
        // In the English sentence, the Hebrew's own "!" stands at the Hebrew's end: left of its last letter.
        val mixed = text(a, "becomes ארומה!")
        assertFalse(rtl(mixed))
        val at = mixed.text.indexOf("!")
        assertTrue(mixed.layout.getPrimaryHorizontal(at) < mixed.layout.getPrimaryHorizontal(mixed.text.indexOf("א")))

        t.search.setText("סקיי")
        assertTrue(rtl(t.search))
        assertTrue("טייל סקייל" in texts(a)); assertFalse("קוברנטיס" in texts(a))
        t.search.setText("ארומה")
        assertTrue("found by what it becomes", "Aroma" in texts(a))
        t.search.setText("שלום")
        text(a, "Nothing matches “שלום”")
    }

    @Test fun hebrewIsTypedAndSavedAsItIs() {
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        val (text, say) = fields(a)
        text.setText("Tailscale"); say.setText("טייל סקייל"); idle()
        assertTrue(rtl(say)); assertFalse(rtl(text))
        a.saveButton!!.performClick()
        assertEquals(listOf(DictEntry("טייל סקייל", "Tailscale")), store.all())
        val edit = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, "טייל סקייל"))
        assertEquals("Tailscale" to "טייל סקייל", fields(edit).let { (t, s) -> t.text.toString() to s.text.toString() })
        fields(edit).second.setText("")
        fields(edit).first.setText("ארומה 2 Go"); idle()
        assertTrue(rtl(fields(edit).first))
        edit.saveButton!!.performClick()
        assertEquals(listOf(DictEntry("ארומה 2 Go")), store.all())
    }

    /** The sentence is English: its full stop ends it at the right, whatever word it starts with. */
    @Test fun aHebrewWordIsRefusedInAnEnglishSentence() {
        store.replaceAll(hebrew)
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        val refusal = "\"קוברנטיס\" is already in the dictionary."
        fun check() {
            idle()
            val e = text(a, refusal)
            assertFalse(rtl(e))
            assertEquals("the full stop is last", e.layout.getLineRight(e.lineCount - 1), e.layout.getSecondaryHorizontal(refusal.length), 1f)
            assertTrue(e.layout.getPrimaryHorizontal(refusal.length - 1) > e.layout.getPrimaryHorizontal(refusal.length - 5))
        }
        fields(a).first.setText("קוברנטיס"); check()
        fields(a).first.setText("Kubernetes"); fields(a).second.setText("קוברנטיס"); check()
    }

    private fun fullDictionary() {
        store.replaceAll(hebrew)
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L), Suggestion("רמת גן", "רמתגן", "pkg", 1L))) }
        teamServer(listOf(DictEntry("Quillon"), DictEntry("brixwell", "Brixwell")))
    }

    @Test fun nothingIsCutAtTheLargestFont() = Look.DARK_LARGEST.use {
        fullDictionary()
        val (a, _) = tab(Tab.DICTIONARY)
        UiTestKit.assertTouchTargets(a, "dictionary tab, largest")
        assertNothingCut(a.window.decorView, "12 Elm Road, 4th floor, ring twice", "רחוב הדוגמה 12, קומה 4, דלת שמאל")
        for (w in listOf(null, "my address")) {
            val e = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, w))
            UiTestKit.assertTouchTargets(e, "entry, largest")
            assertNothingCut(e.window.decorView)
            val (title, save) = walk(e.window.decorView).filterIsInstance<TextView>().first { it.isAccessibilityHeading } to e.saveButton!!
            assertTrue("the title ends before Save", IntArray(2).also(title::getLocationInWindow)[0] + title.width <= IntArray(2).also(save::getLocationInWindow)[0])
        }
    }

    /** Pictures: build/reports/screens/words/. */
    @Test fun draw() {
        for (look in Look.entries) look.use {
            fun page(a: android.app.Activity, name: String) { UiTestKit.bars(a); UiTestKit.drawPage(a, "words", "$name-${look.file}") }
            fullDictionary()
            val (a, t) = tab(Tab.DICTIONARY)
            page(a, "dictionary-full")
            t.search.setText("סקיי"); idle()
            page(a, "dictionary-search")
            page(launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, "טייל סקייל")), "entry-hebrew")
            page(launch(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "my address")), "entry-exact")
            page(launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null)).also { fields(it).first.setText("Kubernetes") }, "entry-taken")
            clear()
            page(tab(Tab.DICTIONARY).first, "dictionary-empty")
        }
    }
}
