package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.view.View
import android.widget.EditText
import android.widget.Switch
import android.widget.TextView
import dev.murmur.EngineHolder
import dev.murmur.TestMurmurApp
import dev.murmur.core.CleanupLevel
import dev.murmur.core.FakeMurmurCore
import dev.murmur.core.LearnCandidate
import dev.murmur.core.MurmurCore
import dev.murmur.data.AppStyles
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.PluginRow
import dev.murmur.data.Plugins
import dev.murmur.data.ServerAddress
import dev.murmur.data.ShellPages.Tab
import dev.murmur.service.MurmurService
import dev.murmur.ui.UiTestKit.visible
import dev.murmur.ui.UiTestKit.walk
import kotlinx.coroutines.flow.MutableStateFlow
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
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.io.File

/**
 * What people do most, from Home on a phone in use, in as few taps as this. Typing and Android's own
 * dialogs are not counted.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp")
class TapTableTest {
    private val phone = UxPhone()
    private val app get() = phone.app
    private val plugins get() = Plugins.native as FakePluginsNative
    private val open = ArrayList<ActivityController<out Activity>>()
    private val on: Activity get() = open.last().get()
    private var taps = 0

    @Before fun setUp() = phone.setUp()

    @After fun tearDown() {
        open.asReversed().forEach { it.pause().stop().destroy() }
        serviceRuns(false)
        phone.tearDown()
    }

    // ---- a finger ----

    private fun home() = go(MainActivity.intent(RuntimeEnvironment.getApplication(), Tab.HOME))

    @Suppress("UNCHECKED_CAST")
    private fun go(i: android.content.Intent) {
        if (open.isNotEmpty()) open.last().pause()
        open += Robolectric.buildActivity(Class.forName(i.component!!.className) as Class<out Activity>, i).setup().visible()
        phone.settle()
    }

    private fun root(): View = ShadowDialog.getLatestDialog()?.takeIf { it.isShowing }?.window?.decorView ?: on.window.decorView

    /** Taps what is named [name]: a row by its title, an icon by what TalkBack calls it. The page it opens is the next one. */
    private fun tap(name: String) = tap(name) { v ->
        v.contentDescription?.toString() == name || v !is EditText && walk(v).any { it is TextView && visible(it) && it.text.toString() == name }
    }

    private fun tap(what: String, match: (View) -> Boolean) {
        val all = walk(root()).filter { it.isClickable && it.isEnabled && visible(it) }
        val fit = all.filter(match)
        // The innermost: a card holds buttons of its own.
        val v = checkNotNull(fit.firstOrNull { v -> walk(v).none { it !== v && it in fit } }) { "$what isn't in ${walk(root()).filter(::visible).mapNotNull { (it as? TextView)?.text ?: it.contentDescription }}" }
        taps++
        v.performClick()
        phone.settle()
        val next = shadowOf(on).nextStartedActivity
        if (next?.component?.className?.startsWith("dev.murmur.") == true) go(next)
    }

    private fun field(label: String): EditText =
        root().findViewById(walk(root()).first { it is TextView && it.text.toString() == label && it.labelFor != View.NO_ID }.labelFor)

    /** Taps a text field and types [text] over what it holds. */
    private fun type(label: String, text: String) {
        val f = field(label)
        taps++
        assertTrue("$label takes the focus", f.requestFocus())
        f.setText(text)
        phone.settle()
    }

    private fun newest(): HistoryRow = app.history.recent().first()

    private fun serviceRuns(on: Boolean) = MurmurService::class.java.getDeclaredField("running").run { isAccessible = true; setBoolean(null, on) }

    private fun serverUnreachable() {
        val set = Functions.set(app.dev.load(), app.settings.load(), app.functionsSetup(), Fn.SPEECH, Engine.SERVER, confirmed = true, nowMs = 1) as Functions.Outcome.Done
        app.dev.save(set.change.dev); app.settings.save(set.change.settings)
        val why = "Speech to text is set to the Murmur server, which can't be reached."
        app.failures.after(app.dev.load(), HistoryRow(0, 1, null, "ERROR", "", "", false, 900, fallbackReason = why, route = "remote"), hebrew = false, nowMs = 1)
    }

    // ---- the table ----

    @Test fun theServerIsUnreachable() {
        serverUnreachable()
        home(); tap("Use this phone")
        assertEquals(Engine.DEVICE, Functions.engine(app.dev.load(), Fn.SPEECH))
        assertEquals(1, taps)
    }

    @Test fun anotherLanguage() {
        home(); tap("Settings"); tap("Language"); tap("German")
        assertEquals("de", app.settings.load().language)
        assertEquals(3, taps)
    }

    @Test fun editAPlugin() {
        home(); tap("Plugins"); tap("the row, not its switch") { v -> v !is Switch && walk(v).any { it is TextView && it.text.toString() == "Example plugin 1" } }; type("Name", "Example renamed"); tap("Save")
        assertTrue("${plugins.edits}", plugins.edits.last().toString().contains("Example renamed"))
        assertEquals(4, taps)
    }

    @Test fun theStyleOfOneApp() {
        home(); tap(HomeTab.OPEN); tap("Style in Mail")
        val group = AppStyles.GROUPS.first { it.first != AppStyles.groupOf("com.example.mail", app.settings.load().appBuckets) }
        tap(group.second)
        assertEquals(group.first, AppStyles.groupOf("com.example.mail", app.settings.load().appBuckets))
        assertEquals(3, taps)
    }

    @Suppress("UNCHECKED_CAST")
    @Test fun correctATextSoThatItLearns() {
        val core = object : MurmurCore by FakeMurmurCore() {
            override fun learnEdit(pasted: String, edited: String) = listOf(LearnCandidate("thursday", "Thorsday", looksLikeName = true))
        }
        val state = EngineHolder::class.java.getDeclaredField("_state").run { isAccessible = true; get(app.engine) as MutableStateFlow<EngineHolder.State> }
        state.value = EngineHolder.State.Ready(core, "test")
        home(); tap(HomeTab.OPEN); tap(newest().finalText)
        walk(root()).filterIsInstance<EditText>().first(::visible).setText("Let's move the workshop to Thorsday at ten.")
        tap("Save"); tap("Add")
        assertTrue(app.dictionary.all().any { "Thorsday" in listOf(it.word, it.replacement) })
        assertEquals(4, taps)
    }

    @Test fun addAWord() {
        home(); tap("Dictionary"); tap("Add")
        // The first field has the focus already.
        walk(root()).filterIsInstance<EditText>().single { it.isFocused }.setText("Brindlewood")
        tap("Save")
        assertTrue(app.dictionary.all().any { it.word == "Brindlewood" })
        assertEquals(3, taps)
    }

    @Test fun theServersAddressChanged() {
        serverUnreachable()
        home(); tap(HomeNotices.NO_SERVER); type("Server address", "murmur.example.org")
        assertEquals("murmur.example.org", ServerAddress.parse(field("Server address").text.toString(), ServerAddress.Parts("", "")).host)
        assertEquals(2, taps)
    }

    @Test fun itRewritesTooMuch() {
        home(); tap("Settings"); tap("AI cleanup"); tap("Light")
        assertEquals(CleanupLevel.LIGHT, app.settings.load().cleanup)
        assertEquals(3, taps)
    }

    @Test fun createAPlugin() {
        home(); tap("Plugins"); tap(PluginsActivity.NEW); tap("Calendar event")
        assertEquals("${plugins.edits}", 1, plugins.edits.size)
        assertEquals(3, taps)
    }

    @Test fun deleteAModel() {
        home(); tap("Settings"); tap("Speech to text"); tap("This phone settings")
        val dir = File(app.settings.parakeetPath!!)
        tap("the model's bin") { it.contentDescription?.startsWith("Delete Parakeet") == true }
        tap("Delete")
        assertFalse(dir.exists())
        assertEquals(5, taps)
    }

    @Test fun anotherSpeechModel() {
        val other = File(app.engine.modelsDir(), "ggml-small-q5_1.bin").apply { parentFile!!.mkdirs(); writeText("x") }
        home(); tap("Settings"); tap("Speech to text"); tap("This phone settings")
        tap("the other model") { v -> walk(v).any { it is TextView && it.text.contains("small", ignoreCase = true) } }
        assertEquals(other.path, app.settings.modelPath)
        assertEquals(4, taps)
    }

    @Test fun turnAPluginOn() {
        home(); tap("Plugins"); tap("Example plugin 10")
        assertEquals(PluginRow("va_p10", "", true, "").id, plugins.edits.last().getString("id"))
        assertTrue("${plugins.edits}", plugins.edits.last().getBoolean("enabled"))
        assertEquals(2, taps)
    }

    @Test fun whatLeavesThePhone() {
        home(); tap("Settings"); tap("Privacy & backup")
        assertTrue(UiTestKit.texts(on).any { it.startsWith("Sent to OpenRouter: AI cleanup") })
        assertEquals(2, taps)
    }

    @Test fun retryAFailedDictation() {
        serviceRuns(true)
        val failed = app.history.recent().first { it.status == "ERROR" }
        home(); tap("the failed card") { it.tag.let { r -> r is HistoryRow && r.id == failed.id } }
        val asked = shadowOf(on).nextStartedService
        assertEquals(MurmurService.ACTION_RETRY, asked.action)
        assertEquals(failed.id, asked.getLongExtra(MurmurService.EXTRA_HISTORY_ID, 0))
        assertEquals(1, taps)
    }

    @Test fun dictateANote() {
        home(); tap("Notes"); tap(NotesActivity.NEW_NOTE)
        assertTrue("$on", on is NoteEditorActivity)
        assertEquals(2, taps)
    }
}
