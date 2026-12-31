package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.AppTheme
import dev.murmur.data.CloudPage
import dev.murmur.data.LanguageDefault
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages.Tab
import dev.murmur.ui.settings.AboutPage
import dev.murmur.ui.settings.AdvancedPage
import dev.murmur.ui.settings.AppGroupsPage
import dev.murmur.ui.settings.BubblePage
import dev.murmur.ui.settings.FunctionPageHost
import dev.murmur.ui.settings.HiddenAppsPage
import dev.murmur.ui.settings.HoldPage
import dev.murmur.ui.settings.LanguagePage
import dev.murmur.ui.settings.PrivacyPage
import dev.murmur.ui.settings.SettingsPage
import dev.murmur.ui.settings.StylePage
import dev.murmur.ui.settings.VoicePage
import kotlin.concurrent.thread

/**
 * The host of one settings page ([EXTRA_PAGE]; the pages are in `ui/settings`): a top bar (back, title, the
 * page's actions) over the page's scrolling column. The Settings tab opens them.
 * Save rule ([SettingsPages]): every change applies at once, then a short "Saved".
 */
class SettingsActivity : Activity() {
    private val app get() = MurmurApp.of(this)
    internal var page: SettingsPage? = null
        private set
    private var resumed = false
    private val main = Handler(Looper.getMainLooper())

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val p = SettingsPages.pageOf(intent.getStringExtra(EXTRA_PAGE))
        if (p == null) {
            startActivity(MainActivity.intent(this, Tab.SETTINGS))
            finish()
            return
        }
        page = create(p, DevUi(this))
        rebuild()
    }

    private fun create(p: Page, ui: DevUi): SettingsPage = when (p) {
        Page.LANGUAGE -> LanguagePage(this, ui)
        Page.STYLE -> StylePage(this, ui)
        Page.APP_STYLES -> AppGroupsPage(this, ui)
        Page.BUBBLE -> BubblePage(this, ui)
        Page.HOLD -> HoldPage(this, ui)
        Page.APPS -> HiddenAppsPage(this, ui)
        Page.PRIVACY -> PrivacyPage(this, ui)
        Page.ADVANCED -> AdvancedPage(this, ui)
        Page.ABOUT -> AboutPage(this, ui)
        Page.VOICE -> VoicePage(this, ui)
        Page.FUNCTIONS -> FunctionPageHost(this, ui)
    }

    /** Draws the page again from what is stored; the scroll position stays. */
    internal fun rebuild() {
        val page = page ?: return
        title = page.title
        val y = page.ui.currentScroll()?.scrollY ?: 0
        page.ui.screen(header = { with(page.ui) { topBar(page.title, DevUi.TopNav.BACK, ::back, page.actions()) } }) { page.build(this) }
        if (y > 0) page.ui.currentScroll()?.let { s -> s.post { s.scrollTo(0, y) } }
        if (resumed) page.refresh()
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        page?.refresh()
    }

    override fun onPause() {
        resumed = false
        page?.onPause()
        super.onPause()
    }

    override fun onDestroy() {
        main.removeCallbacks(showSaved)
        super.onDestroy()
    }

    /** The arrow and the system's back do the same. */
    private fun back() { if (page?.onBack() != true) finish() }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = back()

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        page?.onResult(requestCode, resultCode, data)
    }

    /** Writes the whole [Settings] from what is stored now with [f] applied, then its effects, then "Saved". */
    internal fun applyNow(f: Settings.() -> Settings) {
        if (!applySettings(this, f)) return
        page?.refresh()
        saved()
    }

    private var savedToast: Toast? = null
    private val showSaved = Runnable { savedToast?.cancel(); savedToast = Toast.makeText(this, SAVED, Toast.LENGTH_SHORT).also { it.show() } }

    /** One short "Saved" once a burst of changes (a slider drag) settles. */
    private fun saved() { main.removeCallbacks(showSaved); main.postDelayed(showSaved, SAVED_DELAY_MS) }

    /** How long a dictation waits for AI cleanup, on every engine: the cloud's own limits follow. */
    internal fun saveGiveUpAfter(ms: Long) {
        applyNow { copy(llmTimeoutMs = ms) }
        app.dev.saveCloud(cloud = CloudPage.withCleanupTimeouts(app.dev.load(), ms).cloud)
        app.engine.applyDevSettings(app.dev.load())
    }

    internal fun translateName(code: String) = TRANSLATE_INTO.firstOrNull { it.first == code }?.second ?: LanguageDefault.name(code)

    /** "Translate into" (D90), on the hold page's Translate row, AI cleanup's page and Functions › Translate; [done] redraws. */
    internal fun pickTranslateTo(done: () -> Unit) {
        val now = TRANSLATE_INTO.indexOfFirst { it.first == app.settings.load().translateTo }
        AlertDialog.Builder(this)
            .setTitle("Translate into")
            .setSingleChoiceItems(TRANSLATE_INTO.map { it.second }.toTypedArray(), now) { d, w ->
                applyNow { copy(translateTo = TRANSLATE_INTO[w].first) }
                d.dismiss()
                done()
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    companion object {
        const val EXTRA_PAGE = "page"
        const val SAVED = "Saved"
        private const val SAVED_DELAY_MS = 400L
        /** The Voice page's language (a [Settings.voiceLanguage] key). */
        const val EXTRA_LANG = "lang"
        internal val THEMES = listOf(
            DevUi.Choice(AppTheme.DARK, "Dark"),
            DevUi.Choice(AppTheme.LIGHT, "Light"),
            DevUi.Choice(AppTheme.SYSTEM, "System", "Follows the phone's dark theme setting"),
        )
        /** "Translate into" choices (D90): "" = the other keyboard language. */
        val TRANSLATE_INTO = listOf(
            "" to "Your other keyboard language", "en" to "English", "he" to "Hebrew", "ar" to "Arabic",
            "ru" to "Russian", "fr" to "French", "de" to "German", "es" to "Spanish",
        )

        fun intent(ctx: Context, p: Page): Intent = Intent(ctx, SettingsActivity::class.java).putExtra(EXTRA_PAGE, p.name)

        fun open(ctx: Context, p: Page) = ctx.startActivity(intent(ctx, p))

        /** Saves [n], with its effects on History and on open screens; the engine's are the caller's. */
        internal fun saveSettings(app: MurmurApp, n: Settings): SettingsPages.Effects {
            val old = app.settings.load()
            app.settings.save(n)
            val e = SettingsPages.effects(old, n)
            // Database work off the main thread (the engine reload is non-blocking).
            if (e.purgeHistory) thread(name = "history-purge") { runCatching { app.history.purge(n.retention) } }
            if (e.pruneRecordings) thread(name = "history-recordings") { runCatching { app.history.pruneAudio(n.retryAudioKeep) } }
            if (n.theme != old.theme) ThemeMode.apply(app, n.theme)
            return e
        }

        /** Writes the whole [Settings] from what is stored now with [f] applied, then its effects; false if nothing changed. */
        internal fun applySettings(a: Activity, f: Settings.() -> Settings): Boolean {
            val app = MurmurApp.of(a)
            val old = app.settings.load()
            val n = old.f()
            if (n == old) return false
            if (saveSettings(app, n).reloadEngine) app.engine.reload()
            // Hebrew with a Hebrew model installed loads that model instead (one model in RAM).
            else if (n.language != old.language) app.engine.ensureLanguage()
            if (n.llmEnabled && !old.llmEnabled && app.settings.llmModelPath == null) {
                Toast.makeText(a, "AI cleanup needs a GGUF model: import one first.", Toast.LENGTH_LONG).show()
            }
            return true
        }
    }
}
