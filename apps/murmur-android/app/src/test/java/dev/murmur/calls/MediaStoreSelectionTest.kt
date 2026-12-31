package dev.murmur.calls

import android.database.sqlite.SQLiteDatabase
import dev.murmur.TestMurmurApp
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** D196: the scan's media-index filter, run by SQLite against synthetic rows. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class MediaStoreSelectionTest {
    @Test fun finishedOrLongUnchangedRecordingsOnly() {
        val now = 1_800_000_000_000L
        val nowS = now / 1000
        val db = SQLiteDatabase.create(null)
        db.use {
            it.execSQL("CREATE TABLE audio (_id INTEGER, relative_path TEXT, generation_added INTEGER, _size INTEGER, duration INTEGER, date_modified INTEGER)")
            fun row(id: Int, path: String, gen: Int, size: Int, duration: Int?, modified: Long) =
                it.execSQL("INSERT INTO audio VALUES (?, ?, ?, ?, ?, ?)", arrayOf(id, path, gen, size, duration, modified))
            row(1, "Recordings/Call/", 10, 500, 60_000, nowS - 5) // finished
            row(2, "Recordings/Call/", 11, 500, null, nowS - 5) // still being written
            row(3, "Recordings/Call/", 12, 500, null, nowS - 11 * 60) // never readable, unchanged 11 min: queued to fail visibly
            row(4, "Recordings/Call/", 13, 0, 60_000, nowS - 5) // empty
            row(5, "Recordings/Voice/", 14, 500, 60_000, nowS - 5) // not a call
            row(6, "Recordings/Call/", 5, 500, 60_000, nowS - 5) // before the floor
            val ids = ArrayList<Int>()
            it.rawQuery("SELECT _id FROM audio WHERE ${MediaStoreRecordings.SELECTION}", MediaStoreRecordings.args(9, now)).use { c ->
                while (c.moveToNext()) ids += c.getInt(0)
            }
            assertEquals(listOf(1, 3), ids)
        }
    }

    /** D245: a transcript's own recording: Samsung's call folder itself, the same name, finished, about the same length. */
    @Test fun aTranscriptFindsOnlyItsOwnRecording() {
        val t = CallTranscript("k1", 1, 1, "rec-1.m4a", 60_000, "en", emptyList())
        val db = SQLiteDatabase.create(null)
        db.use {
            it.execSQL("CREATE TABLE audio (_id INTEGER, relative_path TEXT, _display_name TEXT, duration INTEGER)")
            fun row(id: Int, path: String, name: String, duration: Int?) = it.execSQL("INSERT INTO audio VALUES (?, ?, ?, ?)", arrayOf<Any?>(id, path, name, duration))
            row(1, "Recordings/Call/", "rec-1.m4a", 60_900)
            row(2, "Download/", "rec-1.m4a", 60_000)
            row(3, "Recordings/Call/old/", "rec-1.m4a", 60_000)
            row(4, "Recordings/Call/", "rec-2.m4a", 60_000)
            fun find(x: CallTranscript) = it.rawQuery("SELECT _id FROM audio WHERE ${SamsungRecorder.FIND}", SamsungRecorder.findArgs(x)).use { c ->
                buildList { while (c.moveToNext()) add(c.getInt(0)) }
            }
            assertEquals(listOf(1), find(t))
            assertEquals("another file of that name", emptyList<Int>(), find(t.copy(durationMs = 20_000)))
        }
    }
}
