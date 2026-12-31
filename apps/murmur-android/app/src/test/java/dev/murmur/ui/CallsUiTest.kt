package dev.murmur.ui

import android.Manifest
import android.app.Activity
import android.app.AppOpsManager
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.ContentProvider
import android.content.ContentValues
import android.content.DialogInterface
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.database.MatrixCursor
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import dev.murmur.MurmurApp
import dev.murmur.calls.AutoCalls
import dev.murmur.calls.AutoQueue
import dev.murmur.calls.CallJobService
import dev.murmur.calls.CallJobState
import dev.murmur.calls.Recording
import dev.murmur.calls.RecordingSource
import dev.murmur.calls.CallJobs
import dev.murmur.calls.CallTranscript
import dev.murmur.calls.CallsView
import dev.murmur.calls.CallRequest
import dev.murmur.calls.SamsungRecorder
import dev.murmur.core.MeetingSegment
import dev.murmur.server.Hub
import dev.murmur.server.LibraryJson
import dev.murmur.server.ListResult
import dev.murmur.server.PhoneModels
import dev.murmur.server.ServerDownloads
import dev.murmur.server.mobileData
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.rowTitled
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowAlertDialog
import org.robolectric.shadows.ShadowContentResolver
import org.robolectric.shadows.ShadowEnvironment
import java.io.File

/** D46 Calls page: list, open, copy, delete, pick, progress + cancel. Synthetic transcripts. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class CallsUiTest {
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)

    @Before fun setUp() { ServerDownloads.listeners.clear() }

    @After fun cleanup() { app.settings.modelPath = null; callFolder.deleteRecursively(); File(ctx.filesDir, "calls").deleteRecursively(); File(ctx.filesDir, "calls-auto.json").delete(); calls.deleteRecursively() }

    private fun <A : Activity> await(a: A, want: String): A {
        repeat(300) { idle(); if (want in texts(a)) return a; Thread.sleep(10) }
        assertTrue("$want not in ${texts(a)}", want in texts(a))
        return a
    }

    private fun seed(): CallTranscript {
        val t = CallTranscript(
            "k1", 2_000, 1_700_000_000_000, "rec-1.m4a", 125_000, "en",
            listOf(MeetingSegment(0, 8000, "Can you bring the blue folder"), MeetingSegment(8000, 15_000, "on Thursday")),
        )
        app.callsStore.save(t)
        app.callsStore.save(t.copy(id = "k0", createdAt = 1_000, segments = emptyList()))
        return t
    }

    private fun list() = Robolectric.buildActivity(CallsActivity::class.java).setup().get()

    private fun detail(id: String) =
        Robolectric.buildActivity(CallsActivity::class.java, CallsActivity.detailIntent(ctx, id)).setup().get()

    /** The phone has a speech model. */
    private fun model() { app.settings.modelPath = File(ctx.filesDir, "ggml-base-q5_1.bin").apply { writeText("x") }.path }

    /** The phone's recorder keeps its calls here. */
    private val callFolder get() = File(Environment.getExternalStorageDirectory(), "Recordings/Call")

    private fun dictateIn(l: String) = app.settings.save(app.settings.load().copy(language = l))

    @Test fun listShowsFirstLineDateAndLength() {
        val yesterday = java.time.LocalDate.now().minusDays(1).atTime(10, 12).atZone(java.time.ZoneId.systemDefault()).toInstant().toEpochMilli()
        app.callsStore.save(seed().copy(recordedAt = yesterday))
        val a = await(list(), "Can you bring the blue folder")
        val t = texts(a)
        assertTrue(t.toString(), CallsView.NO_SPEECH in t && "2 min" in t)
        val at = android.text.format.DateFormat.getTimeFormat(ctx).format(java.util.Date(yesterday))
        assertEquals("Yesterday $at, Can you bring the blue folder, 2 min", rowTitled(a, "Yesterday $at").contentDescription)
        assertTrue(t.indexOf("Can you bring the blue folder") < t.indexOf(CallsView.NO_SPEECH))
        assertFalse(CallsActivity.EMPTY in t)
    }

    @Test fun emptyListSaysWhatToDo() {
        model()
        val t = texts(await(list(), CallsActivity.EMPTY))
        assertEquals("no switch, no language", listOf(CallsActivity.TITLE, CallsActivity.CHOOSE, CallsActivity.EMPTY), t.filter { it.isNotEmpty() })
    }

    @Test fun withoutASpeechModelItOffersOne() {
        val a = await(list(), CallsActivity.NO_MODEL)
        assertFalse(CallsActivity.CHOOSE in texts(a))
        button(a, CallsActivity.GET).performClick(); idle()
        // This phone's library lists none here (GetModelUiTest has the rest).
        assertEquals("No speech model fits this phone.", org.robolectric.shadows.ShadowToast.getTextOfLatestToast())
        model()
        a.finish()
        assertTrue(CallsActivity.CHOOSE in texts(await(list(), CallsActivity.EMPTY)))
    }

    /** Some other model comes in: a finger on the button, and TalkBack, stay on it. */
    @Test fun aDownloadLeavesTheButtonAlone() {
        model()
        val source = PhoneModels.source; val transport = ServerDownloads.transport
        val list = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText())
        val hub = Hub()
        val hold = java.util.concurrent.CountDownLatch(1)
        hub.then = { hold.await(); null }
        PhoneModels.source = { list }; ServerDownloads.transport = { hub }
        mobileData(app, false)
        try {
            val c = Robolectric.buildActivity(CallsActivity::class.java).setup()
            val a = await(c.get(), CallsActivity.EMPTY)
            val choose = button(a, CallsActivity.CHOOSE)
            val m = (list as ListResult.Ok).models.first { it.id == "whisper-tiny-en-q5_1" }
            assertNull(PhoneModels.download(DevUi(a), m)); idle()
            assertNotNull(ServerDownloads.job)
            for (l in ServerDownloads.listeners) l()
            assertTrue(choose === button(a, CallsActivity.CHOOSE) && choose.isAttachedToWindow)
            // Without one the page shows it coming in, also after the page was left and opened again.
            app.settings.modelPath = null
            repeat(2) { c.pause().stop().restart().start().resume(); await(a) { t -> CallsActivity.CHOOSE !in t && t.any { it.startsWith("Downloading ") } } }
            hold.countDown()
            await(a) { CallsActivity.CHOOSE in it }
        } finally {
            hold.countDown()
            while (ServerDownloads.job != null) Thread.sleep(5)
            idle()
            PhoneModels.source = source; ServerDownloads.transport = transport; ServerDownloads.last = null
            app.engine.modelsDir().deleteRecursively()
        }
    }

    private fun await(a: Activity, want: (List<String>) -> Boolean) {
        repeat(300) { idle(); if (want(texts(a))) return; Thread.sleep(10) }
        assertTrue(texts(a).toString(), want(texts(a)))
    }

    @Test fun theLanguageIsDictationsUnlessAnotherIsStored() {
        model()
        for ((l, want) in listOf("fr" to "fr", "auto" to "auto")) {
            dictateIn(l)
            assertEquals(want, AutoCalls.language(app))
            assertFalse("Language" in texts(await(list(), CallsActivity.EMPTY)))
        }
        AutoCalls.setLanguage(ctx, "he")
        assertEquals("he", AutoCalls.language(app))
        val a = await(list(), "Hebrew")
        fun choose(row: String) {
            rowTitled(a, "Language").performClick(); idle()
            walk(ShadowAlertDialog.getLatestAlertDialog().window!!.decorView).first { v -> v.isClickable && v is android.view.ViewGroup && walk(v).any { it is android.widget.TextView && it.text.toString() == row } }.performClick(); idle()
        }
        a.start(Uri.parse("content://media.test/audio/7"))
        assertEquals("he", shadowOf(ctx).nextStartedService.getStringExtra(CallJobService.EXTRA_LANGUAGE))
        choose("Same as dictation")
        assertEquals("auto", AutoCalls.language(app))
        assertEquals("Language, Automatic", rowTitled(a, "Language").contentDescription)
        choose("Hebrew")
        assertEquals("a slip can be undone", "he", AutoCalls.language(app))
        choose("Same as dictation")
        assertFalse("Language" in texts(await(list(), CallsActivity.EMPTY)))
    }

    @Test fun theSwitchIsThereWithTheCallFolderOrWhileOn() {
        model()
        withQueue { q, _ ->
            callFolder.deleteRecursively()
            assertFalse(CallsActivity.AUTO in texts(await(list(), CallsActivity.EMPTY)))
            q.enable()
            assertTrue(CallsActivity.AUTO in texts(await(list(), CallsActivity.EMPTY)))
            q.disable()
            callFolder.mkdirs()
            assertTrue(CallsActivity.AUTO in texts(await(list(), CallsActivity.EMPTY)))
        }
    }

    @Test fun touchTargetsAndTheLargestFont() {
        model()
        callFolder.mkdirs()
        AutoCalls.setLanguage(ctx, "he")
        seed()
        UiTestKit.Look.DARK_LARGEST.use {
            for (a in listOf(await(Robolectric.buildActivity(CallsActivity::class.java).setup().visible().get(), "2 min"), detail("k1"))) {
                idle()
                UiTestKit.assertTouchTargets(a, "calls")
                for (v in walk(a.window.decorView).filterIsInstance<android.widget.Button>().filter(UiTestKit::visible)) {
                    val l = v.layout ?: continue
                    assertEquals("${v.text}", 0, (0 until l.lineCount).sumOf { l.getEllipsisCount(it) })
                }
            }
        }
    }

    @Test fun tappingATranscriptOpensIt() {
        seed()
        val a = await(list(), "Can you bring the blue folder")
        rowTitled(a, "Can you bring the blue folder").performClick()
        val i: Intent = shadowOf(a).nextStartedActivity
        assertEquals(CallsActivity::class.java.name, i.component?.className)
        assertEquals("k1", i.getStringExtra(CallsActivity.EXTRA_ID))
    }

    @Test fun detailShowsTheTextAndCopies() {
        seed()
        val a = await(detail("k1"), "[0:00] Can you bring the blue folder\n[0:08] on Thursday")
        assertTrue(texts(a).containsAll(listOf("rec-1.m4a", "2:05", "English", CallsActivity.DETAIL_TITLE)))
        button(a, CallsActivity.COPY).performClick(); idle()
        val clip = ctx.getSystemService(ClipboardManager::class.java).primaryClip!!
        assertEquals("[0:00] Can you bring the blue folder\n[0:08] on Thursday", clip.getItemAt(0).text.toString())
    }

    @Test fun deleteAsksThenRemovesOnlyTheTranscript() {
        seed()
        val a = await(detail("k1"), "rec-1.m4a")
        walk(a.window.decorView).first { it.contentDescription == "Delete" }.performClick(); idle()
        val d = ShadowAlertDialog.getLatestAlertDialog()
        d.getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        repeat(300) { idle(); if (a.isFinishing) return@repeat; Thread.sleep(10) }
        assertTrue(a.isFinishing)
        assertNull(app.callsStore.load("k1"))
        assertEquals(listOf("k0"), app.callsStore.list().map { it.id })
    }

    @Test fun chooseOpensTheAudioPickerAndThePickStartsTheService() {
        model()
        val a = await(list(), CallsActivity.EMPTY)
        button(a, CallsActivity.CHOOSE).performClick()
        val pick = shadowOf(a).nextStartedActivityForResult
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, pick.intent.action)
        assertEquals("audio/*", pick.intent.type)
        val uri = Uri.parse("content://media.test/audio/7")
        shadowOf(a).receiveResult(pick.intent, Activity.RESULT_OK, Intent().setData(uri))
        val svc = shadowOf(RuntimeEnvironment.getApplication()).nextStartedService
        assertEquals(CallJobService::class.java.name, svc.component?.className)
        assertEquals(CallJobService.ACTION_START, svc.action)
        assertEquals(uri.toString(), svc.getStringExtra(CallJobService.EXTRA_URI))
        assertTrue(svc.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
    }

    @Test fun aRunningJobShowsProgressAndCancel() {
        val before = app.calls
        try {
            // A job that never runs: the page only sees its Running state.
            app.calls = CallJobs(app.callsStore, { error("unused") }, { error("unused") }, runner = {})
            app.calls.start(CallRequest("content://x/1", "rec-9.m4a", 0, "he"))
            val a = await(list(), CallsView.progressLabel("rec-9.m4a", null, true))
            button(a, CallsActivity.CANCEL).performClick()
            val svc = shadowOf(RuntimeEnvironment.getApplication()).nextStartedService
            assertEquals(CallJobService.ACTION_CANCEL, svc.action)
        } finally {
            app.calls = before
        }
    }

    // ---- D49: transcribe new call recordings ----

    /** A synthetic media index (no real recordings). */
    private class FakeIndex : RecordingSource {
        val recs = ArrayList<Recording>()
        fun add(name: String) = Recording(500L + recs.size, "content://media/external_primary/audio/media/${500 + recs.size}", name, 1_700_000_000_000, recs.size + 1L).also { recs += it }
        override fun generation() = recs.size.toLong()
        override fun since(after: Long) = recs.filter { it.generation > after }
    }

    private fun withQueue(block: (AutoQueue, FakeIndex) -> Unit) {
        UiTestKit.awaitStartUp()
        val idx = FakeIndex()
        val q = AutoQueue(File(ctx.filesDir, "calls-auto.json"), idx)
        app.autoCalls = q
        callFolder.mkdirs()
        block(q, idx)
    }

    @Test fun turningItOnAsksForAudioAccessFirst() {
        withQueue { q, _ ->
            val a = await(list(), CallsActivity.AUTO)
            rowTitled(a, CallsActivity.AUTO).performClick(); idle()
            val asked = shadowOf(a).lastRequestedPermission
            assertTrue(asked.requestedPermissions.contains(Manifest.permission.READ_MEDIA_AUDIO))
            assertFalse("not on before the grant", q.isEnabled)
            shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.READ_MEDIA_AUDIO)
            a.onRequestPermissionsResult(asked.requestCode, arrayOf(Manifest.permission.READ_MEDIA_AUDIO), intArrayOf(PackageManager.PERMISSION_GRANTED))
            repeat(300) { idle(); if (q.isEnabled) return@repeat; Thread.sleep(10) }
            assertTrue(q.isEnabled)
        }
    }

    @Test fun deniedAccessLeavesItOff() {
        withQueue { q, _ ->
            val a = await(list(), CallsActivity.AUTO)
            rowTitled(a, CallsActivity.AUTO).performClick(); idle()
            val asked = shadowOf(a).lastRequestedPermission
            a.onRequestPermissionsResult(asked.requestCode, arrayOf(Manifest.permission.READ_MEDIA_AUDIO), intArrayOf(PackageManager.PERMISSION_DENIED))
            idle()
            assertFalse(q.isEnabled)
        }
    }

    @Test fun failuresAreShownAndCanBeTriedAgain() {
        shadowOf(RuntimeEnvironment.getApplication()).grantPermissions(Manifest.permission.READ_MEDIA_AUDIO)
        withQueue { q, idx ->
            q.enable()
            val r = idx.add("fake-call.m4a")
            q.scan(); q.next("en")
            q.finished(r.id, CallJobState.Failed("fake-call.m4a", "no audio track"), null)
            val a = await(list(), "fake-call.m4a")
            assertTrue(texts(a).toString(), "no audio track" in texts(a))
            rowTitled(a, "fake-call.m4a").performClick(); idle()
            ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick()
            repeat(300) { idle(); if (q.failures().isEmpty()) return@repeat; Thread.sleep(10) }
            assertTrue(q.failures().isEmpty())
        }
    }

    // ---- D245: Send to Samsung ----

    private val calls = File(ctx.filesDir, "fake-calls")

    /** The phone's media index: it lists [f] and nothing else. */
    private fun index(f: File?) = ShadowContentResolver.registerProviderInternal(MediaStore.AUTHORITY, object : ContentProvider() {
        override fun onCreate() = true
        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?) =
            MatrixCursor(arrayOf(MediaStore.MediaColumns.DATA)).apply { f?.let { addRow(arrayOf(it.path)) } }
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = null
        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0
        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) = 0
    })

    /** Voice Recorder is installed and the phone's media index lists rec-1.m4a. */
    private fun samsungPhone(): File {
        shadowOf(ctx).grantPermissions(Manifest.permission.READ_MEDIA_AUDIO)
        val f = File(calls.apply { mkdirs() }, "rec-1.m4a").apply { writeText("not a real recording") }
        val main = ComponentName(SamsungRecorder.PACKAGE, SamsungRecorder.PACKAGE + ".Main")
        shadowOf(ctx.packageManager).apply {
            addActivityIfNotPresent(main)
            addIntentFilterForActivity(main, IntentFilter(Intent.ACTION_MAIN).apply { addCategory(Intent.CATEGORY_LAUNCHER) })
        }
        index(f)
        return f
    }

    private fun fileAccess(mode: Int) = shadowOf(ctx.getSystemService(AppOpsManager::class.java))
        .setMode("android:manage_external_storage", ctx.applicationInfo.uid, ctx.packageName, mode)

    @Test fun sendIsOnlyThereForASamsungCallRecording() {
        seed()
        assertFalse(CallsActivity.SEND in texts(await(detail("k1"), "rec-1.m4a")))
    }

    /** A picked file, with neither audio nor file access: the recording can't be looked for yet. */
    @Test fun withoutAnyAccessSendIsThereAndLooksOnceAllowed() {
        app.callsStore.save(seed().copy(sourceName = "Call sample_one_261224_101500.m4a"))
        samsungPhone()
        index(null)
        ShadowEnvironment.addExternalDir("storage")
        shadowOf(ctx).denyPermissions(Manifest.permission.READ_MEDIA_AUDIO)
        fileAccess(AppOpsManager.MODE_ERRORED)
        val c = Robolectric.buildActivity(CallsActivity::class.java, CallsActivity.detailIntent(ctx, "k1")).setup()
        val a = await(c.get(), CallsActivity.SEND)
        assertFalse(CallsActivity.NOT_FOUND in texts(a))
        button(a, CallsActivity.SEND).performClick(); idle()
        assertEquals(android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, shadowOf(a).nextStartedActivity.action)
        c.pause()
        fileAccess(AppOpsManager.MODE_ALLOWED)
        c.resume()
        await(a, CallsActivity.NOT_FOUND)
        assertFalse("not a call recording: nothing to send", CallsActivity.SEND in texts(a))
    }

    /** Nothing to look for, so nothing to ask access for. */
    @Test fun withoutAnyAccessAFileThatIsNoPhoneCallHasNoSend() {
        val t = seed()
        samsungPhone()
        ShadowEnvironment.addExternalDir("storage")
        fileAccess(AppOpsManager.MODE_ERRORED)
        shadowOf(ctx).denyPermissions(Manifest.permission.READ_MEDIA_AUDIO)
        for (name in listOf("rec-1.m4a", "Voice 261224_101500.m4a", "Call sample_one_261224_101500.mp3")) {
            app.callsStore.save(t.copy(sourceName = name))
            assertFalse(name, CallsActivity.SEND in texts(await(detail("k1"), name)))
        }
    }

    /** Voice Recorder may start late: the watch goes on until it has been quiet for a while. */
    @Test fun aCallThatStartsPlayingLateIsStopped() {
        val audio = ctx.getSystemService(android.media.AudioManager::class.java)
        var ms = 0L
        fun watch(from: Long, to: Long): Long {
            ms = 0
            SamsungRecorder(ctx) { ms += it; shadowOf(audio).setIsMusicActive(ms in from until to) }.stopPlayback()
            shadowOf(audio).setIsMusicActive(false)
            return ms
        }
        watch(8_000, 9_000)
        assertNotNull("paused", shadowOf(audio).lastAudioFocusRequest)
        assertTrue("$ms", ms in 10_000..12_000)
        // Music from before the send is no sign of the call: 10 s of quiet still, and the call at 6 s is caught.
        ms = 0
        shadowOf(audio).setIsMusicActive(true)
        SamsungRecorder(ctx) { ms += it; shadowOf(audio).setIsMusicActive(ms < 1_000 || ms in 6_000 until 7_000) }.stopPlayback()
        assertTrue("$ms", ms in 8_000..10_000)
        assertTrue("nothing plays", watch(99_000, 99_000) in 9_000..10_000)
        assertEquals("it has an end", 30_000, watch(0, 99_000))
    }

    @Test fun sendAsksForFileAccessFirstAndThenConfirms() {
        seed()
        samsungPhone()
        ShadowEnvironment.addExternalDir("storage")
        fileAccess(AppOpsManager.MODE_ERRORED)
        val a = await(detail("k1"), CallsActivity.SEND)
        assertNull("asked for by the button only", shadowOf(a).nextStartedActivity)
        button(a, CallsActivity.SEND).performClick(); idle()
        assertEquals(android.provider.Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, shadowOf(a).nextStartedActivity.action)
        assertNull("nothing to confirm yet", ShadowAlertDialog.getLatestAlertDialog())
        fileAccess(AppOpsManager.MODE_ALLOWED)
        button(a, CallsActivity.SEND).performClick(); idle()
        // No accessibility service and no "appear on top" here: refused before anything is touched.
        ShadowAlertDialog.getLatestAlertDialog().getButton(DialogInterface.BUTTON_POSITIVE).performClick()
        await(a, "Turn on Murmur's accessibility service first")
        assertEquals("not a real recording", File(calls, "rec-1.m4a").readText())
    }

    /** The transcript's page was closed and opened again during a send: the button follows it. */
    @Test fun aSecondPressIsNotPossibleDuringASend() {
        seed()
        samsungPhone()
        val go = java.util.concurrent.CountDownLatch(1)
        val real = SamsungRecorder(ctx)
        app.samsungSend = dev.murmur.calls.SamsungSend(
            File(ctx.filesDir, "samsung-test"),
            object : dev.murmur.calls.SamsungSend.Phone by real { override val blocker: String? get() { go.await(); return "stop" } },
        )
        val t = kotlin.concurrent.thread { runCatching { app.samsungSend.send(File("none"), emptyList()) } }
        while (!app.samsungSend.busy.value) Thread.sleep(5)
        val a = await(detail("k1"), CallsActivity.SENDING)
        assertFalse(button(a, CallsActivity.SENDING).isEnabled)
        go.countDown(); t.join()
        await(a, CallsActivity.SEND)
        assertTrue(button(a, CallsActivity.SEND).isEnabled)
    }

    @Test fun mediaIsMutedForTheCallAndNotWhileItPlays() {
        UiTestKit.awaitStartUp() // its SamsungSend.recover() undoes a mute it finds
        val audio = ctx.getSystemService(android.media.AudioManager::class.java)
        val music = android.media.AudioManager.STREAM_MUSIC
        audio.setStreamVolume(music, 5, 0)
        val r = SamsungRecorder(ctx)
        assertTrue("nothing to undo", r.unmute())
        assertTrue(r.mute())
        assertTrue(audio.isStreamMute(music))
        shadowOf(audio).setIsMusicActive(true)
        assertFalse(SamsungRecorder(ctx).unmute())
        assertTrue(audio.isStreamMute(music))
        shadowOf(audio).setIsMusicActive(false)
        assertTrue("also by the next process", SamsungRecorder(ctx).unmute())
        assertFalse(audio.isStreamMute(music))
    }

    /** The open transcript, and the list with everything it can hold and with nothing. */
    private fun draw(name: String, scale: Float = 1f) {
        seed()
        samsungPhone()
        callFolder.mkdirs()
        RuntimeEnvironment.setFontScale(scale)
        try {
            fun page(want: String) = await(Robolectric.buildActivity(CallsActivity::class.java).setup().visible().get(), want)
            val a = Robolectric.buildActivity(CallsActivity::class.java, CallsActivity.detailIntent(ctx, "k1")).setup().visible().get()
            UiTestKit.shot(await(a, CallsActivity.SEND), "samsung-send", "send-$name.png")
            model()
            AutoCalls.setLanguage(ctx, "he")
            UiTestKit.shot(page("2 min"), "calls", "calls-$name.png")
            AutoCalls.setLanguage(ctx, null)
            for (id in listOf("k0", "k1")) app.callsStore.delete(id)
            callFolder.deleteRecursively()
            app.settings.modelPath = null
            UiTestKit.shot(page(CallsActivity.EMPTY), "calls", "calls-empty-$name.png")
        } finally { RuntimeEnvironment.setFontScale(1f) }
    }

    @GraphicsMode(GraphicsMode.Mode.NATIVE) @Config(qualifiers = "w411dp-h891dp-xxhdpi") @Test fun drawLight() = draw("light")
    @GraphicsMode(GraphicsMode.Mode.NATIVE) @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDark() = draw("dark")
    @GraphicsMode(GraphicsMode.Mode.NATIVE) @Config(qualifiers = "w411dp-h891dp-xxhdpi") @Test fun drawLightLargest() = draw("light-largest", 2f)
    @GraphicsMode(GraphicsMode.Mode.NATIVE) @Config(qualifiers = "w411dp-h891dp-night-xxhdpi") @Test fun drawDarkLargest() = draw("dark-largest", 2f)

    private fun button(a: Activity, label: String) =
        walk(a.window.decorView).first { it is android.widget.Button && it.text.toString() == label }
}
