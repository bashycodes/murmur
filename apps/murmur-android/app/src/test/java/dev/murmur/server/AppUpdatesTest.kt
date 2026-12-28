package dev.murmur.server

import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.ConnectivityManager
import android.os.Looper
import dev.murmur.MurmurApp
import dev.murmur.calls.CallJobs
import dev.murmur.calls.CallRequest
import dev.murmur.receiver.BootReceiver
import dev.murmur.server.AppUpdates.View
import dev.murmur.ui.UiTestKit
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import java.io.File
import java.time.Duration

/** D233: when the app asks for an update, what one tap does, and when nothing may happen. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class)
class AppUpdatesTest {
    private val app get() = MurmurApp.of(RuntimeEnvironment.getApplication())
    private val server = FakeUpdateCalls()
    private val android = FakeInstaller()
    private var time = 100 * DAY
    private lateinit var updates: AppUpdates
    private val dir get() = File(app.filesDir, "update")
    private val apk get() = File(dir, "${sha(server.apk)}.apk")

    private val home = object : AppUpdates.Screen {
        val seen = ArrayList<View>()
        var asksToInstall = 0
        /** The size asked about, and "yes". */
        var mobile: Pair<Long, () -> Unit>? = null
        val started = ArrayList<Intent>()
        override fun updateChanged(v: View) { seen += v }
        override fun askToInstall() { asksToInstall++ }
        override fun askMobileData(bytes: Long, yes: () -> Unit) { mobile = bytes to yes }
        override fun startActivity(intent: Intent) { started += intent }
    }

    @Before fun setUp() {
        UiTestKit.awaitStartUp() // its SamsungSend.recover() counts as a send, and an install waits for that
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        mobileData(app, false)
        restart()
    }

    /** A new process: only the files and the settings are left. */
    private fun restart() { updates = AppUpdates(app, server, android, { it() }, { time }) }
    private fun idle() = shadowOf(Looper.getMainLooper()).idle()
    private fun later(s: Long = 2) = shadowOf(Looper.getMainLooper()).idleFor(Duration.ofSeconds(s))
    private fun open() { updates.opened(home); idle() }
    /** A tap a while after the last one. */
    private fun press() { time += 1_000; updates.press(); idle() }
    private val offer get() = (updates.view as View.Available).offer
    private fun offered(v: View = updates.view) = (v as? View.Available)?.offer?.version

    // ---- looking ----

    @Test fun aNewerVersionIsOfferedAndOneTapHandsItToAndroid() {
        open()
        assertEquals("9.7.0", offered())
        assertEquals("Update available.", updates.view.lead)
        assertEquals("Murmur 9.7.0: Android updates itself through your Murmur server.", updates.view.text)
        assertEquals(0, server.downloads)

        press()
        assertEquals(listOf(View.Available::class, View.Downloading::class, View.Installing::class), home.seen.map { it::class }.distinct())
        assertArrayEquals(server.apk, android.sessions[android.committed.single()])
        android.prompt()
        assertEquals(FakeInstaller.PROMPT, home.started.single().action)

        // The person says no: the offer is back, and the file is still there.
        android.answer(PackageInstaller.STATUS_FAILURE_ABORTED)
        assertEquals("9.7.0", offered())
        assertTrue(android.sessions.isEmpty() && apk.isFile)
    }

    @Test fun nothingNewerMeansNothingToSee() {
        server.version = null
        open()
        assertEquals(View.None, updates.view)
        updates.press(); updates.update(); idle()
        assertEquals(0, server.downloads)
    }

    @Test fun withoutAServerNobodyIsAsked() {
        app.dev.save(app.dev.load().copy(host = ""))
        open()
        assertEquals(View.None, updates.view)
        assertTrue(server.asked.isEmpty() && home.seen.isEmpty())
        // A server set a minute later is asked at once.
        app.dev.save(app.dev.load().copy(host = "murmur.example.com"))
        open()
        assertEquals("9.7.0", offered())
    }

    @Test fun theServerIsAskedOnceADay() {
        open(); open()
        time += DAY - 1; open()
        restart(); open()
        assertEquals("kept over a restart, too", 1, server.asked.size)
        assertEquals("9.7.0", offered())
        time += 1; open()
        assertEquals(2, server.asked.size)
        // A clock that was set back doesn't stop the checks.
        time -= 30 * DAY; open()
        assertEquals(3, server.asked.size)
    }

    @Test fun aServerThatIsAwayIsAskedAgainWithinTheHourAndKeepsTheOffer() {
        open()
        time += DAY; server.error = "network" to "The Murmur server can't be reached."
        open(); open()
        assertEquals(2, server.asked.size)
        assertEquals("9.7.0", offered())
        time += DAY / 24; open()
        assertEquals(3, server.asked.size)
        // A refused key is an answer.
        time += DAY / 24; server.error = "auth" to "The Murmur server refused your key."
        open(); time += DAY / 2; open()
        assertEquals(4, server.asked.size)
        assertEquals(setOf("9.7.0"), home.seen.map { offered(it) }.toSet())
    }

    @Test fun anotherServerIsAskedAtOnceAndTheOldOnesOfferGoes() {
        open()
        assertEquals("9.7.0", offered())
        app.dev.save(app.dev.load().copy(host = "other.example.com"))
        server.error = "network" to "The Murmur server can't be reached."
        open()
        assertEquals(2 to View.None, server.asked.size to updates.view)
        time += DAY / 24; server.error = null; server.version = "9.8.0"
        open()
        assertEquals("9.8.0", offered())
    }

    @Test fun aReleaseWithABadSignatureIsNotOffered() {
        server.refused = "the signature doesn't match"
        open()
        assertEquals(View.None, updates.view)
        assertTrue(home.seen.isEmpty())
    }

    // ---- questions ----

    @Test fun mobileDataIsAskedForWithTheSizeThatIsLeft() {
        mobileData(app, true)
        server.apk = ByteArray(1000)
        open(); press()
        assertEquals(1000L, home.mobile!!.first)
        assertEquals("no answer, no download", 0, server.downloads)
        assertEquals("9.7.0", offered())

        // Cut off half way: the next question is about the rest.
        server.error = "network" to "The Murmur server can't be reached."
        home.mobile!!.second(); idle()
        assertEquals(1, server.downloads)
        assertEquals("The Murmur server can't be reached.", updates.view.text)
        press()
        assertEquals(500L, home.mobile!!.first)
        server.error = null
        home.mobile!!.second(); idle()
        assertTrue(updates.view is View.Installing)

        // It is here now: nothing to ask.
        android.answer(PackageInstaller.STATUS_FAILURE_ABORTED)
        home.mobile = null
        press()
        assertEquals(null, home.mobile)
        assertTrue(updates.view is View.Installing)
    }

    @Test fun onWifiMobileDataIsNotMentioned() {
        open(); press()
        assertEquals(null, home.mobile)
        assertEquals(1, server.downloads)
    }

    @Test fun withoutAnyNetworkTheServerIsAwayAndNothingIsAsked() {
        open()
        // What Android says then: "metered", and no network.
        mobileData(app, true)
        shadowOf(app.getSystemService(ConnectivityManager::class.java)).setDefaultNetworkActive(false)
        server.error = "network" to "The Murmur server can't be reached."
        press()
        assertEquals(null, home.mobile)
        assertEquals("The Murmur server can't be reached.", updates.view.text)
    }

    @Test fun aDownloadThatEndsUpOnMobileDataStopsAndAsks() {
        server.apk = ByteArray(1000)
        val part = File(dir, "${sha(server.apk)}.part")
        // Seen while bytes come, or by the connection that broke.
        for (broken in listOf(false, true)) {
            mobileData(app, false); home.mobile = null
            server.error = if (broken) "network" to "The Murmur server can't be reached." else null
            server.during = { mobileData(app, true); if (!broken) it.onProgress(500) }
            open(); press()
            assertEquals("about the rest", 500L, home.mobile?.first)
            assertEquals("9.7.0", offered())
            assertTrue(part.isFile && android.committed.isEmpty())
        }
        // Said no; a later tap asks again, and a yes lets it go on.
        server.error = null; home.mobile = null
        server.during = { it.onProgress(700) }
        press()
        assertEquals(500L, home.mobile!!.first)
        home.mobile!!.second(); idle()
        assertEquals(1, android.committed.size)
    }

    @Test fun thePermissionIsAskedForAtTheTapAndARefusalIsNotTheEnd() {
        shadowOf(app.packageManager).setCanRequestPackageInstalls(false)
        open()
        assertEquals("not before the tap", 0, home.asksToInstall)
        press()
        assertEquals(1, home.asksToInstall)
        updates.answered(); open()
        assertEquals("Update needs your OK.", updates.view.lead)
        assertEquals(0, server.downloads)
        press()
        assertEquals(2, home.asksToInstall)

        // Allowed this time: it goes on by itself, also when Android ended the app meanwhile.
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        restart()
        updates.answered(); open()
        assertTrue(updates.view is View.Installing)
        assertEquals(2, home.asksToInstall)
    }

    @Test fun aPermissionGivenLaterBringsTheOfferBack() {
        shadowOf(app.packageManager).setCanRequestPackageInstalls(false)
        open(); press(); updates.answered(); open()
        assertTrue(updates.view is View.NotAllowed)
        shadowOf(app.packageManager).setCanRequestPackageInstalls(true)
        open()
        assertEquals("9.7.0", offered())
        assertEquals(0, server.downloads)
    }

    // ---- never while something runs ----

    @Test fun aTapDuringADictationWaitsForItsEnd() {
        app.dictationBusy.value = true
        open(); press()
        assertEquals("Installs after your dictation.", updates.view.text)
        later(30)
        assertTrue(android.sessions.isEmpty())
        app.dictationBusy.value = false; app.retrying.value = setOf(7)
        later()
        assertTrue("a retry is a dictation, too", updates.view is View.Waiting)
        app.retrying.value = emptySet()
        later()
        assertEquals(1, android.committed.size)
    }

    @Test fun aCallAndAModelComeFirstToo() {
        app.calls = CallJobs(app.callsStore, { error("unused") }, { error("unused") }, runner = {})
        app.calls.start(CallRequest("content://x/1", "rec-1.m4a", 0, "he"))
        app.importingModel = true; app.backupRunning = true
        open(); press()
        assertEquals("Installs after the call is transcribed.", updates.view.text)
        app.calls = CallJobs(app.callsStore, { error("unused") }, { error("unused") }, runner = {})
        later()
        assertEquals("Installs when the current task is done.", updates.view.text)
        app.importingModel = false
        later()
        assertTrue("a backup is still being restored", updates.view is View.Waiting)
        press()
        assertEquals("the person took it back", "9.7.0", offered())
        app.backupRunning = false
        later()
        assertTrue(android.committed.isEmpty())
    }

    /** D245: installing would kill it with the recording off its name. */
    @Test fun aTranscriptOnItsWayToSamsungComesFirst() {
        val go = java.util.concurrent.CountDownLatch(1)
        val real = dev.murmur.calls.SamsungRecorder(app)
        app.samsungSend = dev.murmur.calls.SamsungSend(
            java.io.File(app.filesDir, "samsung-test"),
            object : dev.murmur.calls.SamsungSend.Phone by real { override val blocker: String? get() { go.await(); return "stop" } },
        )
        val t = kotlin.concurrent.thread { runCatching { app.samsungSend.send(java.io.File("none"), emptyList()) } }
        while (!app.samsungSend.busy.value) Thread.sleep(5)
        open(); press()
        assertEquals("Installs when the current task is done.", updates.view.text)
        assertTrue(android.sessions.isEmpty())
        go.countDown(); t.join()
        later()
        assertEquals(1, android.committed.size)
    }

    @Test fun aDictationThatStartsBeforeTheAnswerTakesThePromptBack() {
        open(); press(); android.prompt()
        app.dictationBusy.value = true
        later()
        assertTrue("Android can't install it now", android.sessions.isEmpty())
        assertTrue(updates.view is View.Waiting)
        app.dictationBusy.value = false
        later()
        assertEquals(listOf(1, 2), android.committed)

        // One that starts while the file is copied is waited for as well.
        press()
        android.onFill = { app.dictationBusy.value = true }
        press()
        assertTrue(android.sessions.isEmpty() && android.committed.size == 2)
        assertTrue(updates.view is View.Waiting)
    }

    @Test fun thePromptOpensOnlyOverHome() {
        server.during = { updates.closed(home) }
        open(); press()
        later(60)
        assertTrue(updates.view is View.Waiting && android.committed.isEmpty())
        open()
        assertEquals(1, android.committed.size)
        // Left between the hand-over and the prompt.
        updates.closed(home)
        android.prompt()
        assertTrue(home.started.isEmpty() && android.sessions.isEmpty())
        open()
        assertEquals(2, android.committed.size)
    }

    @Test fun aQuestionLeftUnansweredCanBeBroughtBack() {
        open(); press(); android.prompt()
        updates.closed(home)
        later(60)
        // Home is in front for a moment after a "yes", too.
        open(); later(2)
        updates.closed(home); open(); later(2)
        assertTrue(updates.view is View.Installing)
        // Murmur's icon was tapped: the question is gone, the session isn't.
        later(5)
        assertEquals(listOf("Update is ready.", "Android still needs your yes.", "Update"), updates.view.run { listOf(lead, text, button) })
        assertEquals("it may be a yes that takes long", 1, android.sessions.size)
        open()
        assertTrue(updates.view is View.Unanswered)
        press(); android.prompt()
        assertEquals(2, home.started.size)
        assertEquals("the old one is over", listOf(2), android.sessions.keys.toList())
        assertEquals("no new download", 1, server.downloads)
        // Left again, and for good.
        later(700)
        assertEquals("9.7.0", offered())
        assertTrue(android.sessions.isEmpty())
    }

    @Test fun aPromptNobodyAnswersIsTakenBack() {
        open(); press(); android.prompt()
        later(700)
        assertEquals("9.7.0", offered())
        assertTrue(android.sessions.isEmpty())
    }

    // ---- cancel and failures ----

    @Test fun aDoubleTapOnUpdateIsNotACancel() {
        server.during = { time += 499; updates.press() }
        open(); press()
        assertTrue(updates.view is View.Installing)
        // The same when the file is here already.
        android.answer(PackageInstaller.STATUS_FAILURE_ABORTED)
        press(); updates.press(); idle()
        assertTrue(updates.view is View.Installing)
        time += 500; updates.press()
        assertEquals("9.7.0", offered())
    }

    @Test fun cancelStopsTheDownload() {
        server.during = { time += 500; updates.press() }
        open(); press()
        assertEquals("9.7.0", offered())
        assertTrue(android.committed.isEmpty())
        server.during = {}
        press()
        assertEquals(1, android.committed.size)
    }

    @Test fun cancelTakesAnInstallBack() {
        open(); press(); android.prompt()
        press()
        assertEquals("9.7.0", offered())
        assertTrue(android.sessions.isEmpty())
        // Also while the file is copied.
        android.onFill = { time += 500; updates.press() }
        press()
        assertEquals("9.7.0", offered())
        assertTrue(android.sessions.isEmpty() && android.committed.size == 1)
    }

    @Test fun aChangedFileIsNeverHandedOver() {
        server.onDisk = "something else".toByteArray()
        open(); press()
        assertEquals("Update failed.", updates.view.lead)
        assertEquals(FakeUpdateCalls.CHANGED, updates.view.text)
        assertTrue(android.sessions.isEmpty() && android.committed.isEmpty())
        assertFalse("loaded again next time", apk.exists())
        server.onDisk = null
        press()
        assertEquals(1, android.committed.size)
    }

    @Test fun aCopyThatFailsKeepsTheDownloadAndItsWordsGoToTheLog() {
        server.copyFails = "could not hand the file over: No space left on device (os error 28)"
        app.dev.debugLog = true
        open(); press()
        assertEquals("Android didn't take it.", updates.view.text)
        // The log has a thread of its own.
        val logged = { ShadowLog.getLogs().any { "os error 28" in it.msg } }
        repeat(200) { if (!logged()) Thread.sleep(10) }
        assertTrue(logged())
        assertTrue(apk.isFile && android.sessions.isEmpty())
        // The next try checks it again, and downloads nothing.
        server.copyFails = null; server.onDisk = "something else".toByteArray()
        press()
        assertEquals(FakeUpdateCalls.CHANGED, updates.view.text)
        assertEquals(1, server.downloads)
        assertFalse(apk.exists())
    }

    @Test fun aFailureStaysAndCanBeTriedAgain() {
        open()
        server.error = "network" to "The Murmur server can't be reached."
        press(); open()
        assertEquals("Try again", updates.view.button)
        server.error = null
        press()
        assertEquals(1, android.committed.size)
    }

    @Test fun aReleaseThatWasReplacedIsOfferedInstead() {
        open()
        server.error = "not_found" to "The Murmur server no longer has this version."
        server.during = { server.version = "9.8.0"; server.apk = "an apk of 9.8.0".toByteArray() }
        val calls = object : AppUpdates.Calls by server {
            override fun download(server: String, file: String, dest: String, part: String, listener: ServerLibraryNative.Listener) =
                this@AppUpdatesTest.server.download(server, file, dest, part, listener).also { this@AppUpdatesTest.server.error = null }
        }
        updates = AppUpdates(app, calls, android, { it() }, { time })
        open(); press()
        assertEquals("9.8.0", offered())
        assertEquals("the old half is gone", listOf("update.json"), dir.list()!!.toList())
    }

    @Test fun aFullPhoneSaysSo() {
        server.size = 1L shl 60
        open(); press()
        assertEquals("There isn't enough space on this phone.", updates.view.text)
        assertEquals(0, server.downloads)
    }

    @Test fun whatAndroidRefusesIsSaidInOneLine() {
        open()
        for ((status, line) in listOf(
            PackageInstaller.STATUS_FAILURE_STORAGE to "There isn't enough space on this phone.",
            PackageInstaller.STATUS_FAILURE_CONFLICT to "This Murmur has another signing key, so it can't update here.",
            PackageInstaller.STATUS_FAILURE_INVALID to "Android didn't take it.",
        )) {
            press(); android.answer(status)
            assertEquals(line, updates.view.text)
            assertTrue(android.sessions.isEmpty())
        }
    }

    // ---- what stays on the phone ----

    @Test fun anInstalledVersionLeavesNothing() {
        open(); press()
        assertTrue(apk.isFile)
        // The new version starts: the kept answer is its own version now.
        server.version = null; server.kept = null
        restart(); open()
        assertEquals(View.None, updates.view)
        assertEquals(listOf("update.json"), dir.list()!!.toList())
        assertTrue("and no session", android.sessions.isEmpty())
    }

    @Test fun aDownloadIsKeptForADay() {
        open(); press(); android.answer(PackageInstaller.STATUS_FAILURE_ABORTED)
        apk.setLastModified(time)
        time += DAY - 1; open()
        assertTrue(apk.isFile)
        time += 1; open()
        assertFalse(apk.exists())
        assertEquals("9.7.0", offered())
    }

    @Test fun whoNeverOpensHomeKeepsNothingEither() {
        dir.mkdirs()
        fun files(vararg names: String) = names.forEach { File(dir, it).apply { writeText("x"); setLastModified(time) } }
        files("update.json", "old.apk", "old.part")
        time += DAY; files("new.apk")
        updates.sweep()
        assertEquals(setOf("update.json", "new.apk"), dir.list()!!.toSet())
        // Android has replaced the app; a reboot says nothing about that.
        app.updates = updates
        BootReceiver().onReceive(app, Intent(Intent.ACTION_BOOT_COMPLETED))
        assertTrue(File(dir, "new.apk").isFile)
        BootReceiver().onReceive(app, Intent(Intent.ACTION_MY_PACKAGE_REPLACED))
        assertEquals(listOf("update.json"), dir.list()!!.toList())
    }

    // ---- Android's installer itself ----

    @Test fun aSessionHoldsWhatWasWrittenAndPassesTheAnswerOn() {
        val real = AndroidInstaller(app)
        val installer = app.packageManager.packageInstaller
        assertTrue(runCatching { real.fill(3) { error("not the signed file") } }.isFailure)
        assertTrue("nothing to install is left", installer.mySessions.isEmpty())

        val id = real.fill(3) { it.write(byteArrayOf(1, 2, 3)) }
        assertEquals(app.packageName, installer.mySessions.single().appPackageName)
        val got = ArrayList<Pair<Int, String?>>()
        real.commit(id) { status, prompt, _ -> got += status to prompt?.action }
        val status = Intent("dev.murmur.APP_UPDATE_STATUS").setPackage(app.packageName)
            .putExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_PENDING_USER_ACTION)
            .putExtra(Intent.EXTRA_INTENT, Intent(FakeInstaller.PROMPT))
        idle(); got.clear() // Robolectric installs it at once
        app.sendBroadcast(status); idle()
        assertEquals(PackageInstaller.STATUS_PENDING_USER_ACTION to FakeInstaller.PROMPT, got.single())
        real.abandon(id)
        app.sendBroadcast(status); idle()
        assertEquals("nobody listens any more", 1, got.size)
    }

    private companion object { const val DAY = 86_400_000L }
}
