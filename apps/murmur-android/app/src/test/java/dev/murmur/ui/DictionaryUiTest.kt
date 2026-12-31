package dev.murmur.ui

import android.content.DialogInterface
import android.content.Intent
import android.view.View
import android.widget.EditText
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
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import dev.murmur.ui.tabs.DictionaryTab
import dev.murmur.ui.tabs.EntryTab
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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

/**
 * The Dictionary tab (search, rows, FAB, delete, suggestions, import / export) and the
 * add / edit page (top-bar Save / Delete, inline errors, Discard prompt).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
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

    private fun tab(t: Tab): Pair<MainActivity, EntryTab> {
        val a = Robolectric.buildActivity(MainActivity::class.java).setup().visible().get()
        idle()
        a.frame.navView(t).performClick(); idle()
        assertEquals(t, a.current)
        return a to a.tab(t) as EntryTab
    }

    private fun byDescription(a: android.app.Activity, d: String): View = walk(a.window.decorView).first { it.contentDescription?.toString() == d && UiTestKit.visible(it) }

    // ---- tabs ----

    @Test fun dictionaryTabIsEmbeddedWithSearchRowsAndFab() {
        store.replaceAll(listOf(DictEntry("jason", "JSON", false), DictEntry("Wolt", null, false), DictEntry("sig", "Best", true)))
        val (a, t) = tab(Tab.DICTIONARY)
        assertTrue(a.frame.navView(Tab.DICTIONARY).isSelected)
        val tx = texts(a)
        assertTrue(tx.toString(), "jason →" in tx && "JSON" in tx && "Wolt" in tx)
        assertTrue("snippets come after the words", tx.indexOf("Snippets") in tx.indexOf("Wolt")..tx.indexOf("sig"))
        assertFalse("no learned marker", tx.any { "✨" in it })
        assertEquals("Search dictionary", t.search.contentDescription)
        assertEquals("Search", t.search.hint)
        assertEquals("Add a word", t.fab.contentDescription)
        // The FAB floats at the bottom right of the tab host, i.e. above the bottom nav.
        val lp = t.fab.layoutParams as android.widget.FrameLayout.LayoutParams
        assertEquals(android.view.Gravity.END or android.view.Gravity.BOTTOM, lp.gravity)
        assertTrue(generateSequence(t.fab.parent as View?) { it.parent as? View }.any { it === a.frame.host })
        // One TalkBack stop per row: "heard, replaced with word".
        byDescription(a, "jason, replaced with JSON")
        UiTestKit.assertTouchTargets(a, "dictionary tab")
        t.fab.performClick()
        val i = shadowOf(a).nextStartedActivity
        assertEquals(DictionaryActivity::class.java.name, i.component?.className)
        assertEquals(Kind.WORDS.name, i.getStringExtra(DictionaryActivity.EXTRA_KIND))
        assertFalse(i.hasExtra(DictionaryActivity.EXTRA_WORD))
    }

    @Test fun searchFiltersByWordOrReplacementAndShowsNoMatch() {
        store.replaceAll(listOf(DictEntry("jason", "JSON", false), DictEntry("Wolt", null, false)))
        val (a, t) = tab(Tab.DICTIONARY)
        t.search.setText("json")
        assertTrue("JSON" in texts(a)); assertFalse("Wolt" in texts(a))
        t.search.setText("zzz")
        assertTrue("Nothing matches “zzz”" in texts(a))
        t.search.setText("")
        assertTrue("Wolt" in texts(a))
    }

    @Test fun emptyDictionaryShowsItsEmptyState() {
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue("No words yet" in texts(a))
        assertFalse("Snippets" in texts(a))
        store.replaceAll(listOf(DictEntry("sig", "Best", true)))
        assertFalse("a snippet alone is not empty", "No words yet" in texts(tab(Tab.DICTIONARY).first))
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
        assertTrue("No words yet" in texts(a))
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

    @Test fun suggestionsShowAboveTheWordsAndAddAddsTheWord() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L))) }
        val (a, _) = tab(Tab.DICTIONARY)
        assertTrue(texts(a).toString(), "Suggestions" in texts(a) && "Hetzner" in texts(a))
        UiTestKit.assertTouchTargets(a, "suggestions")
        assertFalse("One suggestion has no Dismiss all", "Dismiss all" in texts(a))
        byDescription(a, "Add Hetzner").performClick(); idle()
        assertEquals(listOf(DictEntry("Hetzner")), store.all())
        assertFalse("Suggestions" in texts(a))
    }

    @Test fun theWordsHeadingNeedsWordsUnderIt() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L))) }
        store.replaceAll(listOf(DictEntry("Wolt", null, false), DictEntry("my sign-off", "Thanks, Alex", true)))
        val (a, t) = tab(Tab.DICTIONARY)
        assertTrue("Words" in texts(a) && "Snippets" in texts(a))
        t.search.setText("sign-off"); idle()
        assertTrue("my sign-off" in texts(a))
        assertFalse(texts(a).toString(), "Words" in texts(a))
    }

    @Test fun dismissAllClearsEverySuggestion() {
        app.suggestions.update { Suggestions(listOf(Suggestion("Hetzner", "hetsner", "pkg", 1L), Suggestion("Quillon", "quill on", "pkg", 1L))) }
        val before = app.suggestions.load()
        val (a, _) = tab(Tab.DICTIONARY)
        byDescription(a, "Dismiss Quillon")
        UiTestKit.assertTouchTargets(a, "suggestions with Dismiss all")
        val button = { label: String -> walk(a.window.decorView).first { it is android.widget.Button && it.text.toString() == label } }
        button("Dismiss all").performClick(); idle()
        assertFalse("Suggestions" in texts(a))
        assertEquals(listOf("hetzner", "quillon"), app.suggestions.load().dismissed)
        assertTrue(store.all().isEmpty())
        // Undo restores both lists.
        UiTestKit.assertTouchTargets(a, "dismiss all undo")
        button("Undo").performClick(); idle()
        assertEquals(before, app.suggestions.load())
        assertTrue("Hetzner" in texts(a) && DictionaryTab.DISMISSED !in texts(a))
        // Without Undo, the offer ends after 6 s.
        button("Dismiss all").performClick(); idle()
        assertTrue(DictionaryTab.DISMISSED in texts(a))
        org.robolectric.shadows.ShadowLooper.idleMainLooper(DictionaryTab.UNDO_MS + 1, java.util.concurrent.TimeUnit.MILLISECONDS)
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

    @Test fun editPageHasBackTitleAndSaveInTheTopBar() {
        store.replaceAll(listOf(DictEntry("tailscail", "Tailscale", false)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, null))
        assertEquals("Add word", a.title.toString())
        assertTrue("Add word" in texts(a))
        byDescription(a, "Back")
        val save = a.saveButton!!
        assertEquals("Save word", save.contentDescription)
        assertFalse("pristine", save.isEnabled)
        assertTrue("no Delete on a new entry", walk(a.window.decorView).none { it.contentDescription == "Delete word" })
        assertFalse("no error on a pristine form", texts(a).contains("Enter a word or trigger phrase."))
        val (word, repl) = walk(a.window.decorView).filterIsInstance<EditText>().let { it[0] to it[1] }
        word.setText("Tailscail")
        assertFalse(save.isEnabled)
        assertTrue(texts(a).toString(), "\"Tailscail\" is already in the dictionary." in texts(a))
        word.setText("Kubernetes")
        assertTrue(save.isEnabled)
        repl.setText("")
        save.performClick()
        assertEquals(DictEntry("Kubernetes", null, false), store.all().last())
        assertTrue(a.isFinishing)
    }

    @Test fun snippetSwitchNeedsAnExpansionAndBackOnADirtyFormAsks() {
        store.replaceAll(listOf(DictEntry("kubectl", null, false)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, "kubectl"))
        assertEquals("Edit word", a.title.toString())
        val toggle = rowTitled(a, "Snippet")
        assertEquals(android.widget.Switch::class.java.name, toggle.createAccessibilityNodeInfo().className)
        toggle.performClick()
        assertTrue("Expands to" in texts(a))
        assertTrue("Edit snippet" in texts(a))
        assertTrue("A snippet needs the text it expands to." in texts(a))
        assertFalse(a.saveButton!!.isEnabled)
        byDescription(a, "Back").performClick()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        assertNotNull(d); assertTrue(d.isShowing)
        assertFalse(a.isFinishing)
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick(); idle()
        assertTrue(a.isFinishing)
        assertEquals(listOf(DictEntry("kubectl", null, false)), store.all())
    }

    @Test fun backOnACleanFormLeaves() {
        store.replaceAll(listOf(DictEntry("kubectl", null, false)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.WORDS, "kubectl"))
        byDescription(a, "Back").performClick()
        assertTrue(a.isFinishing)
    }

    @Test fun topBarDeleteAsksAndTouchTargets() {
        store.replaceAll(listOf(DictEntry("sig", "Best,\nAlex", true)))
        val a = launch(DictionaryActivity.editIntent(ctx, Kind.SNIPPETS, "sig"))
        UiTestKit.assertTouchTargets(a, "edit")
        byDescription(a, "Delete snippet").performClick()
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
        assertTrue(tx.toString(), DictionaryTab.TEAM_LABEL in tx && DictionaryTab.TEAM_NOTE in tx)
        assertTrue(tx.toString(), "Quillon" in tx && "brixwell →" in tx && "Brixwell" in tx)
        // Read-only: no tap target, no Delete action, nothing in the personal store.
        val row = byDescription(a, "brixwell, replaced with Brixwell")
        assertFalse(row.isClickable)
        assertTrue(row.createAccessibilityNodeInfo().actionList.none { it.label == "Delete" })
        assertEquals(1, store.all().size)
        // Search covers the team words too.
        t.search.setText("quil")
        assertTrue("Quillon" in texts(a)); assertFalse("Brixwell" in texts(a))
        UiTestKit.assertTouchTargets(a, "dictionary tab with team words")
    }

    @Test fun aRefreshWhileTheTabShowsRedraws() {
        val (a, _) = tab(Tab.DICTIONARY)
        assertFalse(DictionaryTab.TEAM_LABEL in texts(a))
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
        assertFalse(tx.toString(), DictionaryTab.TEAM_LABEL in tx || "Quillon" in tx)
        assertTrue(tx.toString(), tx.none { it.contains("saved copy", ignoreCase = true) })
        assertEquals(emptyList<DictEntry>(), app.dictationDictionary())
    }

    @Test fun noServerNoTeamSection() {
        teamServer(listOf(DictEntry("Quillon")))
        TeamDictionary.factory = { null }
        app.team.refreshNow()
        val (a, _) = tab(Tab.DICTIONARY)
        assertFalse(DictionaryTab.TEAM_LABEL in texts(a))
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
}
