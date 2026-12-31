package dev.murmur.data

import android.content.Context
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.data.FirstRun.Step
import dev.murmur.data.FirstRun.Step.ACCESSIBILITY
import dev.murmur.data.FirstRun.Step.BATTERY
import dev.murmur.data.FirstRun.Step.MIC
import dev.murmur.data.FirstRun.Step.MODEL
import dev.murmur.data.FirstRun.Step.NOTIFICATIONS
import dev.murmur.data.FirstRun.Step.ORGANIZATION
import dev.murmur.data.FirstRun.Step.OVERLAY
import dev.murmur.data.FirstRun.Step.TRY
import dev.murmur.data.FirstRun.Step.WELCOME
import dev.murmur.data.SetupChecklist.Item
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** D239: who gets the first-run setup, and its way from step to step. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class FirstRunTest {
    private val app get() = RuntimeEnvironment.getApplication() as MurmurApp
    private fun prefs(n: String) = app.getSharedPreferences(n, Context.MODE_PRIVATE)

    /** What the app finds at its next start with only what [put] left on the phone. */
    private fun startsWith(put: () -> Unit): List<Step> {
        for (n in listOf(Backup.SETTINGS_PREFS, DevStore.FILE)) prefs(n).edit().clear().commit()
        app.history.close(); app.deleteDatabase(HistoryStore.FILE)
        put()
        return SettingsStore(app).firstRun
    }

    @Test fun onlyAFreshInstallHasOne() {
        assertEquals("this app's own first start", listOf(WELCOME), app.settings.firstRun)
        assertEquals(listOf(WELCOME), startsWith {})
        for ((what, put) in listOf<Pair<String, () -> Unit>>(
            "a setting" to { prefs(Backup.SETTINGS_PREFS).edit().putString("language", "he").commit() },
            "an update from 2.x, nothing changed by the person" to { prefs(Backup.SETTINGS_PREFS).edit().putBoolean(WhatsNew.PENDING, false).commit() },
            "a server" to { prefs(DevStore.FILE).edit().putString("server.host", "murmur.example.com").commit() },
            "a key" to { prefs(DevStore.FILE).edit().putString(CloudKeyStore.PREFIX + "openrouter", "sealed").commit() },
            "history" to { HistoryStore(app).use { it.add(HistoryRow(0, 1, "com.chat", "FORMATTED", "hi", "Hi.", true, 800), Retention.KEEP) } },
        )) assertEquals(what, emptyList<Step>(), startsWith(put))
    }

    @Test fun anotherStartKeepsTheStepAndTheEndStaysTheEnd() {
        app.settings.firstRun = listOf(WELCOME, MODEL)
        assertEquals(listOf(WELCOME, MODEL), SettingsStore(app).firstRun)
        app.settings.firstRun = emptyList()
        assertEquals(emptyList<Step>(), SettingsStore(app).firstRun)
    }

    @Test fun noBackupHoldsItOrEndsIt() {
        app.settings.firstRun = listOf(WELCOME, MIC)
        val d = (Backup.decode(BackupIo(app).export()) as Backup.Parsed.Ok).data
        assertEquals(false, FirstRun.KEY in d.settings!!)
        BackupIo(app).restore(d)
        assertEquals(listOf(WELCOME, MIC), app.settings.firstRun)
    }

    @Test fun nextIsTheNextMissingPermissionThenTryIt() {
        val all = Item.entries.toSet()
        var way = listOf(WELCOME, MODEL)
        repeat(6) { way = FirstRun.next(way, all) }
        assertEquals(listOf(WELCOME, MODEL, MIC, OVERLAY, ACCESSIBILITY, BATTERY, NOTIFICATIONS, TRY), way)
        // A restored backup: from the first page to the permissions.
        assertEquals(listOf(WELCOME, OVERLAY), FirstRun.next(listOf(WELCOME), all - Item.MIC))
        assertEquals(listOf(WELCOME, TRY), FirstRun.next(listOf(WELCOME, ORGANIZATION), emptySet()))
        // One that was skipped is not asked again on the way on.
        assertEquals(listOf(WELCOME, MIC, OVERLAY, BATTERY), FirstRun.next(listOf(WELCOME, MIC, OVERLAY), setOf(Item.MIC, Item.OVERLAY, Item.BATTERY)))
    }

    @Test fun backIsOneStepPastWhatWasGranted() {
        val way = listOf(WELCOME, MODEL, MIC, OVERLAY, TRY)
        assertEquals(listOf(WELCOME, MODEL, MIC, OVERLAY), FirstRun.back(way, setOf(Item.MIC, Item.OVERLAY)))
        assertEquals(listOf(WELCOME, MODEL, MIC), FirstRun.back(way, setOf(Item.MIC)))
        assertEquals(listOf(WELCOME, MODEL), FirstRun.back(way, emptySet()))
        assertEquals("out of the app", emptyList<Step>(), FirstRun.back(listOf(WELCOME), emptySet()))
    }

    /** A step's name in a store that this version doesn't know. */
    @Test fun anUnknownStepIsSkipped() {
        val kv = MemKV().apply { m[FirstRun.KEY] = "WELCOME,SOMETHING" }
        assertEquals(listOf(WELCOME), FirstRun.load(kv))
    }
}
