package dev.murmur.ui

import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.data.Backup
import dev.murmur.data.BackupIo
import kotlin.concurrent.thread

/**
 * Restores a backup, for Settings and the first-run setup (D239): the person picks the file ([pick]; [a]
 * gives its answer to [picked]) and confirms what is in it. [done] runs after a restore, on the main
 * thread, also when [a] is gone by then.
 */
internal class BackupRestore(private val a: Activity, private val request: Int, private val done: () -> Unit) {
    private val app get() = MurmurApp.of(a)
    private fun alive() = !a.isFinishing && !a.isDestroyed

    @Suppress("DEPRECATION")
    fun pick() {
        runCatching { a.startActivityForResult(Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*"), request) }
            .onFailure { Toast.makeText(a, "No app to pick a file with", Toast.LENGTH_SHORT).show() }
    }

    /** Parse and check the whole file first; nothing is written until the user confirms. */
    fun picked(uri: Uri) {
        thread(name = "backup-read") {
            val parsed = runCatching {
                a.contentResolver.openInputStream(uri)!!.use { input ->
                    val bytes = input.readNBytes(Backup.MAX_BYTES + 1)
                    if (bytes.size > Backup.MAX_BYTES) Backup.Parsed.Rejected("This file is too large to be a Murmur backup.")
                    else Backup.decode(bytes.toString(Charsets.UTF_8))
                }
            }.getOrElse { Backup.Parsed.Rejected("Couldn't read the file: ${it.message}") }
            a.runOnUiThread { if (alive()) confirm(parsed) }
        }
    }

    private fun confirm(p: Backup.Parsed) {
        when (p) {
            is Backup.Parsed.Rejected -> AlertDialog.Builder(a)
                .setTitle("Can't restore this file")
                .setMessage(p.reason + "\n\nNothing was changed.")
                .setPositiveButton("OK", null)
                .show()
            is Backup.Parsed.Ok -> AlertDialog.Builder(a)
                .setTitle("Replace your data with this backup?")
                .setMessage(
                    Backup.summary(p.meta, p.data).joinToString("\n") + "\n\nThis replaces your data and can't be undone. " +
                        // They belong to the dictations that go.
                        (if (p.data.history != null && app.history.audio.ids().isNotEmpty()) "Kept recordings are deleted. " else "") + Backup.SECRETS_NOTE,
                )
                .setNegativeButton("Cancel", null)
                .setPositiveButton("Replace") { _, _ -> restore(p.data) }
                .show()
        }
    }

    private fun restore(d: Backup.Data) {
        Toast.makeText(a, "Restoring…", Toast.LENGTH_SHORT).show()
        app.backupRunning = true
        thread(name = "backup-restore") {
            val r = runCatching { BackupIo(app).run { restore(d); allMissingKeys() } }
            app.backupRunning = false
            a.runOnUiThread {
                if (r.isSuccess) {
                    Toast.makeText(a, Backup.restored(r.getOrThrow()), Toast.LENGTH_LONG).show()
                    // The backup's theme (or the kept System of an older one) applies now, not at the next start.
                    ThemeMode.apply(a, app.settings.load().theme)
                    done()
                } else if (alive()) {
                    AlertDialog.Builder(a)
                        .setTitle("Restore failed")
                        .setMessage("${r.exceptionOrNull()?.message}\n\nPart of your data may already be restored. The backup file is unchanged: restore it again to finish.")
                        .setPositiveButton("OK", null)
                        .show()
                }
            }
        }
    }
}
