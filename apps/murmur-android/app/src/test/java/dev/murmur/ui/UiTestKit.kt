package dev.murmur.ui

import android.app.Activity
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.EditText
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.MurmurApp
import org.junit.Assert.assertTrue
import org.robolectric.RuntimeEnvironment
import java.io.File

/** View-tree helpers shared by the Robolectric screen tests (MainUiTest, DictionaryUiTest, HistoryUiTest, ModelImportUiTest). */
internal object UiTestKit {
    fun walk(v: View, out: MutableList<View> = ArrayList()): List<View> {
        out += v
        if (v is ViewGroup) for (i in 0 until v.childCount) walk(v.getChildAt(i), out)
        return out
    }

    fun visible(v: View): Boolean {
        var c: View? = v
        while (c != null) { if (c.visibility != View.VISIBLE) return false; c = c.parent as? View }
        return true
    }

    /** Texts of every visible TextView (buttons included). */
    fun texts(a: Activity) = walk(a.window.decorView).filter { it is TextView && visible(it) }.map { (it as TextView).text.toString() }

    fun rowTitled(a: Activity, title: String): View =
        walk(a.window.decorView).first { v -> v.isClickable && v is ViewGroup && visible(v) && walk(v).any { it is TextView && it.text.toString() == title } }

    fun rowsTitled(a: Activity, title: String): List<View> =
        walk(a.window.decorView).filter { v -> v.isClickable && v is ViewGroup && visible(v) && walk(v).any { it is TextView && it.text.toString() == title } }

    /** Every one of [rows] is on the page: a text, or a name TalkBack reads. */
    fun assertShows(a: Activity, vararg rows: String) {
        val shown = texts(a) + walk(a.window.decorView).filter(::visible).mapNotNull { it.contentDescription?.toString() }
        for (r in rows) assertTrue("$r in $shown", r in shown)
    }

    /** The test machine has no engine library: what a screen says about that stays out of its picture. */
    fun hideEngineNotice(a: Activity) = walk(a.window.decorView)
        .filter { it is TextView && (it.accessibilityLiveRegion == View.ACCESSIBILITY_LIVE_REGION_POLITE || it.text.startsWith("Speech engine unavailable.")) }
        .forEach { it.visibility = View.GONE }

    private fun dp(a: Activity, v: Int) = (v * a.resources.displayMetrics.density).toInt()

    /** Get a model › Import a file › A file or A folder. */
    fun pickImport(a: Activity, folder: Boolean) {
        rowTitled(a, "Import a file").performClick(); idle()
        val d = org.robolectric.shadows.ShadowAlertDialog.getLatestAlertDialog()
        walk(d.window!!.decorView).first { v -> v.isClickable && v is ViewGroup && walk(v).any { it is TextView && it.text.toString() == if (folder) "A folder" else "A file" } }.performClick(); idle()
    }

    /** 48 dp minimum for every visible clickable view (selectable text is not a button). */
    fun assertTouchTargets(a: Activity, what: String) {
        for (v in walk(a.window.decorView).filter { it.isClickable && visible(it) && !(it is TextView && it.isTextSelectable && it !is EditText) }) {
            val h = maxOf(v.minimumHeight, v.height)
            assertTrue("$what ${v.javaClass.simpleName} ${(v as? TextView)?.text ?: v.contentDescription} h=$h", h >= dp(a, 48))
        }
    }

    /** Every string TalkBack could read from the tree: texts, descriptions, hints, node texts. */
    fun a11yStrings(a: Activity): List<String> = walk(a.window.decorView).flatMap { v ->
        val info: AccessibilityNodeInfo = v.createAccessibilityNodeInfo()
        listOfNotNull(info.text?.toString(), info.contentDescription?.toString(), (v as? TextView)?.hint?.toString())
    }

    /** Opens the top bar's ⋮ ([description]) and returns its items' titles; [pick] taps that one. */
    fun moreMenu(a: Activity, description: String, pick: String? = null): List<String> {
        walk(a.window.decorView).first { it.contentDescription == description }.performClick(); idle()
        val m = org.robolectric.shadows.ShadowPopupMenu.getLatestPopupMenu()
        val items = (0 until m.menu.size()).map { m.menu.getItem(it) }
        if (pick != null) org.robolectric.Shadows.shadowOf(m).onMenuItemClickListener.onMenuItemClick(items.first { it.title == pick })
        idle()
        return items.map { it.title.toString() }
    }

    private val START_UP_THREADS = setOf("murmur-team-dict", "murmur-shortcuts", "murmur-calls-arm")

    /**
     * Creates the app if the test has not used it yet, and waits for its start-up threads (the names in
     * [MurmurApp.onCreate]). Call it first in a test that reads or changes what they write: the launcher shortcuts,
     * the team dictionary or the queue of new call recordings. The shortcuts are empty after it: Robolectric keeps
     * every test's in one map without a lock, and a thread left over from an earlier test can have damaged it.
     */
    fun awaitStartUp() {
        RuntimeEnvironment.getApplication()
        for (t in Thread.getAllStackTraces().keys.filter { it.name in START_UP_THREADS }) {
            t.join(10_000)
            check(!t.isAlive) { "${t.name} is still running" }
        }
        org.robolectric.shadows.ShadowShortcutManager.reset()
    }

    /** A phone whose first-run setup is over (D239): Home opens nothing by itself. */
    fun pastFirstRun() { MurmurApp.of(RuntimeEnvironment.getApplication()).settings.firstRun = emptyList() }

    /** The shell on the Settings tab. */
    fun settingsTab(): MainActivity {
        pastFirstRun()
        val i = MainActivity.intent(org.robolectric.RuntimeEnvironment.getApplication(), dev.murmur.data.ShellPages.Tab.SETTINGS)
        return org.robolectric.Robolectric.buildActivity(MainActivity::class.java, i).setup().visible().get().also { idle() }
    }

    /** A phone's status bar and buttons, which Robolectric has none of: a [DevUi.screen] gets its margins with them. */
    fun bars(a: Activity) {
        val bars = android.view.WindowInsets.Builder().setInsets(android.view.WindowInsets.Type.systemBars(), android.graphics.Insets.of(0, dp(a, 24), 0, dp(a, 48))).build()
        a.findViewById<ViewGroup>(android.R.id.content).getChildAt(0).dispatchApplyWindowInsets(bars)
        idle()
    }

    fun idle() = org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()

    /** The three looks a screen is drawn in, on a small phone (360 dp wide). */
    enum class Look(private val night: String, private val font: Float) {
        LIGHT("notnight", 1f), DARK("night", 1f), DARK_LARGEST("night", 2f);

        /** Ends the picture's name: `home-dark-largest.png`. */
        val file = name.lowercase().replace('_', '-')

        /** Screens opened in [f] have this look. */
        fun <T> use(f: () -> T): T {
            RuntimeEnvironment.setQualifiers("w360dp-h640dp-$night-xxhdpi")
            RuntimeEnvironment.setFontScale(font)
            try { return f() } finally { RuntimeEnvironment.setFontScale(1f) }
        }
    }

    /** [v] as it is laid out, to build/reports/screens/[dir]/[name].png. */
    fun draw(v: View, dir: String, name: String) {
        check(v.width > 0 && v.height > 0) { "$name is not laid out: ${v.width} x ${v.height}" }
        val bmp = Bitmap.createBitmap(v.width, v.height, Bitmap.Config.ARGB_8888)
        v.draw(Canvas(bmp))
        save(bmp, dir, "$name.png")
    }

    /** The screen as [draw], with a page taller than the phone drawn to its end, as scrolling shows it. */
    fun drawPage(a: Activity, dir: String, name: String) {
        val v = a.window.decorView
        walk(v).filterIsInstance<ScrollView>().lastOrNull { it.isShown }?.let { s ->
            s.scrollTo(0, 0)
            val more = (s.getChildAt(0).height + s.paddingTop + s.paddingBottom - s.height).coerceAtLeast(0)
            v.measure(View.MeasureSpec.makeMeasureSpec(v.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.makeMeasureSpec(v.height + more, View.MeasureSpec.EXACTLY))
            v.layout(0, 0, v.measuredWidth, v.measuredHeight)
        }
        draw(v, dir, name)
    }

    private fun save(bmp: Bitmap, dir: String, file: String) =
        File("build/reports/screens/$dir").apply { mkdirs() }.resolve(file).outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }

    /** The whole scrolled page as a PNG under build/reports/screens/[dir] (the owner's screenshot). */
    fun shot(a: Activity, dir: String, name: String) = shot(a.window.decorView, dir, name)

    /** The same of a dialog's [decor]. */
    fun shot(decor: View, dir: String, name: String) {
        val scroll = walk(decor).filterIsInstance<ScrollView>().firstOrNull() ?: return
        val col = scroll.getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(scroll.width.coerceAtLeast(1080), View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        (scroll.background ?: decor.background)?.let { it.setBounds(0, 0, bmp.width, bmp.height); it.draw(c) }
        col.draw(c)
        save(bmp, dir, name)
    }
}
