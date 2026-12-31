package dev.murmur.ui.settings

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.widget.LinearLayout
import android.widget.Toast
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import dev.murmur.data.FunctionStatus
import dev.murmur.data.ModelPages
import dev.murmur.data.Plugins
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.Settings
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.data.ShellPages
import dev.murmur.ui.BackupRestore
import dev.murmur.ui.DevUi
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.MainActivity
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.TypeScale
import kotlin.concurrent.thread

/** What leaves the phone, what is kept on it, and back up & restore (SAF: the user picks the file; no storage permission). */
internal class PrivacyPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.PRIVACY)
    private lateinit var leaves: LinearLayout
    private lateinit var kept: LinearLayout
    /** What [leaves] and [kept] are drawn from: drawn again only when that changed, so TalkBack keeps its place. */
    private var said: Any? = null
    private var drawn: Any? = null
    /** The kept recordings' size, once it is read. */
    private var bytes = 0L
    private val restore = BackupRestore(host, REQ_IMPORT) { if (!host.isFinishing && !host.isDestroyed) host.recreate() }

    override fun build(col: LinearLayout): Unit = with(ui) {
        col.sectionLabel("WHAT LEAVES THIS PHONE")
        leaves = col.card { }
        drawn = null; said = null
        kept = col.item { }
        col.card {
            navRow(null, BACK_UP) { export() }
            navRow(null, RESTORE) { restore.pick() }
        }
        col.note(Backup.SECRETS_NOTE)
        col.card { navRow(null, DELETE_ALL, danger = true, chevron = false) { deleteAll() } }
        update()
    }

    override fun refresh() { update(); measure() }

    private fun update() = with(ui) {
        val s = app.settings.load()
        val web = FunctionStatus.webPlugins(runCatching { Plugins.rows(app.settings.voiceActions).getOrNull() }.getOrNull().orEmpty())
        val lines = FunctionStatus.leaves(app.dev.load(), web)
        if (lines != said) {
            said = lines
            leaves.removeAllViews()
            for (l in lines) leaves.line(l)
        }
        // Nothing is kept without the dictations themselves, whatever the stored number says.
        val keep = if (s.retention.stores) RetryLogic.keepOf(s.retryAudioKeep) else 0
        val size = if (bytes >= 1_000_000) ModelPages.size(bytes) else ""
        val now = listOf(s.retention, keep, size)
        if (now == drawn) return@with
        drawn = now
        kept.removeAllViews()
        kept.card {
            valueLine(this, KEEP_DICTATIONS, RETENTIONS.first { it.value == s.retention }.title) { pickRetention() }
            valueLine(this, KEEP_RECORDINGS, keepName(keep), size, onClick = if (s.retention.stores) ({ pickKeep() }) else null)
        }
    }

    /** What a job or the plugins send opens where that is chosen. */
    private fun LinearLayout.line(l: FunctionStatus.Leaves) = with(ui) {
        val open = l.job?.let { FunctionsPage.intent(host, it) } ?: if (l.plugins) MainActivity.intent(host, ShellPages.Tab.PLUGINS) else null
        if (open != null) navRow(null, l.text) { host.startActivity(open) }.title.textSize = TypeScale.SUB
        else addView(tv(l.text, TypeScale.SUB, p.text).apply { setPadding(dp(20), dp(14), dp(20), dp(14)) })
    }

    private fun keepName(n: Int) = if (n == 0) "Off" else "Newest $n"

    /** Off the main thread: up to 200 files. */
    private fun measure() {
        thread(name = "recordings-size") {
            val n = java.io.File(app.filesDir, "retry_audio").listFiles().orEmpty().sumOf { it.length() }
            host.runOnUiThread { if (!host.isDestroyed && n != bytes) { bytes = n; update() } }
        }
    }

    /** Saves, and reads the size again once what this deletes is gone. */
    private fun change(f: Settings.() -> Settings) {
        host.applyNow(f)
        kept.postDelayed(::measure, AFTER_DELETE_MS)
    }

    /** The copies that no question here deletes; [text] false = the question is about recordings only. */
    private fun debugStays(text: Boolean = true): String {
        val log = text && (app.dev.debugLog || app.debugFile.file.length() > 0)
        val audio = app.debugAudioKept()
        return when {
            log && audio -> " The debug log and debug audio stay; clear them in About Murmur."
            log -> " The debug log stays; clear it in About Murmur."
            audio -> " The debug audio stays; clear it in About Murmur."
            else -> ""
        }
    }

    private fun pickRetention() = app.settings.load().retention.let { old ->
        ui.choose(KEEP_DICTATIONS, RETENTIONS, old) { r ->
            val save = { change { copy(retention = r) } }
            val new = if (app.dev.debugLog || app.dev.keepDebugAudio) "" else ", and new ones are not saved"
            when {
                !SettingsPages.deletesHistory(old, r) -> save()
                r == Retention.NEVER -> ui.confirm("Delete all dictations?", "Every dictation and its recording is deleted now$new. $OTHERS_STAY${debugStays()}", "Delete", onYes = save)
                else -> ui.confirm("Delete older dictations?", "Dictations older than 24 hours are deleted now, with their recordings.${debugStays()}", "Delete", onYes = save)
            }
        }
    }

    private fun pickKeep() = RetryLogic.keepOf(app.settings.load().retryAudioKeep).let { old ->
        ui.choose(KEEP_RECORDINGS, (listOf(0, 20, 100) + old).distinct().sorted().map { DevUi.Choice(it, keepName(it)) }, old) { n ->
            val save = { change { copy(retryAudioKeep = n) } }
            val new = if (app.dev.keepDebugAudio) "" else " New recordings aren't kept either."
            when {
                n > old -> save()
                n == 0 -> ui.confirm("Delete the kept recordings?", "Your dictations stay.$new${debugStays(text = false)}", "Delete", onYes = save)
                else -> ui.confirm("Delete older recordings?", "Only the newest $n are kept.${debugStays(text = false)}", "Delete", onYes = save)
            }
        }
    }

    private fun deleteAll() = ui.confirm("Delete all dictations?", "Every saved dictation and its recording is deleted from this phone. $OTHERS_STAY${debugStays()}", "Delete all", onYes = {
        thread(name = "history-clear") {
            app.history.clear()
            host.runOnUiThread { ui.announce("All dictations deleted"); measure() }
        }
    })

    @Suppress("DEPRECATION")
    private fun export() = host.startActivityForResult(
        Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("application/json")
            .putExtra(Intent.EXTRA_TITLE, Backup.fileName(java.time.LocalDate.now())),
        REQ_EXPORT,
    )

    override fun onResult(req: Int, result: Int, data: Intent?) {
        val uri = data?.data ?: return
        if (result != Activity.RESULT_OK) return
        when (req) {
            REQ_EXPORT -> write(uri)
            REQ_IMPORT -> restore.picked(uri)
        }
    }

    private fun write(uri: Uri) {
        Toast.makeText(host, "Backing up…", Toast.LENGTH_SHORT).show()
        val app = app
        app.backupRunning = true
        thread(name = "backup-export") {
            val r = runCatching {
                val json = BackupIo(app).export()
                host.contentResolver.openOutputStream(uri, "wt")!!.use { it.write(json.toByteArray(Charsets.UTF_8)) }
            }
            app.backupRunning = false
            host.runOnUiThread {
                Toast.makeText(host, r.fold({ "Backup saved. Your keys are not in it." }, { "Backup failed: ${it.message}" }), Toast.LENGTH_LONG).show()
            }
        }
    }

    companion object {
        const val KEEP_DICTATIONS = "Keep dictations"
        const val KEEP_RECORDINGS = "Keep recordings"
        const val BACK_UP = "Back up"
        const val RESTORE = "Restore"
        const val DELETE_ALL = "Delete all dictations"
        private const val OTHERS_STAY = "Notes and call transcripts stay."
        private val RETENTIONS = listOf(
            DevUi.Choice(Retention.KEEP, "Everything"), DevUi.Choice(Retention.DAY, "24 hours"), DevUi.Choice(Retention.NEVER, "Nothing"),
        )
        private const val AFTER_DELETE_MS = 1_000L
        private const val REQ_EXPORT = 30
        private const val REQ_IMPORT = 31
    }
}
