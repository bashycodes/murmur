package dev.murmur.ui.settings

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import dev.murmur.R
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import dev.murmur.data.FunctionStatus
import dev.murmur.data.Plugins
import dev.murmur.data.Retention
import dev.murmur.data.RetryLogic
import dev.murmur.data.SettingsPages
import dev.murmur.data.SettingsPages.Page
import dev.murmur.ui.BackupRestore
import dev.murmur.ui.DevUi
import dev.murmur.ui.SettingsActivity
import kotlin.concurrent.thread

/** What leaves the phone, what is kept on it, and back up & restore (SAF: the user picks the file; no storage permission). */
internal class PrivacyPage(host: SettingsActivity, ui: DevUi) : SettingsPage(host, ui) {
    override val title = SettingsPages.TITLES.getValue(Page.PRIVACY)
    private lateinit var leaves: TextView
    private val restore = BackupRestore(host, REQ_IMPORT) { if (!host.isFinishing && !host.isDestroyed) host.recreate() }

    override fun build(col: LinearLayout): Unit = with(ui) {
        val s = app.settings.load()
        col.sectionLabel("What leaves this phone")
        leaves = col.note("")
        col.sectionLabel("KEEP DICTATIONS")
        lateinit var group: DevUi.ChoiceGroup<Retention>
        col.card {
            group = choiceRows(
                listOf(
                    DevUi.Choice(Retention.KEEP, "Keep", "Until you delete them in History"),
                    DevUi.Choice(Retention.DAY, "24 hours", "Older dictations are deleted"),
                    DevUi.Choice(Retention.NEVER, "Never save", "Nothing is written; saved history is deleted"),
                ),
                s.retention,
            ) { r ->
                val old = app.settings.load().retention
                if (!SettingsPages.deletesHistory(old, r)) host.applyNow { copy(retention = r) }
                else AlertDialog.Builder(host)
                    .setTitle(if (r == Retention.NEVER) "Delete all history?" else "Delete older history?")
                    .setMessage(if (r == Retention.NEVER) "Every saved dictation is deleted now, and new ones are not saved." else "Dictations older than 24 hours are deleted now.")
                    .setNegativeButton("Cancel") { _, _ -> group.select(old) }
                    .setOnCancelListener { group.select(old) }
                    .setPositiveButton("Delete") { _, _ -> host.applyNow { copy(retention = r) } }
                    .show()
            }
        }
        col.sectionLabel("KEEP RECORDINGS FOR RETRY")
        col.card {
            choiceRows(
                RetryLogic.KEEP_CHOICES.map { DevUi.Choice(it, RetryLogic.keepLabel(it)) },
                RetryLogic.KEEP_CHOICES.minByOrNull { kotlin.math.abs(it - s.retryAudioKeep) } ?: RetryLogic.DEFAULT_KEEP,
            ) { n -> host.applyNow { copy(retryAudioKeep = n) } }
        }
        col.note("Lets History transcribe recent dictations again.")
        col.sectionLabel("Back up & restore")
        col.card {
            navRow(R.drawable.ic_scr_share, "Export all data", "Notes, History, Dictionary, Insights and settings in one file", chevron = false) { export() }
            navRow(R.drawable.ic_scr_import, "Restore from a backup", "Replaces this app's data with a backup file", chevron = false) { restore.pick() }
        }
        col.note(Backup.SECRETS_NOTE)
        col.card { navRow(R.drawable.ic_lw_delete, DELETE_ALL, danger = true, chevron = false) { deleteAll() } }
    }

    override fun refresh() {
        val web = FunctionStatus.webPlugins(runCatching { Plugins.rows(app.settings.voiceActions).getOrNull() }.getOrNull().orEmpty())
        leaves.text = FunctionStatus.leaves(app.dev.load(), web)
    }

    private fun deleteAll() = ui.confirm("Delete all history?", "Every saved dictation is deleted from this phone.", "Delete all", onYes = {
        thread(name = "history-clear") { app.history.clear(); host.runOnUiThread { ui.announce("History cleared") } }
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
        Toast.makeText(host, "Exporting…", Toast.LENGTH_SHORT).show()
        val app = app
        app.backupRunning = true
        thread(name = "backup-export") {
            val r = runCatching {
                val json = BackupIo(app).export()
                host.contentResolver.openOutputStream(uri, "wt")!!.use { it.write(json.toByteArray(Charsets.UTF_8)) }
            }
            app.backupRunning = false
            host.runOnUiThread {
                Toast.makeText(host, r.fold({ "Backup saved. Your keys are not in it." }, { "Export failed: ${it.message}" }), Toast.LENGTH_LONG).show()
            }
        }
    }

    companion object {
        const val DELETE_ALL = "Delete all dictations"
        private const val REQ_EXPORT = 30
        private const val REQ_IMPORT = 31
    }
}
