package dev.murmur.data

import android.content.Context
import dev.murmur.MurmurApp
import dev.murmur.TestMurmurApp
import dev.murmur.core.DictEntry
import dev.murmur.learn.Suggestion
import dev.murmur.learn.Suggestions
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/** Back up & restore against the app's real stores: every store out and back, secrets never out. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class)
class BackupIoTest {
    private val app get() = RuntimeEnvironment.getApplication() as MurmurApp
    private fun prefs(n: String) = app.getSharedPreferences(n, Context.MODE_PRIVATE)
    private val check = LiteLLM.check
    private val sealed = "aXZpdml2aXY=:Y2lwaGVydGV4dGNpcGhlcg=="

    @After fun cleanup() {
        app.history.close()
        app.deleteDatabase("history.db")
        FakeAndroidKeystore.remove()
        LiteLLM.check = check
    }

    /** An AI server at [ai] and a Murmur server at [host], each with its own saved key. */
    private fun useServers(ai: String, aiKey: String, host: String, token: String) {
        app.cloudKeys.set(LiteLLM.ID, aiKey, ai)
        app.dev.save(
            CloudPage.withCustom(app.dev.load().copy(host = host, port = 8765, token = token, functions = mapOf(Functions.Fn.CLEANUP to Functions.Engine.OWN_AI))) {
                copy(baseUrl = ai, model = "example-chat").withConsent(1_792_540_900_000)
            },
        )
    }

    private fun backup() = (Backup.decode(BackupIo(app).export()) as Backup.Parsed.Ok).data

    private fun DevSettings.ownAi() = cloud.customCleanup

    private fun seed() {
        app.settings.save(
            app.settings.load().copy(
                language = "he", capMinutes = 9, bubbleScale = 1.25f, userDenylist = setOf("com.bank"),
                readAloudSpeed = 1.5f, readAloudVoices = mapOf("he" to "he-il-x-local", "en" to "en-us-x-local"), readAloudServerModel = "tts-1", readAloudServerVoice = "alloy",
            ),
        )
        app.settings.modelPath = "/data/models/ggml.bin"
        prefs(DevStore.FILE).edit()
            .putString("server.host", "10.0.0.2").putLong("server.port", 9000)
            .putString("server.token_sealed", sealed).putString(CloudKeyStore.PREFIX + "openrouter", sealed)
            .commit()
        app.dictionary.replaceAll(listOf(DictEntry("Kubernetes"), DictEntry("brb", "be right back", true)))
        app.suggestions.update { Suggestions(listOf(Suggestion("Zelda", "zelda", "com.chat", 5, 1)), listOf("teh")) }
        app.documents.save("scratchpad", "quick")
        app.documents.save("n1-test", "a note")
        app.history.add(HistoryRow(0, System.currentTimeMillis(), "com.chat", "FORMATTED", "hi", "Hi.", true, 800), Retention.KEEP)
        app.insights.record(System.currentTimeMillis(), "three little words", 900, "com.chat")
    }

    @Test fun anOldAutoFormatValueIsDroppedOnSave() {
        // D199: a restored `spoken_cleanup` is accepted, then ignored and cleared.
        prefs(Backup.SETTINGS_PREFS).edit().putBoolean("spoken_cleanup", false).commit()
        app.settings.save(app.settings.load())
        assertFalse(prefs(Backup.SETTINGS_PREFS).contains("spoken_cleanup"))
    }

    @Test fun exportHoldsEveryStoreButNoSecret() {
        seed()
        val text = BackupIo(app).export()
        for (bad in listOf(sealed, "token_sealed", "key_sealed", "/data/models/ggml.bin")) assertFalse(bad, bad in text)
        val d = (Backup.decode(text) as Backup.Parsed.Ok).data
        assertEquals(Backup.Pref.Str("he"), d.settings!!["language"])
        assertEquals(Backup.Pref.Int64(9000), d.developer!!["server.port"])
        assertEquals(2, d.dictionary!!.size)
        assertEquals("Zelda", d.suggestions!!.pending.single().word)
        assertEquals(setOf("scratchpad", "n1-test"), d.notes!!.map { it.id }.toSet())
        assertEquals("Hi.", d.history!!.single().finalText)
        assertTrue(d.insights!!.days.values.sumOf { it.words } >= 3)
    }

    @Test fun pluginsAreInTheBackupWithTheirWebhookUrls() {
        // Owner 2026-12-07 (D155): the block as saved, full URL, no warning.
        val block = """{"v":1,"items":[{"id":"va_k3m9","name":"Notes","steps":[{"id":"send","kind":"webhook","url":"https://hooks.example.com/in?token=abc123"}]}]}"""
        app.settings.voiceActions = block
        val d = (Backup.decode(BackupIo(app).export()) as Backup.Parsed.Ok).data
        assertEquals(Backup.Pref.Str(block), d.settings!!["voice_actions"])
    }

    @Test fun readAloudSettingsDefaultForOldSettingsAndSurviveARestart() {
        // Settings saved before read aloud had them: no keys, so the defaults.
        prefs(Backup.SETTINGS_PREFS).edit().putString("language", "he").remove("read_aloud_speed").remove("read_aloud_voice").remove("read_aloud_voices").commit()
        val old = SettingsStore(app).load()
        assertEquals(1f to emptyMap<String, String>(), old.readAloudSpeed to old.readAloudVoices)
        assertEquals("own AI server voice off by default", "" to "", old.readAloudServerModel to old.readAloudServerVoice)
        app.settings.save(old.copy(readAloudSpeed = 2f, readAloudVoices = mapOf("en" to "en-us-x-local", "he" to "he-il-x-local")))
        val again = SettingsStore(app).load()
        assertEquals(2f to mapOf("en" to "en-us-x-local", "he" to "he-il-x-local"), again.readAloudSpeed to again.readAloudVoices)
    }

    @Test fun theOneSavedVoiceMovesUnderItsLanguage() {
        // Settings (or a backup) from before voices were per language: one "read_aloud_voice".
        prefs(Backup.SETTINGS_PREFS).edit().remove("read_aloud_voices").putString("read_aloud_voice", "he-il-x-local").commit()
        assertEquals(mapOf("he" to "he-il-x-local"), SettingsStore(app).load().readAloudVoices)
        app.settings.save(app.settings.load())
        assertFalse("the old key goes once saved", prefs(Backup.SETTINGS_PREFS).contains("read_aloud_voice"))
        assertEquals(mapOf("he" to "he-il-x-local"), SettingsStore(app).load().readAloudVoices)
        app.settings.save(app.settings.load().copy(readAloudVoices = emptyMap()))
        assertEquals("Automatic everywhere stays so", emptyMap<String, String>(), SettingsStore(app).load().readAloudVoices)
    }

    /** D178: a backup from before the Functions page migrates with OpenRouter left out; a newer one keeps its choices but no OpenRouter consent. */
    @Test fun restoringAnOldBackupPutsNoFunctionOnOpenRouter() {
        prefs(DevStore.FILE).edit().putString(CloudKeyStore.PREFIX + "openrouter", sealed).commit()
        val d0 = withCloudCleanup(app.dev.load(), 1_792_540_900_000)
        app.dev.save(d0.copy(cleanupOrder = listOf(DevSettings.CleanupRoute.CLOUD) + DevSettings.fullCleanupOrder(d0.cleanupOrder).filter { it != DevSettings.CleanupRoute.CLOUD }))
        val s = app.settings.load()
        assertEquals("sanity: today it runs on OpenRouter", Functions.Engine.OPENROUTER, Functions.migrate(app.dev.load().copy(functions = emptyMap()), s, app.functionsSetup(s))[Functions.Fn.CLEANUP])
        val data = (Backup.decode(BackupIo(app).export()) as Backup.Parsed.Ok).data
        val old = data.copy(developer = data.developer!! - DevStore.FUNCTIONS - DevStore.FUNCTIONS_MIGRATED)

        BackupIo(app).restore(old)
        val fns = app.dev.load().functions
        assertTrue(fns.isNotEmpty()); assertFalse(fns.toString(), Functions.Engine.OPENROUTER in fns.values)

        // A newer backup: its own choices, untouched.
        app.dev.save(app.dev.load().let { it.copy(functions = fns + (Functions.Fn.SPEECH to Functions.Engine.OPENROUTER), openRouterConsent = setOf(Functions.Fn.SPEECH), cloud = it.cloud.copy(stt = it.cloud.stt.withConsent(1_792_540_900_000))) })
        val newer = (Backup.decode(BackupIo(app).export()) as Backup.Parsed.Ok).data
        app.dev.save(app.dev.load().copy(functions = fns))
        BackupIo(app).restore(newer)
        val back = app.dev.load()
        assertEquals("the choice comes back", Functions.Engine.OPENROUTER, back.functions[Functions.Fn.SPEECH])
        assertTrue("…its consent doesn't", back.openRouterConsent.isEmpty())
        assertFalse(back.cloud.stt.consentOk); assertFalse(back.cloud.cleanup.consentOk)
        assertEquals("no audio to OpenRouter until asked again", "off", org.json.JSONObject(back.routerJson()).getJSONObject("functions").getString("speech"))
    }

    @Test fun restoreReplacesDataAndKeepsThisInstallsSecretsAndModels() {
        seed()
        val insights = app.insights.load().days
        val text = BackupIo(app).export()

        // The data changes after the backup ("a version that wipes my data" or just more use).
        app.settings.save(app.settings.load().copy(language = "fr", capMinutes = 2, readAloudSpeed = 1f, readAloudVoices = emptyMap(), readAloudServerModel = "", readAloudServerVoice = ""))
        app.dictionary.replaceAll(listOf(DictEntry("other")))
        app.suggestions.update { Suggestions() }
        app.documents.delete("n1-test")
        app.documents.save("n9-new", "made later")
        app.history.clear()
        app.insights.reset()
        prefs(DevStore.FILE).edit().putString("server.host", "changed").putString("server.token_sealed", "new:token").commit()
        app.settings.modelPath = "/data/models/other.bin"

        BackupIo(app).restore((Backup.decode(text) as Backup.Parsed.Ok).data)

        val s = app.settings.load()
        assertEquals("he", s.language)
        assertEquals(9, s.capMinutes)
        assertEquals(1.25f, s.bubbleScale)
        assertEquals("read aloud speed and voices come back", 1.5f to mapOf("he" to "he-il-x-local", "en" to "en-us-x-local"), s.readAloudSpeed to s.readAloudVoices)
        assertEquals("own AI server voice comes back", "tts-1" to "alloy", s.readAloudServerModel to s.readAloudServerVoice)
        assertEquals(1.25f, app.settings.bubbleScale.value) // the running bubble sees it
        assertEquals(setOf("com.bank"), s.userDenylist)
        assertEquals(listOf("Kubernetes", "brb"), app.dictionary.all().map { it.word })
        assertEquals("Zelda", app.suggestions.load().pending.single().word)
        assertEquals(setOf("scratchpad", "n1-test"), app.documents.list().map { it.id }.toSet())
        assertEquals("a note", app.documents.load("n1-test"))
        assertEquals(listOf("Hi."), app.history.recent().map { it.finalText })
        assertEquals(insights, app.insights.load().days)
        assertEquals("10.0.0.2", prefs(DevStore.FILE).getString("server.host", null))
        // Secrets and device-local paths are this install's, not the backup's (which has none).
        assertEquals("new:token", prefs(DevStore.FILE).getString("server.token_sealed", null))
        assertEquals(sealed, prefs(DevStore.FILE).getString(CloudKeyStore.PREFIX + "openrouter", null))
        assertEquals("/data/models/other.bin", app.settings.modelPath)
    }

    /** D228: a backup brings its servers back, not the keys. The ones saved here since are for other servers. */
    @Test fun aRestoredServerNeverGetsTheKeySavedForAnother() {
        FakeAndroidKeystore.install(); FakeCustomAddress.install()
        useServers("https://old.example.com/v1", "sk-LEAKCHECK-old", "192.0.2.1", "LEAKCHECK-old-token-1")
        val old = backup()
        useServers("https://new.example.com/v1", "sk-LEAKCHECK-new", "192.0.2.2", "LEAKCHECK-new-token-2")
        val new = backup()

        BackupIo(app).restore(old)
        val d = app.dev.load()
        assertEquals("https://old.example.com/v1" to "192.0.2.1", d.ownAi().baseUrl to d.host)
        assertFalse("nothing runs there", d.ownAi().consentOk)
        assertFalse("the Murmur key", "LEAKCHECK" in d.routerJson())
        assertEquals("and it is said", CloudPage.KEY_FOR_ANOTHER_ADDRESS, CloudPage.keyElsewhere(d, app.cloudKeys.has(LiteLLM.ID)))
        assertEquals("Restored. Enter again: Murmur key and AI server key.", Backup.restored(BackupIo(app).missingKeys()))

        // Any page that saves its settings now changes nothing about that.
        app.dev.save(d.copy(commitTimeoutBaseMs = 7_000))
        assertFalse(app.dev.load().ownAi().consentOk)
        assertFalse("LEAKCHECK" in app.dev.load().routerJson())

        // No key was lost: with their servers back they work again.
        BackupIo(app).restore(new)
        val back = app.dev.load()
        assertEquals("LEAKCHECK-new-token-2", back.token)
        assertTrue(back.ownAi().consentOk)
        assertEquals("sk-LEAKCHECK-new", app.cloudKeys.get(LiteLLM.ID))
        assertEquals("nothing to enter", "Restored.", Backup.restored(BackupIo(app).missingKeys()))
    }

    @Test fun aBackupRestoredWithTheSameServersNeedsNoKeyTyped() {
        FakeAndroidKeystore.install(); FakeCustomAddress.install()
        useServers("https://ai.example.com/v1", "sk-LEAKCHECK-one", "Desktop.example.com", "LEAKCHECK-token-one-1")
        val before = app.dev.load()
        val b = backup()
        // Typed again since, spelled another way and with a new key each.
        useServers("https://AI.example.com:443/v1/", "sk-LEAKCHECK-two", "desktop.example.com", "LEAKCHECK-token-two-2")
        BackupIo(app).restore(b)
        val d = app.dev.load()
        assertEquals(before.copy(token = "LEAKCHECK-token-two-2").routerJson(), d.routerJson())
        assertTrue(d.ownAi().consentOk)
        assertEquals(null, CloudPage.keyElsewhere(d, app.cloudKeys.has(LiteLLM.ID)))
    }

    /** On a new phone no key is there. The AI server may work without one. */
    @Test fun aRestoreNamesTheKeysThatAreMissing() {
        FakeAndroidKeystore.install(); FakeCustomAddress.install()
        useServers("https://ai.example.com/v1", "sk-LEAKCHECK-one", "192.0.2.1", "LEAKCHECK-token-one-1")
        app.dev.save(app.dev.load().run { copy(functions = functions + (Functions.Fn.TRANSLATE to Functions.Engine.OPENROUTER)) })
        val b = backup()
        prefs(DevStore.FILE).edit().clear().commit()
        BackupIo(app).restore(b)
        assertEquals(
            "Restored. Enter again: Murmur key, OpenRouter key and AI server key, if it needs one.",
            Backup.restored(BackupIo(app).missingKeys()),
        )
        app.dev.save(app.dev.load().run { copy(cloud = cloud.copy(customCleanup = cloud.customCleanup.copy(baseUrl = ""))) })
        assertEquals("no AI server", listOf("Murmur key", "OpenRouter key"), BackupIo(app).missingKeys())
    }

    /** An update binds the keys at its first start, so a restore after it finds whose they are. */
    @Test fun aKeyFromBeforeAddressesWereSavedIsNotTheBackupsEither() {
        FakeAndroidKeystore.install(); FakeCustomAddress.install()
        useServers("https://old.example.com/v1", "sk-LEAKCHECK-old", "192.0.2.1", "LEAKCHECK-old-token-1")
        val old = backup()
        useServers("https://new.example.com/v1", "sk-LEAKCHECK-new", "192.0.2.2", "LEAKCHECK-new-token-2")
        val sp = prefs(DevStore.FILE)
        val keys = listOf("server.token_sealed", CloudKeyStore.PREFIX + LiteLLM.ID)
        sp.edit().apply { for (k in keys) putString(k, sp.getString(k, null)!!.substringBefore('\n')) }.commit()
        app.dev.bindOldKeys()
        val now = app.dev.load()
        assertEquals("nothing to type after the update", "LEAKCHECK-new-token-2" to true, now.token to now.ownAi().consentOk)

        BackupIo(app).restore(old)
        app.dev.bindOldKeys() // the next start
        val d = app.dev.load()
        assertEquals("" to false, d.token to d.ownAi().consentOk)
    }
}
