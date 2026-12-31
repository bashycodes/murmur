package dev.murmur.service

import dev.murmur.learn.Anchors
import dev.murmur.learn.EditLearning
import dev.murmur.learn.EditWatch
import dev.murmur.learn.FieldRead
import dev.murmur.learn.runWatch
import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.ComponentCallbacks2
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.os.VibrationEffect
import android.os.Vibrator
import android.provider.Settings
import android.util.Log
import android.widget.Toast
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.assistant.Assistant
import dev.murmur.bubble.BubbleButton
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePresence
import dev.murmur.bubble.BubbleStatus
import dev.murmur.bubble.PreviewContent
import dev.murmur.bubble.ShakeDetector
import dev.murmur.bubble.BubbleUi
import dev.murmur.bubble.BubbleView
import dev.murmur.bubble.ErrorTap
import dev.murmur.bubble.ModeWheel
import dev.murmur.bubble.WheelContent
import dev.murmur.bubble.WheelItem
import dev.murmur.core.CommitResult
import dev.murmur.core.FieldContext
import dev.murmur.core.NativeMurmurCore
import dev.murmur.core.CommitStatus
import dev.murmur.data.Functions
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn
import dev.murmur.data.HistoryRow
import dev.murmur.data.LanguageDefault
import dev.murmur.data.LanguageDefault.Resolved
import dev.murmur.data.PhoneFallback
import dev.murmur.data.SettingsPages
import dev.murmur.health.AccessibilityHealth
import dev.murmur.session.DictationController
import dev.murmur.session.DictationHint
import dev.murmur.session.DictationState
import dev.murmur.session.FeedbackEvent
import dev.murmur.ui.MainActivity
import dev.murmur.ui.EnginesActivity
import dev.murmur.ui.FunctionsPage
import dev.murmur.ui.SettingsActivity
import dev.murmur.ui.SetupEntry
import dev.murmur.audio.AudioSwitch
import dev.murmur.audio.MicRecorder
import dev.murmur.audio.WavAudioSource
import dev.murmur.debug.DebugWav
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Service hosting the bubble, recorder and warm engine.
 * Starts as `specialUse` (callers use startForegroundService), then leaves the foreground while idle:
 * the bound accessibility service keeps the process alive, so no idle notification. Promotes to
 * `microphone|specialUse` on the touch or entry that starts recording (an overlay touch is a while-in-use
 * exemption on Android 14+) and leaves the foreground again once the run ends. While accessibility needs
 * repair nothing holds the process, so it stays in the foreground with the repair notification.
 */
class MurmurService : Service() {
    companion object {
        const val ACTION_SHOW = "dev.murmur.action.SHOW"
        /** Settings → Bubble: "Hide for 15 minutes". */
        const val ACTION_SNOOZE = "dev.murmur.action.SNOOZE"
        const val ACTION_UNSNOOZE = "dev.murmur.action.UNSNOOZE"
        const val ACTION_STOP = "dev.murmur.action.STOP"
        /** Tap on the "Dictation not inserted" notification: copy that text. */
        const val ACTION_COPY_UNSENT = "dev.murmur.action.COPY_UNSENT"
        /**
         * History → "Insert with the bubble": arm the bubble's ✓ insert with history row
         * [EXTRA_HISTORY_ID] (the text is read here from the store, never carried in the intent).
         */
        const val ACTION_OFFER_INSERT = "dev.murmur.action.OFFER_INSERT"
        const val EXTRA_HISTORY_ID = "history_id"
        /**
         * D35 History → "Retry with current settings": transcribe row [EXTRA_HISTORY_ID]'s kept
         * recording again with the settings active now. The result becomes the row's newest
         * version; nothing is inserted.
         */
        const val ACTION_RETRY = "dev.murmur.action.RETRY"
        /**
         * Plugins: record a hands-free dictation for plugin [EXTRA_PLUGIN_ID] (or stop the one
         * recording). Sent by the plugin editor's Test run; the mode wheel calls the same entry.
         */
        const val ACTION_RUN_PLUGIN = "dev.murmur.action.RUN_PLUGIN"
        /** D208: the plugin Live Update's Retry: the failed card's Send again. */
        const val ACTION_PLUGIN_RETRY = "dev.murmur.action.PLUGIN_RETRY"
        const val EXTRA_PLUGIN_ID = "plugin_id"
        /** D166 "Murmur: dictate": start a tap dictation, or stop the one recording, as a tap on the bubble does. */
        const val ACTION_DICTATE = "dev.murmur.action.DICTATE"
        /** D163 the text selection menu's "Read aloud": read [EXTRA_TEXT] with the Speaking card, as the wheel does. */
        const val ACTION_READ_ALOUD = "dev.murmur.action.READ_ALOUD"
        const val READ_BUSY = "Murmur is busy. Try again when it's done."
        /** D157 automation: run [EXTRA_PLUGIN_ID] on this text instead of recording; [EXTRA_APP] labels the body's `app`. */
        const val EXTRA_TEXT = "text"
        const val EXTRA_APP = "app"
        /** D157: the run came from an automation app (a speaking one is refused while locked). */
        const val EXTRA_AUTOMATION = "automation"
        private const val NOTIF_ANSWER_ID = 3103
        private const val CHANNEL_SERVICE = "murmur_service"
        private const val CHANNEL_LIMIT = "murmur_session_limit"
        const val CHANNEL_STATUS = "murmur_status"
        private const val NOTIF_ID = 1001
        private const val NOTIF_LIMIT_ID = 3001
        private const val NOTIF_SNOOZE_ID = 789
        private const val NOTIF_UNSENT_ID = 3002
        private const val NOTIF_PLUGIN_ID = 3104
        private const val HEALTH_TICK_MS = 15_000L
        /** D211: the Contacts-not-allowed row's detail line. */
        const val OPENS_SETTINGS = "Opens settings"

        /** For the a11y-side watchdog (same process). */
        @Volatile var running = false; private set

        /**
         * The last microphone promotion: true = the service holds the microphone type, false =
         * Android refused it, null = not tried yet. A plugin shortcut stays on screen until it is
         * set (PluginTrampolineActivity), so the promotion happens while the app is visible.
         */
        @Volatile var micPromotion: Boolean? = null

        const val SELECTION_CUT = "Only the first 10,000 characters of the selection are used"
        /** Recording now (a tap on the Quick Settings tile stops it); Processing is not. */
        @Volatile var recording = false; private set
        /** D176: what is on: a run, or a card (the assistant's trampoline stays over the keyguard meanwhile). */
        @Volatile var onScreen = OnScreen.NONE; internal set
        /**
         * D176: the trampoline over the keyguard went away: the bubble no longer shows over the lock screen (D179). Still
         * locked (screen off, Back, time up): a recording ends as ✓ ends it, kept (D179), and the card it held up is hidden,
         * so the next wake shows only the lock screen.
         */
        const val ACTION_LOCK_LEFT = "dev.murmur.action.LOCK_LEFT"
        /** D176: the run comes from the assistant over the lock screen (this service is not exported). */
        const val EXTRA_ASSISTANT = "assistant"

        const val MIC_REFUSED = "Android didn't let Murmur use the microphone. Open Murmur, then try again."
        const val SHOW_NOW = "Show now"
        /** Dictations before someone who never held the bubble is told what a hold does. */
        private const val HOLD_HINT_AFTER = 3
        /** A second tap this soon after the one that starts a recording belongs to it. */
        private const val DOUBLE_TAP_MS = 500L
        private const val COPY_DELAY_MS = 2000L
        const val COPY_AUTOHIDE_MS = 5000L

        /**
         * D179: a lock-screen run whose cover already went (screen off before the start reached the service,
         * e.g. a cold start): start nothing, so nothing records on a dark locked phone.
         */
        internal fun lockRunGone(assistant: Boolean, locked: Boolean, overLockScreen: Boolean) = assistant && locked && !overLockScreen
        private const val TAG = "MurmurService"
    }

    enum class OnScreen { NONE, RUN, CARD }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = MurmurApp.of(this)
    private lateinit var controller: DictationController
    /** The mic, or (debug builds, one dictation) a WAV armed by [playDebugWav]. */
    private val audio = AudioSwitch(MicRecorder())
    private lateinit var overlay: BubbleOverlay
    private val bubble = BubbleListener()
    private val showCopy = MutableStateFlow(false)
    @Volatile private var lastText: String? = null
    /** The newest dictation that did not go in, until copied (never lose a dictation). */
    @Volatile private var unsentText: String? = null
    /** D176: the last run started by an intent came from the assistant over the lock screen. */
    @Volatile private var assistantRun = false
    private var copyJob: Job? = null
    private val cues = CuePlayer()
    private var micPromoted = false
    /** In the foreground now (startForeground held, its notification up). */
    private var foreground = false
    private lateinit var presence: BubblePresence
    private val repair = MutableStateFlow(false)
    private var health = AccessibilityHealth.Status.OK
    private val healthGate = AccessibilityHealth.ChangeGate(health)
    private val shake = ShakeDetector()
    private var shakeRegistered = false
    /** D21: insertion status + steps of the current dictation (all its text runs), for the debug log. */
    private val insertSteps = java.util.Collections.synchronizedList(ArrayList<String>())
    /** Learn from my edits: the one running field watch, and its "a new dictation started" flag. */
    private var learnJob: Job? = null
    @Volatile private var learnStop: java.util.concurrent.atomic.AtomicBoolean? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        createChannels()
        if (!promote(withMic = false)) { stopSelf(); return }
        running = true
        app.bubbleStatus.value = BubbleStatus(running = true)
        scope.launch(Dispatchers.Default) { cues.prepare() }
        controller = DictationController(
            scope = scope, audio = audio, host = Host(),
            core = { app.engine.current() }, commitDispatcher = Dispatchers.Default,
            cap = app.settings.load().sessionCap(), now = SystemClock::elapsedRealtime,
            // `start_session` can connect to the server (TCP + TLS + hello): never on Main.
            startDispatcher = Dispatchers.IO,
            // D55: record while the phone's speech model loads, transcribe it there once loaded.
            loadWait = { app.engine.loadWait() },
        )
        presence = BubblePresence(scope) { app.settings.load().shrinkBubble }
        presence.onTimeUp = { overlay.closeHideCard() }
        // However it ends: the time, a shake, the card or the notification. Also one left by a process that died.
        scope.launch {
            presence.presence.map { it.snoozed }.distinctUntilChanged().collect { hidden ->
                if (!hidden) { app.bubbleStatus.update { it.copy(snoozedUntilMs = null) }; cancelSnoozeNotification() }
            }
        }
        scope.launch { repair.collect { r -> app.bubbleStatus.update { it.copy(repair = r) } } }
        overlay = BubbleOverlay(this, app.settings.bubblePosition, bubble, { snooze(card = true) }, { e, m -> app.debugLog.event(e, m) }, bubble)
        app.engine.ensureLoaded()
        scope.launch { app.fieldFocus.collect { controller.onFieldFocusChanged(it != null) } }
        scope.launch { app.keyboardTop.collect { overlay.setKeyboardTop(it) } }
        scope.launch {
            controller.state.collect {
                presence.onState(it)
                app.dictationBusy.value = it is DictationState.Recording || it is DictationState.Processing
                recording = it is DictationState.Recording
            }
        }
        scope.launch {
            combine(controller.state, showCopy) { s, c ->
                when {
                    s is DictationState.Recording || s is DictationState.Processing -> OnScreen.RUN
                    c || s is DictationState.Error -> OnScreen.CARD
                    else -> OnScreen.NONE
                }
            }.collect { onScreen = it }
        }
        scope.launch {
            // "Bubble size" and "Shrink to a dot" ride along with repair, so either applies to the live bubble at once.
            // Our own screens in front ride along too: no resting bubble over them (OwnScreens). An Error
            // raised meanwhile stays in the state, so leaving the app shows it unless it timed out.
            // "Show the bubble: Everywhere" rides along with it: the resting bubble over any allowed app.
            val place = combine(app.ownScreens.front.map { it.hidesBubble }, app.bubbleAnywhere, FrontApp.now.map { it.bubbleAllowed }, ::Triple)
            val repairAndLook = combine(repair, app.settings.bubbleScale, app.settings.shrinkToDot, place) { r, scale, dot, pl ->
                Look(r, scale, dot, pl.first, pl.second, pl.third)
            }
            combine(controller.state, controller.level, showCopy, presence.presence, repairAndLook) { s, l, c, p, look ->
                val hidden = presence.hidden(s, look.ownScreen, look.anywhere, look.allowed)
                bubbleHidden = hidden != null
                noteHidden(s, hidden)
                BubbleUi(
                    // With no field the bubble rests as the minimised dot until touched.
                    s, c && s == DictationState.Ready, l, minimized = !p.dragged && (p.minimized || (s == DictationState.Idle && look.anywhere)), repair = look.repair, visible = hidden == null,
                    scale = look.scale, dot = look.dot,
                )
            }.collect { if (::overlay.isInitialized) overlay.render(it) }
        }
        scope.launch {
            combine(controller.state, controller.partial, controller.hint, presence.presence, controller.route) { s, p, h, _, r ->
                val usual = when (speechPlace()) { Engine.DEVICE -> "local"; Engine.SERVER -> "remote"; Engine.OPENROUTER -> "cloud"; else -> null }
                val route = dev.murmur.bubble.RouteLabel.of(r, usual) { id -> if (id == dev.murmur.data.OpenRouter.ID) dev.murmur.data.OpenRouter.NAME else null }
                PreviewContent.line(s, p, h, app.settings.load().livePreview, route)
                    ?: PreviewContent.Line(getString(R.string.toast_paste_failed_tap), dim = false)
                        .takeIf { (s as? DictationState.Error)?.kind is DictationState.ErrorKind.FailedToPaste }
            }.collect { overlay.renderPreview(it) }
        }
        scope.launch {
            // D211: two or more contacts for a spoken name: the pick list beside the bubble; a tap fills the field in.
            // No Contacts permission: one row that opens Murmur's settings page.
            controller.state.map { s -> ((s as? DictationState.Error)?.kind as? DictationState.ErrorKind.PluginConfirm)?.takeIf { it.pick?.let(PreviewContent::listed) == true } }
                .distinctUntilChanged().collect { k ->
                    val p = k?.pick
                    when {
                        k == null || p == null -> overlay.hidePick()
                        p.denied -> overlay.showPick("SEND TO ${k.name.uppercase()}?", listOf(PreviewContent.noContact(p) to OPENS_SETTINGS), {
                            controller.dismissError()
                            Assistant.open(this@MurmurService, Intent(android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS, android.net.Uri.fromParts("package", packageName, null)))
                        }, controller::dismissError)
                        else -> overlay.showPick(PreviewContent.whichContact(p).uppercase(), p.matches.map { it.name to "+${it.phone}" }, controller::pickContact, controller::dismissError)
                    }
                }
        }
        scope.launch {
            while (true) { checkHealth(); updateShakeListener(); delay(HEALTH_TICK_MS) }
        }
        registerReceiver(screenReceiver, IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON); addAction(Intent.ACTION_SCREEN_OFF); addAction(Intent.ACTION_USER_PRESENT)
        }, RECEIVER_NOT_EXPORTED)
        updateShakeListener()
        // A "still loading" bubble goes back to normal (or shows the real error) once the engine settles.
        scope.launch {
            app.engine.state.collect { e ->
                when (e) {
                    is dev.murmur.EngineHolder.State.Ready -> controller.engineSettled(failure = null)
                    is dev.murmur.EngineHolder.State.Failed -> controller.engineSettled(failure = e.message)
                    else -> Unit
                }
            }
        }
        // D208: a plugin run's Live Update (Sending → Sent, or the failure with Retry).
        scope.launch {
            var last: LiveUpdates.Plugin? = null
            combine(controller.state, controller.hint) { st, h -> LiveUpdates.pluginPhase(st, h, last) }.distinctUntilChanged().collect { p ->
                when {
                    p != null -> LiveUpdates.post(this@MurmurService, NOTIF_PLUGIN_ID, LiveUpdates.plugin(this@MurmurService, p, pluginRetryIntent()))
                    last !is LiveUpdates.Plugin.Sent -> runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_PLUGIN_ID) } // Sent times out by itself
                }
                last = p ?: last.takeIf { it is LiveUpdates.Plugin.Sent }
            }
        }
        // After the first health check above (it ran inside its launch, as the scope is Main.immediate), so a broken
        // accessibility keeps the foreground it started with.
        scope.launch { controller.state.collect { syncForeground() } }
        scope.launch {
            controller.state.collect { s ->
                if (errorListed != null && errorListed !== s) { errorListed = null; overlay.hidePick() }
                if (s is DictationState.Error && s.kind == DictationState.ErrorKind.FailedToTranscribe) toast(R.string.toast_transcribe_failed)
                if (s is DictationState.Error && s.kind is DictationState.ErrorKind.EngineUnavailable) toast(s.kind.message)
                if (s is DictationState.Error && s.kind is DictationState.ErrorKind.CommandFailed) toast(s.kind.message)
                if (s is DictationState.Error && s.kind == DictationState.ErrorKind.MicUnavailable) toast(R.string.toast_mic_unavailable)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // An idle service is out of the foreground, but a startForegroundService (boot, every accessibility connect)
        // still owes a startForeground within seconds; the caller passed the background-start check, so it is allowed.
        if (!foreground) promote(withMic = false)
        // A run started here is Recording already (DictationController.start is synchronous), so this drops only an idle one.
        return handleStart(intent).also { syncForeground() }
    }

    private fun handleStart(intent: Intent?): Int {
        if (intent?.action == ACTION_STOP) { // also without the overlay permission
            app.settings.serviceStoppedByUser = true
            if (::controller.isInitialized) controller.cancel() // before its engine goes
            app.engine.unload()
            stopSelf()
            return START_NOT_STICKY
        }
        if (!Settings.canDrawOverlays(this)) {
            toast(R.string.toast_no_overlay)
            stopSelf()
            return START_NOT_STICKY
        }
        if (!::controller.isInitialized) return START_NOT_STICKY
        when (intent?.action) {
            ACTION_SNOOZE -> snooze(card = false)
            ACTION_UNSNOOZE -> showNow()
            ACTION_COPY_UNSENT -> {
                unsentText?.let { copySensitive(it); toast(R.string.toast_copied) }
                unsentText = null
                runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_UNSENT_ID) }
                return START_STICKY
            }
            ACTION_OFFER_INSERT -> {
                val id = intent?.getLongExtra(EXTRA_HISTORY_ID, -1) ?: -1
                scope.launch {
                    val text = withContext(Dispatchers.IO) {
                        runCatching { app.history.recent().firstOrNull { it.id == id } }.getOrNull()
                    }?.let(dev.murmur.data.HistoryPages::copyText)
                    val armed = text != null && controller.offerInsert(text)
                    if (armed) offeredRow = CompletableDeferred(id)
                    toast(if (armed) R.string.toast_offer_insert else R.string.toast_offer_insert_busy)
                }
                return START_STICKY
            }
            ACTION_PLUGIN_RETRY -> {
                controller.resendPlugin()
                return START_STICKY
            }
            ACTION_RETRY -> {
                retry(intent?.getLongExtra(EXTRA_HISTORY_ID, -1) ?: -1)
                return START_STICKY
            }
            ACTION_RUN_PLUGIN -> {
                overlay.attach() // a "Tap to run" tap may be the cold start
                app.settings.serviceStoppedByUser = false // which was a tap, and the bubble shows
                assistantRun = intent?.getBooleanExtra(EXTRA_ASSISTANT, false) == true
                if (lockRunGone(assistantRun, isLocked(), Assistant.overLockScreen())) return START_STICKY
                overlay.showOverLockScreen(assistantRun && Assistant.overLockScreen())
                val id = intent?.getStringExtra(EXTRA_PLUGIN_ID).orEmpty()
                val app = intent?.getStringExtra(EXTRA_APP)
                val text = intent?.getStringExtra(EXTRA_TEXT)
                val automation = intent?.getBooleanExtra(EXTRA_AUTOMATION, false) == true
                if (!dev.murmur.automation.Automation.mayRun(automation, text, isLocked())) {
                    Log.i(TAG, "automation: speaking run refused while locked")
                    return START_STICKY
                }
                if (text != null) controller.runPluginText(id, text, app.orEmpty()) else startPlugin(id, app)
                return START_STICKY
            }
            ACTION_DICTATE -> {
                overlay.attach() // the entry may be the cold start
                assistantRun = intent?.getBooleanExtra(EXTRA_ASSISTANT, false) == true
                if (lockRunGone(assistantRun, isLocked(), Assistant.overLockScreen())) return START_STICKY
                overlay.showOverLockScreen(assistantRun && Assistant.overLockScreen())
                dictate()
                return START_STICKY
            }
            ACTION_LOCK_LEFT -> {
                overlay.showOverLockScreen(false)
                // D179: screen off (the power key) or Back while locked ends the recording as ✓ does: the dictation is kept.
                if (isLocked()) { controller.release(); showCopy.value = false; if (controller.state.value is DictationState.Error) controller.dismissError() }
                else if (showCopy.value) autohideCopy() // unlocked: the card held over the lock screen times out as usual
                return START_STICKY
            }
            ACTION_READ_ALOUD -> {
                overlay.attach() // the first read may be the cold start
                val text = intent?.getStringExtra(EXTRA_TEXT).orEmpty()
                if (text.isNotBlank() && !controller.readAloud(text)) toast(READ_BUSY)
                return START_STICKY
            }
            DebugWav.ACTION -> {
                // Compile-time false in release: the branch is dead code there and no receiver sends it.
                if (dev.murmur.BuildConfig.DEBUG) playDebugWav(intent)
                return START_STICKY
            }
            else -> app.settings.serviceStoppedByUser = false
        }
        overlay.attach()
        checkHealth()
        return START_STICKY
    }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        if (::overlay.isInitialized) overlay.refit()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        @Suppress("DEPRECATION")
        val low = level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW && level != ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN
        if (low && ::controller.isInitialized && controller.state.value !is DictationState.Recording &&
            controller.state.value !is DictationState.Processing
        ) app.engine.unload()
    }

    override fun onDestroy() {
        running = false
        app.bubbleStatus.value = BubbleStatus()
        cancelSnoozeNotification()
        micPromotion = null
        recording = false
        onScreen = OnScreen.NONE
        runCatching { unregisterReceiver(screenReceiver) }
        unregisterShake()
        if (::controller.isInitialized) controller.cancel()
        app.dictationBusy.value = false
        if (::overlay.isInitialized) overlay.detach()
        cues.release()
        speech.stop()
        scope.cancel()
        // A pre-warm or a retry may have asked for the engine since ACTION_STOP.
        app.engine.letGo()
        super.onDestroy()
    }

    // ---- foreground ----

    private fun hasMic() = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    /** FGS types: `specialUse` exists from API 34; on 33 the host runs untyped and adds `microphone` when recording. */
    private fun promote(withMic: Boolean): Boolean {
        val special = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0
        val want = if (withMic && hasMic()) special or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else special
        fun start(type: Int) =
            if (type == 0) startForeground(NOTIF_ID, serviceNotification()) else startForeground(NOTIF_ID, serviceNotification(), type)
        return try {
            start(want)
            foreground = true
            micPromoted = want and ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE != 0
            if (withMic) micPromotion = micPromoted
            true
        } catch (e: Exception) { // ForegroundServiceStartNotAllowedException / SecurityException
            Log.w(TAG, "startForeground($want) refused", e)
            if (withMic) micPromotion = false
            if (want != special) runCatching { start(special) }.isSuccess.also { if (it) foreground = true } else false
        }
    }

    private fun createChannels() {
        val nm = getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL_SERVICE, getString(R.string.notif_channel_service), NotificationManager.IMPORTANCE_LOW).apply {
                description = getString(R.string.notif_channel_service_desc); setShowBadge(false)
            },
        )
        nm.createNotificationChannel(NotificationChannel(CHANNEL_LIMIT, getString(R.string.notif_channel_limit), NotificationManager.IMPORTANCE_HIGH))
        nm.createNotificationChannel(NotificationChannel(CHANNEL_STATUS, getString(R.string.notif_channel_status), NotificationManager.IMPORTANCE_DEFAULT))
        LiveUpdates.createChannel(this)
    }

    private fun pluginRetryIntent() = PendingIntent.getService(
        this, 0, Intent(this, MurmurService::class.java).setAction(ACTION_PLUGIN_RETRY), PendingIntent.FLAG_IMMUTABLE,
    )

    private fun openAppIntent() = opens(Intent(this, MainActivity::class.java))

    private fun opens(page: Intent) = PendingIntent.getActivity(this, 0, page, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)

    private fun serviceNotification(): Notification = Notification.Builder(this, CHANNEL_SERVICE)
        .setContentTitle(getString(R.string.notif_title))
        .setContentText(
            getString(
                when (health) {
                    AccessibilityHealth.Status.GHOST -> R.string.notif_text_ghost
                    AccessibilityHealth.Status.DISABLED -> R.string.notif_text_a11y_off
                    // Healthy, it is up only for a run (syncForeground): say what the run is doing.
                    else -> if (::controller.isInitialized && controller.state.value is DictationState.Processing) R.string.notif_text_processing else R.string.notif_text
                },
            ),
        )
        .setSmallIcon(R.drawable.ic_stat_murmur)
        .setOngoing(true)
        .setContentIntent(if (needsRepair(health)) opens(SetupEntry.finishIntent(this)) else openAppIntent())
        .build()

    private fun limitNotification() {
        val n = Notification.Builder(this, CHANNEL_LIMIT)
            .setContentTitle(app.settings.load().capMinutes.let { resources.getQuantityString(R.plurals.notif_limit_open_title, it, it) })
            .setContentText(getString(R.string.notif_limit_open_text))
            .setSmallIcon(R.drawable.ic_stat_murmur)
            .setAutoCancel(true)
            // The page with "Longest dictation".
            .setContentIntent(opens(SettingsActivity.intent(this, SettingsPages.Page.ADVANCED)))
            .build()
        runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_LIMIT_ID, n) }
    }

    private fun autohideCopy() {
        copyJob?.cancel()
        copyJob = scope.launch { delay(COPY_AUTOHIDE_MS); showCopy.value = false }
    }

    private fun isLocked() = getSystemService(KeyguardManager::class.java)?.isKeyguardLocked ?: true

    /** D157: a plugin answer held back on the lock screen; the lock screen sees only the public line. */
    private fun answerWaitsNotification(name: String) {
        fun base() = Notification.Builder(this, CHANNEL_STATUS).setSmallIcon(R.drawable.ic_stat_murmur)
        val n = base()
            .setContentTitle(getString(R.string.automation_answer_title, name))
            .setContentText(getString(R.string.automation_answer_text))
            .setVisibility(Notification.VISIBILITY_PRIVATE)
            .setPublicVersion(base().setContentTitle(getString(R.string.automation_answer_public)).build())
            .setAutoCancel(true)
            .setContentIntent(openAppIntent())
            .build()
        runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_ANSWER_ID, n) }
    }

    /** Tap-to-copy notification for a dictation that did not go in; text only on tap (lock screen). */
    private fun unsentNotification(text: String, outcome: String) {
        unsentText = text
        val n = Notification.Builder(this, CHANNEL_STATUS)
            .setContentTitle(dev.murmur.session.NotInsertedNotice.TITLE)
            .setContentText(dev.murmur.session.NotInsertedNotice.text(outcome, text))
            .setSmallIcon(R.drawable.ic_stat_murmur)
            .setAutoCancel(true)
            .setContentIntent(
                PendingIntent.getService(
                    this, 2, Intent(this, MurmurService::class.java).setAction(ACTION_COPY_UNSENT),
                    PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                ),
            )
            .build()
        runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_UNSENT_ID, n) }
    }

    // ---- health, snooze, shake ----

    /** 15 s tick: ghost / disabled accessibility → Repair bubble + notification text. */
    private fun checkHealth() {
        val h = app.accessibilityHealth()
        if (!healthGate.changed(h)) return // unchanged: no notification re-post, no bubble relayout
        health = h
        presence.repair = needsRepair(h)
        repair.value = needsRepair(h)
        Log.i(TAG, "accessibility health: $h")
        app.debugLog.event("a11y_health", h.name)
        if (foreground) runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_ID, serviceNotification()) }
        syncForeground()
    }

    private fun needsRepair(h: AccessibilityHealth.Status) = h == AccessibilityHealth.Status.GHOST || h == AccessibilityHealth.Status.DISABLED

    /**
     * Foreground only while it is needed: a run (Recording / Processing) or an accessibility that needs repair.
     * Idle and healthy: leave it (no notification); the next run promotes again, as the first one does.
     */
    private fun syncForeground() {
        if (!::controller.isInitialized) return
        val s = controller.state.value
        val busy = s is DictationState.Recording || s is DictationState.Processing
        val repair = needsRepair(health)
        when {
            // The run promoted itself (beforeStart / onRecordingActive); keep its text current (Listening → Processing).
            busy -> if (foreground) runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_ID, serviceNotification()) }
            repair -> if (!foreground) promote(withMic = false)
            foreground -> {
                stopForeground(STOP_FOREGROUND_REMOVE)
                foreground = false
                micPromoted = false
                micPromotion = null // the next shortcut / automation run waits for (or asks for) the promotion again
            }
        }
    }

    /** [card]: say so where the bubble was; the page that asked says it itself, and may ask at any time. */
    private fun snooze(card: Boolean): Boolean {
        if (!presence.snooze(asked = !card)) return false
        val until = System.currentTimeMillis() + BubblePresence.SNOOZE_MS
        app.bubbleStatus.update { it.copy(snoozedUntilMs = until) }
        haptic(VibrationEffect.EFFECT_CLICK)
        updateShakeListener()
        // Registered only with the setting on and a sensor in the phone: else a shake would not help.
        val shakes = shakeRegistered
        val show = PendingIntent.getService(
            this, 1, Intent(this, MurmurService::class.java).setAction(ACTION_UNSNOOZE),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = Notification.Builder(this, CHANNEL_STATUS)
            .setContentTitle(getString(R.string.notif_hidden_title, android.text.format.DateFormat.getTimeFormat(this).format(java.util.Date(until))))
            .setContentText(getString(if (shakes) R.string.notif_hidden_text else R.string.notif_hidden_text_no_shake))
            .setSmallIcon(R.drawable.ic_stat_murmur)
            .setAutoCancel(true)
            .setTimeoutAfter(BubblePresence.SNOOZE_MS)
            .setContentIntent(show)
            .addAction(Notification.Action.Builder(null, SHOW_NOW, show).build())
            .build()
        runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_SNOOZE_ID, n) }
        if (!card) return true
        val front = FrontApp.now.value
        val pkg = front.pkg?.takeIf { dev.murmur.policy.BubbleVisibilityPolicy.canHideIn(it, front.home, packageName, app.settings.load().userDenylist) }
        val name = pkg?.let(::appName)
        overlay.showHideCard("Hidden for 15 minutes.", "Shake to bring it back.".takeIf { shakes }, listOfNotNull(
            SHOW_NOW to ::showNow,
            if (pkg != null && name != null) "Never in $name" to { neverIn(pkg, name) } else null,
        ))
        return true
    }

    private fun showNow() {
        presence.bringBack()
        overlay.closeHideCard()
    }

    /** Null for an app Android doesn't show us. */
    private fun appName(pkg: String): String? = runCatching {
        packageManager.getApplicationLabel(packageManager.getApplicationInfo(pkg, PackageManager.ApplicationInfoFlags.of(0))).toString()
    }.getOrNull()

    /** The hide card's "Never in …": the app joins the hidden apps, and the bubble is back everywhere else. */
    private fun neverIn(pkg: String, name: String) {
        fun hideThere(on: Boolean) {
            app.settings.save(app.settings.load().let { it.copy(userDenylist = if (on) it.userDenylist + pkg else it.userDenylist - pkg) })
            FrontApp.recheck()
        }
        hideThere(true) // before it is back, so it doesn't flash up here
        presence.unsnooze()
        overlay.showHideCard("No bubble and no dictation in $name.", null, listOf("Undo" to { hideThere(false) }))
    }

    private fun cancelSnoozeNotification() = runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_SNOOZE_ID) }

    private val shakeListener = object : SensorEventListener {
        override fun onSensorChanged(e: SensorEvent) {
            if (!shake.onSample(e.values[0], e.values[1], e.values[2], SystemClock.elapsedRealtime())) return
            val locked = getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true
            when (presence.onShake(locked, mayReveal = bubbleHidden && FrontApp.now.value.bubbleAllowed)) {
                BubblePresence.ShakeOutcome.UNSNOOZED -> {
                    haptic(VibrationEffect.EFFECT_CLICK); overlay.closeHideCard()
                }
                BubblePresence.ShakeOutcome.REVEALED -> haptic(VibrationEffect.EFFECT_TICK)
                BubblePresence.ShakeOutcome.IGNORED -> Unit
            }
        }
        override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) = Unit
    }

    /** Listen only while the screen is on and the setting allows it (battery). */
    private fun updateShakeListener() {
        val interactive = getSystemService(android.os.PowerManager::class.java)?.isInteractive != false
        if (interactive && app.settings.load().shakeToReveal) registerShake() else unregisterShake()
    }

    private fun registerShake() {
        if (shakeRegistered) return
        val sm = getSystemService(SensorManager::class.java) ?: return
        val acc = sm.getDefaultSensor(Sensor.TYPE_ACCELEROMETER) ?: return
        shakeRegistered = sm.registerListener(shakeListener, acc, SensorManager.SENSOR_DELAY_UI)
    }

    private fun unregisterShake() {
        if (!shakeRegistered) return
        getSystemService(SensorManager::class.java)?.unregisterListener(shakeListener)
        shakeRegistered = false
    }

    /** Screen on/off gate the shake sensor; unlock re-checks the overlay and accessibility health. */
    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(c: Context, i: Intent) {
            when (i.action) {
                Intent.ACTION_SCREEN_OFF -> unregisterShake()
                Intent.ACTION_SCREEN_ON -> {
                    updateShakeListener()
                    presence.onWake()
                }
                Intent.ACTION_USER_PRESENT -> {
                    updateShakeListener()
                    if (::controller.isInitialized) controller.unlocked()
                    runCatching { getSystemService(NotificationManager::class.java).cancel(NOTIF_ANSWER_ID) }
                    if (::overlay.isInitialized) overlay.ensureAttached()
                    checkHealth()
                }
            }
        }
    }

    // ---- learn from my edits ----

    /**
     * After an insert, re-read the same field (off Main, on text changes and once a second, at
     * most every 250 ms, up to 45 s) and turn the
     * user's corrections into Dictionary suggestions. Nothing is added to the dictionary here.
     * A new dictation ends the watch (its last observation still counts, as on Windows);
     * turning the setting off ends it without learning.
     */
    private fun watchForEdits(pasted: String, ctx: FieldContext?, sentKey: Boolean) {
        learnJob?.cancel()
        learnStop?.set(true)
        if (ctx == null || !EditLearning.shouldWatch(app.settings.load().learnFromEdits, pasted, sentKey, true)) return
        val reader = app.accessibility?.editReader() ?: return
        val stop = java.util.concurrent.atomic.AtomicBoolean(false)
        learnStop = stop
        learnJob = scope.launch(Dispatchers.Default) {
            val watch = EditWatch(pasted, Anchors.of(ctx), SystemClock.elapsedRealtime())
            val changes = app.accessibility?.editChanges()
            val outcome = try {
                runWatch(
                    { if (stop.get()) FieldRead.FocusChanged else reader.read() }, watch, SystemClock::elapsedRealtime, { delay(it) },
                    stillWanted = { app.settings.load().learnFromEdits }, changes = changes,
                )
            } finally {
                changes?.close()
            }
            val core = (app.engine.state.value as? dev.murmur.EngineHolder.State.Ready)?.core
            var added: List<dev.murmur.learn.Suggestion> = emptyList()
            if (core != null && outcome.edited != null) {
                app.suggestions.update { cur ->
                    val r = EditLearning.learn(pasted, outcome, cur, app.dictationDictionary(), ctx.appId, System.currentTimeMillis(), core::learnEdit)
                    added = r?.added.orEmpty()
                    r?.next ?: cur
                }
            }
            // Reason and counts only: never the text.
            app.debugLog.event("learn_edit", "end=${outcome.reason.name.lowercase()} edited=${outcome.edited != null} suggested=${added.size}")
        }
    }

    // ---- feedback ----

    /**
     * D35: History's "Retry with current settings" for row [id]: its recording through the full
     * pipeline with today's settings (route, engine, language, dictionary, style, AI cleanup),
     * styled for the original app. The text becomes the row's newest version; never inserted. [onBubble]: asked for on
     * the bubble, which shows how it ends. [language]: the one it was spoken in, instead of today's;
     * [load]: the one whose model this phone loads for it, in [MurmurApp.retryLoad] already.
     */
    private fun retry(id: Long, onBubble: Boolean = false, language: String? = null, load: String? = null) {
        if (id in app.retrying.value) return
        app.retrying.value = app.retrying.value + id
        scope.launch {
            val msg: String? = try {
                if (onBubble) offeredRow = CompletableDeferred(id)
                if (load != null) app.engine.ensureLanguage()
                val loaded = withContext(Dispatchers.IO) { runCatching { app.history.row(id) to app.history.audio.load(id) }.getOrNull() }
                val row = loaded?.first
                val pcm = loaded?.second
                if (row == null || pcm == null || row.isCommand) dev.murmur.data.RetryLogic.GONE
                else {
                    val s = app.settings.load()
                    val bucket = row.appCategory ?: dev.murmur.policy.AppCategorizer.categorize(row.appId, null).coreName
                    val ctx = s.withAppBucket(FieldContext(appId = row.appId.orEmpty(), appCategory = bucket))
                    when (val out = controller.retry(pcm, ctx.takeIf { row.appId != null }, onBubble, language)) {
                        is dev.murmur.session.RetryOutcome.Failed -> {
                            out.reason?.let { noteFailures(row.copy(status = CommitStatus.ERROR.name, fallbackReason = it), out.language) }
                            out.message.takeIf { !onBubble || it == dev.murmur.data.RetryLogic.BUSY || it == dev.murmur.data.RetryLogic.RUNNING }
                        }
                        is dev.murmur.session.RetryOutcome.Done -> withContext(Dispatchers.IO) {
                            val r = out.result
                            noteFailures(dev.murmur.data.RetryLogic.retried(row, r), out.language)
                            val applied = runCatching { app.history.applyRetry(id, r, level = out.level, style = out.style) }.getOrNull()
                            if (applied == null) dev.murmur.data.RetryLogic.GONE
                            else {
                                val (old, _) = applied
                                runCatching {
                                    app.insights.retried(
                                        old.createdAt, dev.murmur.data.RetryLogic.countedWords(old.status, old.finalText),
                                        dev.murmur.data.RetryLogic.countedWords(r.status.name, r.historyText), old.audioMs, old.appId,
                                    )
                                }
                                dev.murmur.data.RetryLogic.DONE.takeIf { !onBubble }
                            }
                        }
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "retry: ${e.message}")
                "Retry failed: ${e.message}"
            } finally {
                if (load != null) app.retryLoad = null // before a change that waited for this one loads
                app.retrying.value = app.retrying.value - id
                if (load != null) app.engine.dictionaryChanged() // the next dictation's model again
            }
            app.historyRevision.value = app.historyRevision.value + 1
            msg?.let(::toast)
        }
    }

    /** [language]: what the speech was sent as (null = Automatic). */
    private fun noteFailures(row: HistoryRow, language: String?) =
        app.failures.after(app.dev.load(), row, dev.murmur.data.HebrewModels.isHebrew(language), System.currentTimeMillis())

    // ---- what can be done about an engine error ----

    /**
     * The last dictation, when it was not transcribed, for "Try again" in its own language: the keyboard may have
     * changed since. [sent]: the language it was sent as; [phone]: what this phone would have made of it.
     */
    private class Failed(val reason: String?, val sent: String?, val phone: Resolved) {
        /** In History, once it is there. */
        @Volatile var row: Long? = null
    }
    @Volatile private var failed: Failed? = null
    /** The error whose list is open. */
    private var errorListed: DictationState.Error? = null

    /** The job the current (or the failed) dictation gives speech to, and where that runs. */
    private fun speechJob() = if (dev.murmur.data.HebrewModels.isHebrew(failed?.sent ?: sessionLanguage)) Fn.HEBREW_SPEECH else Fn.SPEECH
    private fun speechPlace(): Engine? = Functions.engine(app.dev.load(), speechJob())

    private fun listErrorActions(s: DictationState.Error, reason: String) {
        val kept = failed?.takeIf { f -> f.row?.let(app.history::hasAudio) == true }
        val place = speechPlace()
        val rows = listOfNotNull<Pair<String, () -> Unit>>(
            kept?.let { "Try again" to { tryAgain(it) } },
            if (app.failures.speech.value?.fn == speechJob() && PhoneFallback.offered(app, failed?.phone?.language)) "Use this phone" to {
                // First: moving the place can load a model at once.
                if (kept != null && app.retrying.value.isEmpty()) app.retryLoad = kept.phone.load
                PhoneFallback.use(app, failed?.phone?.language)
                if (kept != null) tryAgain(kept) else controller.dismissError()
            } else null,
            if (place == Engine.SERVER || place == Engine.OPENROUTER) "Open ${place.label} settings" to { open(EnginesActivity.intent(this, place)) }
            else "Open ${Fn.SPEECH.title} settings" to { open(FunctionsPage.intent(this, Fn.SPEECH)) },
        )
        overlay.showPick(reason, rows.map { it.first to "" }, { overlay.hidePick(); rows[it].second() }, controller::dismissError)
        errorListed = s
    }

    private fun tryAgain(f: Failed) {
        // Another one may be using the model that this one would replace.
        if (app.retrying.value.isNotEmpty()) return toast(dev.murmur.data.RetryLogic.RUNNING)
        val row = f.row ?: return
        val phone = f.phone.takeIf { speechPlace() == Engine.DEVICE }
        app.retryLoad = phone?.load
        retry(row, onBubble = true, language = phone?.language ?: f.sent, load = phone?.load)
    }

    private fun open(page: Intent) { Assistant.open(this, page); controller.dismissError() }

    private fun toast(res: Int) = Toast.makeText(this, res, Toast.LENGTH_SHORT).show()
    private fun toast(msg: String) = Toast.makeText(this, msg, Toast.LENGTH_LONG).show()

    private fun haptic(effect: Int) {
        runCatching { getSystemService(Vibrator::class.java)?.vibrate(VibrationEffect.createPredefined(effect)) }
    }

    /** Sensitive clip, taken off the clipboard again after a minute (or once the text is inserted). */
    private fun copySensitive(text: String) = app.clipboard.copy(text)

    /**
     * Read aloud (Command Mode "read this to me") on one engine (D173): murmur-server's voice when its address and token
     * are saved (the dictation switch doesn't matter, D141), else the own AI server's when set, else the phone's offline
     * voices. A failure names it; nothing else reads.
     */
    private val speech by lazy {
        val main = android.os.Handler(android.os.Looper.getMainLooper())
        val server = { config: String, text: String, voice: String, lang: String, speed: Float ->
            val id = ReadAloud.serverVoiceId(voice, NativeMurmurCore.serverVoices().map { it.first })
            dev.murmur.admin.NativeAdmin.serverSpeech(config, text, id, lang, speed)
        }
        // The config itself is the key (memory only): any change to the server settings tries the server again.
        val key = { app.dev.load().effective().takeIf { it.host.isNotBlank() && it.token.isNotBlank() }?.toServerConfigJson()?.toString() }
        // One worker (gone after 30 s idle): a stop leaves at most the request in flight, and the queued ones then see
        // the read is over, so stop / start never piles up threads.
        val worker = java.util.concurrent.ThreadPoolExecutor(
            0, 1, 30, java.util.concurrent.TimeUnit.SECONDS, java.util.concurrent.LinkedBlockingQueue(),
        ) { Thread(it, "read-aloud") }
        ReadAloud(
            SpeechPlayer(this), AudioPlayer(), app.engine::ownServerSpeech, server, key,
            { NativeMurmurCore.readAloudChunks(it) }, { worker.execute(it) }, { main.post(it) },
            { dev.murmur.data.Functions.readAloud(app.dev.functions()) },
        )
    }

    private inner class Host : DictationController.Host {
        override fun speak(text: String, lang: String, notice: (String) -> Unit, done: (error: String?) -> Unit) =
            speech.speak(text, lang, app.settings.load(), notice, done)
        override fun stopSpeaking() = speech.stop()
        override fun pauseSpeaking(paused: Boolean) = speech.pause(paused)
        override fun plugin(id: String) = dev.murmur.data.Plugins.find(app.settings.voiceActions, id)
        override fun plugins(): String = app.settings.voiceActions
        override fun aiEngine(): String? = dev.murmur.data.PluginTrace.engineName(app.dev.load())
        override fun runPlugin(send: dev.murmur.data.PluginSend): dev.murmur.data.PluginOutcome {
            val out = dev.murmur.data.Plugins.run(send)
            // D21: the outcome only; never the URL, the plugin's JSON or the text.
            app.debugLog.event("plugin_run", "outcome=${out::class.simpleName?.lowercase()}")
            // The "Sent" flash is on the bubble; when it rests hidden (no field, our screen), say it here.
            if (out is dev.murmur.data.PluginOutcome.Sent) scope.launch { delay(300); if (bubbleHidden) toast(out.message) }
            return out
        }

        override fun askPluginConsent(p: dev.murmur.data.PluginRow): Boolean {
            if (p.host.isEmpty() || app.settings.pluginHostAccepted(p.host)) return false
            Assistant.open(this@MurmurService, dev.murmur.ui.PluginEditorActivity.consent(this@MurmurService, p.id))
            return true
        }

        override fun askContacts(p: dev.murmur.data.PluginRow): Boolean {
            if (app.settings.contactsAsked || dev.murmur.data.Contacts.allowed(this@MurmurService) || dev.murmur.data.Contacts.fields(p.ai).isEmpty()) return false
            Assistant.open(this@MurmurService, dev.murmur.ui.PluginEditorActivity.contacts(this@MurmurService, p.id))
            return true
        }

        override fun contacts() = dev.murmur.data.Contacts.read(this@MurmurService)

        override fun pluginStarted(id: String) {
            app.dev.countPluginRun(id)
            dev.murmur.ui.PluginShortcuts.used(this@MurmurService, id)
            dev.murmur.ui.PluginShortcuts.sync(this@MurmurService)
        }

        // D176: the assistant's own run over the lock screen shows its answer there (the user is present).
        override fun screenLocked() = isLocked() && !(assistantRun && Assistant.overLockScreen())
        override fun pluginAnswerWaits(name: String) = answerWaitsNotification(name)
        override fun pluginHostAccepted(p: dev.murmur.data.PluginRow) = p.host.isEmpty() || app.settings.pluginHostAccepted(p.host)

        override fun pluginResent() {
            val id = pluginFailedRow ?: return
            pluginFailedRow = null
            scope.launch(Dispatchers.IO) { runCatching { app.history.setOutcome(id, dev.murmur.debug.InsertOutcome.PLUGIN_SENT) } }
        }

        override fun feedback(e: FeedbackEvent) {
            FeedbackToast.of(e)?.let { t -> if (t.long) toast(getString(t.res)) else toast(t.res) }
            CueSound.of(e)?.let(cues::play)
            when (e) {
                FeedbackEvent.CancelHaptic -> haptic(VibrationEffect.EFFECT_DOUBLE_CLICK)
                FeedbackEvent.CapWarning -> haptic(VibrationEffect.EFFECT_HEAVY_CLICK)
                FeedbackEvent.CapReached -> limitNotification()
                FeedbackEvent.NeedMicPermission ->
                    Assistant.open(this@MurmurService, SetupEntry.finishIntent(this@MurmurService))
                // Sounds: CueSound.of above. CommandFailed: the error cue; the reason is the bubble's toast.
                FeedbackEvent.StartSound, FeedbackEvent.StopSound, FeedbackEvent.CommandFailed,
                FeedbackEvent.PasteRetryFailed, FeedbackEvent.NoSpeech, FeedbackEvent.TargetChanged,
                FeedbackEvent.TargetProtected, FeedbackEvent.MicLost -> Unit
            }
        }

        override fun engineLoading(message: String) = toast(message)

        override suspend fun insert(text: String): Boolean {
            lastText = text
            copyJob?.cancel()
            copyJob = scope.launch { delay(COPY_DELAY_MS); showCopy.value = true }
            val bridge = app.accessibility
            val ok = if (bridge != null) bridge.insertTextAndVerify(text) else { copySensitive(text); false }
            runCatching { insertSteps += if (bridge != null) bridge.lastInsertSteps else listOf("NO_ACCESSIBILITY_SERVICE") }
            if (ok) app.clipboard.onInserted() // a failed earlier text leaves the clipboard now
            copyJob?.cancel()
            if (showCopy.value || !ok) {
                showCopy.value = true
                // D179: over the lock screen the card stays until dismissed or the screen goes off (ACTION_LOCK_LEFT).
                if (!(assistantRun && Assistant.overLockScreen())) autohideCopy()
            }
            return ok
        }

        override suspend fun sendKey(key: dev.murmur.core.PasteKey): Boolean = app.accessibility?.sendKey(key) ?: false

        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?) =
            recordHistory(result, inserted, appId, outcome, null)

        override fun keepRetryAudio(): Boolean = app.settings.load().let { it.retryAudioKeep > 0 && it.retention.stores }

        override fun recordHistory(result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: dev.murmur.session.Recording?) =
            recordHistory(result, inserted, appId, outcome, recording, null, null)

        override fun recordHistory(
            result: CommitResult, inserted: Boolean, appId: String?, outcome: String?, recording: dev.murmur.session.Recording?,
            level: String?, style: String?,
        ) {
            // D241: a failure that never got a route says nothing about where dictations run.
            if (result.status != dev.murmur.core.CommitStatus.ERROR || result.route != null) app.lastRoute.value = dev.murmur.data.LastDictation.of(result, System.currentTimeMillis())
            // D18 / D28: persist this month's cloud counters (speech or cleanup). A cloud failover shows in the live route label.
            if (result.route?.engine == "cloud" || result.route?.llmEngine == "cloud") scope.launch(Dispatchers.IO) { runCatching { app.engine.persistCloudUsage() } }
            val settings = app.settings.load()
            val retention = settings.retention
            val t = result.timings
            val row = HistoryRow(
                0, System.currentTimeMillis(), appId, result.status.name, result.asrText, result.historyText, inserted, t.audioMs,
                fallbackReason = result.fallbackReason, asrMs = t.asrMs, llmMs = t.llmMs, totalMs = t.totalMs,
                insertOutcome = outcome, route = result.route?.engine, appCategory = recording?.appCategory,
                transform = result.applied?.name, transformed = result.applied?.text,
                sttModel = dev.murmur.data.RetryLogic.sttModel(result), llmModel = dev.murmur.data.RetryLogic.llmModel(result),
                cleanupLevel = level, style = style, language = result.language, pluginTrace = result.plugin?.toJson(),
            )
            // D35: never from a password / sensitive field, a banking or denylisted app, or a protected target.
            val keep = recording?.takeIf {
                dev.murmur.data.RetryLogic.keepsRecording(
                    settings.retryAudioKeep, retention, command = false, outcome = outcome,
                    protectedField = app.accessibility?.startFieldProtected == true,
                    protectedApp = dev.murmur.debug.DebugRedact.isProtectedApp(appId, settings.userDenylist),
                )
            }
            Log.i(TAG, dev.murmur.debug.CommitLine.of(result))
            val language = sessionLanguage
            val fail = if (result.status != CommitStatus.ERROR) null else Failed(
                result.fallbackReason, language,
                if (language != null && language != dev.murmur.data.Settings.LANGUAGE_AUTO) Resolved(language, LanguageDefault.Source.FIXED) else app.resolveLanguage(settings),
            )
            failed = fail
            val saved = CompletableDeferred<Long?>().also { offeredRow = it }
            scope.launch(Dispatchers.IO) {
                noteFailures(row, language)
                // Insights first, in the same coroutine: its one-time backfill from History must
                // not already see this row, or it would be counted twice. Kept whatever the retention.
                if (result.status != dev.murmur.core.CommitStatus.ERROR) {
                    runCatching { app.insights.record(row.createdAt, result.historyText, t.audioMs, appId) }
                        .onFailure { Log.w(TAG, "insights: ${it.message}") }
                    // D213: count the dictionary entries this dictation used (ranks them for the AI cleanup).
                    runCatching { app.dictionary.recordUse { dev.murmur.core.NativeMurmurCore.dictionaryUsedIn(it, result.historyText) } }
                        .onFailure { Log.w(TAG, "dictionary uses: ${it.message}") }
                }
                runCatching {
                    val id = app.history.add(row, retention)
                    if (outcome == dev.murmur.debug.InsertOutcome.PLUGIN_FAILED) pluginFailedRow = id
                    if (id != null && keep != null) app.history.recordAudio(id, keep.pcm, settings.retryAudioKeep)
                    fail?.row = id
                    saved.complete(id)
                    if (inserted && id != null && app.history.recent(HOLD_HINT_AFTER).size == HOLD_HINT_AFTER) withContext(Dispatchers.Main) { hintHold() }
                    app.historyRevision.update { it + 1 }
                }.onFailure { Log.w(TAG, "history: ${it.message}") }
                saved.complete(null) // nothing was kept
            }
        }

        override fun offerInserted() {
            val row = offeredRow ?: return
            scope.launch(Dispatchers.IO) {
                val id = row.await() ?: return@launch
                runCatching { app.history.setOutcome(id, dev.murmur.debug.InsertOutcome.INSERTED); app.historyRevision.update { it + 1 } }
                    .onFailure { Log.w(TAG, "history: ${it.message}") }
            }
        }

        override fun hasMicPermission() = hasMic()

        override fun captureCommand(): dev.murmur.command.CommandTarget =
            app.accessibility?.captureCommand()
                ?: dev.murmur.command.CommandTarget.Refused(dev.murmur.command.CommandTarget.NO_FIELD_MESSAGE)

        override suspend fun applyCommand(target: dev.murmur.command.CommandTarget.Field, text: String): Boolean {
            val bridge = app.accessibility ?: return false
            val ok = bridge.applyCommand(target, text)
            runCatching { insertSteps += bridge.lastInsertSteps }
            return ok
        }

        /** History only (instruction, original, result): a command is not dictated text, so Insights skips it. */
        override fun recordCommand(record: dev.murmur.command.CommandRecord) {
            val retention = app.settings.load().retention
            val row = HistoryRow.ofCommand(record, System.currentTimeMillis())
            val saved = CompletableDeferred<Long?>().also { offeredRow = it }
            scope.launch(Dispatchers.IO) {
                runCatching { saved.complete(app.history.add(row, retention)); app.historyRevision.update { it + 1 } }
                saved.complete(null)
            }
        }


        override fun onNotInserted(text: String, outcome: String) {
            scope.launch(Dispatchers.Main) { unsentNotification(text, outcome) }
        }

        /** Debug `llm_off`: a dictation with a transcript but no AI cleanup step says why (not Command Mode). */
        private fun llmOffReason(trace: dev.murmur.debug.DictationTrace, ready: dev.murmur.EngineHolder.State.Ready?): String? {
            if (trace.llm != null || trace.raw == null || trace.mode == "command") return null
            val s = app.settings.load()
            val d = app.dev.load()
            return dev.murmur.data.LlmOutcome.offReason(
                phoneOn = dev.murmur.data.CleanupEngines.on(d, s, dev.murmur.data.DevSettings.CleanupRoute.LOCAL),
                phone = ready?.llm,
                offPhone = d.effective().offPhoneCleanup,
            )
        }

        /** D21: redact protected targets, attach the insert steps, enqueue. Never blocks, never throws. */
        override fun onDictationTrace(trace: dev.murmur.debug.DictationTrace) {
            try {
                if (!app.debugLog.isEnabled()) return
                val steps = synchronized(insertSteps) { insertSteps.toList() }
                val ready = app.engine.state.value as? dev.murmur.EngineHolder.State.Ready
                val (engine, model) = dev.murmur.debug.DebugEngine.of(
                    trace.route, ready?.mock == true, ready?.asr ?: ready?.onDemandAsr, app.dev.serverAsrModel, trace.model,
                )
                val t = dev.murmur.debug.DebugRedact.apply(
                    trace.copy(
                        insert = trace.insert.copy(steps = steps), engine = engine, model = model,
                        routeOrder = runCatching { app.dev.load().routeOrderWire() }.getOrNull(),
                        languageSource = trace.languageSource ?: languageSource.takeIf { trace.language != null },
                        llmOff = trace.llmOff ?: llmOffReason(trace, ready),
                        llmProvider = trace.llmProvider ?: trace.llmEngine?.takeIf { it == "cloud" }
                            ?.let { runCatching { app.dev.load().cloud.cleanupProvider.wire }.getOrNull() },
                    ),
                    protectedField = app.accessibility?.startFieldProtected == true,
                    protectedApp = dev.murmur.debug.DebugRedact.isProtectedApp(trace.target, app.settings.load().userDenylist),
                )
                app.debugLog.dictation(t)
            } catch (_: Throwable) {
                // logging never affects dictation
            }
        }

        override fun keepDictationAudio(): Boolean = app.dev.keepDebugAudio

        /** Never for protected targets; the WAV is written on the debug-audio thread. Never throws. */
        override fun onDictationAudio(trace: dev.murmur.debug.DictationTrace, pcm: ShortArray): String? = try {
            val keep = app.dev.keepDebugAudio && dev.murmur.debug.DebugRedact.keepsAudio(
                trace,
                protectedField = app.accessibility?.startFieldProtected == true,
                protectedApp = dev.murmur.debug.DebugRedact.isProtectedApp(trace.target, app.settings.load().userDenylist),
            )
            if (!keep) null else {
                app.debugAudioWriter.execute { runCatching { app.debugAudio.save(trace.tsMs, pcm) }.onFailure { Log.w(TAG, "debug audio: ${it.message}") } }
                dev.murmur.debug.DebugAudioStore.nameFor(trace.tsMs)
            }
        } catch (_: Throwable) { null }

        // "Writing style → Apps" overrides the built-in bucket of the target app (D27).
        override fun captureContext(): FieldContext? =
            app.accessibility?.captureFieldContext()
                ?.let { app.settings.load().withAppBucket(it) }

        override fun sessionConfig() = configFor(null)
        override fun sessionConfig(language: String) = configFor(Resolved(language, LanguageDefault.Source.FIXED))

        private fun configFor(spoken: Resolved?) = app.settings.load().let {
            // D28 / D36: an engine off the phone (OpenRouter, the Murmur server) may clean even with the
            // on-device AI off; the router re-checks consent, key, circuit, budget and the server's LLM per call.
            val cloudCleanup = app.dev.load().effective().offPhoneCleanup
            // D37: read the keyboard now, at dictation start; the source goes on the debug line.
            // D113: Automatic sends no language off the phone; decided once per dictation.
            val offPhone = app.dictationGoesOffPhone()
            sessionOffPhone = offPhone
            val lang = spoken ?: app.resolveLanguage(it, offPhone)
            languageSource = lang.source.wire
            sessionLanguage = lang.language
            it.toSessionConfig(app.dictationDictionary(), language = lang.language, cloudCleanup = cloudCleanup)
        }

        override fun followsKeyboard() =
            dev.murmur.data.LanguageDefault.rereadsAtStop(app.settings.load().language, app.installedLanguages(), sessionOffPhone)

        // D90: "" = automatic, the other keyboard language (the core picks it from keyboardLanguages).
        override fun translateTarget(): String? = app.settings.load().translateTo.ifBlank { null }

        override fun keyboardLanguages(): List<String> = app.keyboardLanguages()

        override fun takeCleanupTimeoutHint(): Boolean = app.dev.takeCleanupTimeoutHint()

        // D58: the keyboard active when the recording stops decides; the source goes on the debug line.
        override fun stopLanguage(): DictationController.StopLanguage? {
            val s = app.settings.load()
            if (!dev.murmur.data.LanguageDefault.rereadsAtStop(s.language, app.installedLanguages(), sessionOffPhone)) return null
            val lang = app.resolveLanguage(s, sessionOffPhone)
            // D119: the phone's language ID decides (the controller re-runs in what it heard), not the keyboard.
            if (lang.source == dev.murmur.data.LanguageDefault.Source.LID) return null
            sessionLanguage = lang.language
            return DictationController.StopLanguage(lang.sessionLanguages, lang.source.wire)
        }

        // D58: the stop language may need the other model (one model in RAM); Keep both loaded: no-op.
        override fun prepareStopLanguage() = app.engine.ensureLanguage()

        // D119: the next dictations start on the heard language's model; its load starts now.
        override fun languageDetected(language: String) {
            app.lidHeard = language
            sessionLanguage = language
            app.engine.ensureLanguage()
        }

        override fun endpointSilenceMs(): Int? = app.settings.load().handsFreeEndpointMs()

        override fun insertTarget(explicit: Boolean) =
            app.accessibility?.insertTarget(explicit) ?: dev.murmur.session.InsertTarget.OK

        override fun onInserted(pasted: String, context: FieldContext?, sentKey: Boolean) =
            watchForEdits(pasted, context, sentKey)

        override fun onRecordingActive(active: Boolean) {
            if (active) { insertSteps.clear(); learnStop?.set(true) }
            if (active && !micPromoted) promote(withMic = true)
            app.accessibility?.onDictationActive(active)
        }
    }

    /**
     * Debug "WAV as microphone" (debug builds; src/debug WavMicReceiver → [DebugWav.ACTION]): one
     * normal dictation (route order, cleanup, insert guard, insert, debug log with source=wav) on
     * the WAV's audio instead of the mic. The end of the WAV is the release.
     */
    private fun playDebugWav(intent: Intent) {
        val path = intent.getStringExtra(DebugWav.EXTRA_PATH)
        val fast = intent.getBooleanExtra(DebugWav.EXTRA_FAST, false)
        val hold = !intent.getBooleanExtra(DebugWav.EXTRA_TAP, false)
        fun refuse(why: String) {
            Log.w(TAG, "debug wav: $why")
            app.debugLog.event("debug_wav", why)
            toast("WAV dictation: $why")
        }
        scope.launch {
            val file = path?.let { DebugWav.resolve(filesDir, it) }
                ?: return@launch refuse("no WAV file under files/debug/: $path")
            val pcm = withContext(Dispatchers.IO) { runCatching { dev.murmur.debug.Wav.decode(file.readBytes()) } }
                .getOrElse { return@launch refuse("${file.name}: ${it.message}") }
            DebugWav.refusal(controller.state.value, app.accessibility?.insertTarget(explicit = true))
                ?.let { return@launch refuse(it) }
            val src = WavAudioSource(pcm, realTime = !fast, onEnd = { scope.launch { controller.release() } })
            audio.arm(src)
            beforeStart()
            controller.toggle(hold)
            if (audio.disarm()) refuse("did not start (${controller.state.value::class.simpleName})")
            else Log.i(TAG, "debug wav: ${file.name}, ${pcm.size * 1000L / dev.murmur.session.SAMPLE_RATE} ms, ${if (fast) "fast" else "real time"}")
        }
    }

    /** Plugins: start (or stop) a dictation for plugin [id], as the bubble's own buttons do. */
    fun startPlugin(id: String, appLabel: String? = null) {
        presence.touch()
        haptic(VibrationEffect.EFFECT_CLICK)
        // Only a start gets the engine ready: over a dictation it could free the one in use (D68, D265).
        if (controller.state.value !is DictationState.Recording && controller.state.value !is DictationState.Processing) {
            beforeStart()
            // Without the microphone type Android hands the recorder silence: say so instead of recording.
            if (hasMic() && !micPromoted) {
                app.debugLog.event("plugin_mic_refused", "")
                toast(MIC_REFUSED)
                syncForeground() // nothing starts: drop a fallback `specialUse` promotion
                return
            }
        }
        controller.startPlugin(id, appLabel)
    }

    /** D166: start a tap dictation (the bubble's main button) or stop the one recording. */
    private fun dictate() {
        when (controller.state.value) {
            DictationState.Ready, DictationState.Idle, is DictationState.Error -> {
                presence.touch()
                haptic(VibrationEffect.EFFECT_CLICK)
                beforeStart()
                // Without the microphone type Android hands the recorder silence: say so instead of recording.
                if (hasMic() && !micPromoted) { toast(MIC_REFUSED); return syncForeground() }
                controller.toggle(hold = false)
            }
            is DictationState.Recording -> controller.toggle(hold = false)
            is DictationState.Processing -> Unit
        }
    }

    /** On the touch that starts recording: promote FGS to microphone, pick up settings changes. */
    private fun beforeStart() {
        if (!micPromoted) promote(withMic = true)
        // Nothing starts over a retry at work, which goes on with its model and may fail again.
        if (controller.state.value !is DictationState.Processing) { failed = null; app.retryLoad = null }
        controller.cap = app.settings.load().sessionCap()
        // D37: the keyboard may have switched to (or from) Hebrew: load the model it needs.
        // Not under History's retry, which lets nothing start: when it ends.
        if (controller.retrying) app.engine.dictionaryChanged() else app.engine.ensureLanguage()
    }

    /** D37: where the last session's language came from (keyboard / phone / fixed), for the debug line. */
    @Volatile private var languageSource: String? = null
    /** D113: [MurmurApp.dictationGoesOffPhone] at the current dictation's start. */
    @Volatile private var sessionOffPhone: Boolean = false
    /** What the dictation that runs is sent as; Hebrew has a place of its own ([Functions.Fn.HEBREW_SPEECH]). */
    @Volatile private var sessionLanguage: String? = null

    /** Once, and only while a hold offers something here. */
    private fun hintHold() {
        if (controller.state.value != DictationState.Ready || bubbleHidden || controller.hint.value != null) return
        if (bubble.wheelContent()?.isEmpty != false) return
        if (app.dev.takeWheelNotice()) controller.showHint(DictationHint.HoldForMore)
    }

    private var hiddenWhy: BubblePresence.Hidden? = null
    /** The bubble is not on screen now (for the plugin "Sent" toast). */
    @Volatile private var bubbleHidden = false
    /** Plugins: History row of the last failed send, updated when Send again goes through. */
    @Volatile private var pluginFailedRow: Long? = null
    /** The History row of the text the bubble offers, or offered last; null inside = it was not kept. */
    @Volatile private var offeredRow: Deferred<Long?>? = null

    /** Debug log, once per change: why a Ready bubble (a field is focused) is not shown. No text content. */
    private fun noteHidden(s: DictationState, why: BubblePresence.Hidden?) {
        val w = why.takeIf { s == DictationState.Ready }
        if (w == hiddenWhy) return
        hiddenWhy = w
        if (w != null) app.debugLog.event("bubble_hidden", "why=${w.name.lowercase()}")
    }

    /** Repair, bubble look settings, "our screen is in front", "Everywhere" and "it may rest here" (one flow, so the bubble combine stays at five inputs). */
    private data class Look(val repair: Boolean, val scale: Float, val dot: Boolean, val ownScreen: Boolean, val anywhere: Boolean, val allowed: Boolean)

    private inner class BubbleListener : BubbleView.Listener, BubbleOverlay.WheelHost {
        /**
         * D154 / D168: holding the bubble opens the Carousel: the items shown in Settings → Carousel, in its
         * order, that can show now. Command Mode a focused text field (with a selection it rewrites it, without one it writes at the cursor); Translate a field and a
         * language to translate into (the setting, else a second keyboard language, D90); Copy last a dictation.
         */
        override fun wheelContent(): WheelContent? {
            val s = controller.state.value
            if (s != DictationState.Ready && s != DictationState.Idle) return null
            if (repair.value) return null
            val field = s == DictationState.Ready
            val rows = dev.murmur.data.Plugins.rows(app.settings.voiceActions).getOrNull().orEmpty().filter { it.offered }
            val routable = rows.size
            val plugins = rows.associate { it.id to WheelItem.Plugin(it.id, it.name, it.sink, dev.murmur.data.Plugins.subtitle(it), it.icon) }
            // D170: Auto goes last the first time it shows, and stays there.
            val set = app.settings.load().let { st -> st.carousel.withAutoPlaced(plugins.keys.toList(), routable)?.let { st.copy(carousel = it).also(app.settings::save) } ?: st }
            // D179: no Copy last over the lock screen (it could copy a dictation from before the lock).
            val last = lastText != null && !isLocked()
            return WheelContent(ModeWheel.items(
                set.carousel.wheel(plugins.keys.toList(), routable), plugins, field,
                translateTarget = field && (set.translateTo.isNotBlank() || app.keyboardLanguages().size >= 2),
                lastText = last,
                // Every item is off, or none fits here.
            ).ifEmpty { listOfNotNull(WheelItem.CopyLast.takeIf { last }) })
        }

        override fun onWheelOpen() {
            presence.touch()
            haptic(VibrationEffect.EFFECT_HEAVY_CLICK)
            app.dev.takeWheelNotice() // found it: no hint needed
        }

        override fun onWheelTick() = haptic(VibrationEffect.EFFECT_TICK)

        /** Slice 11: asked once per hold; the text stays in the wheel's content, never logged (D21). */
        override fun readSelection(): dev.murmur.command.SelectionRead.Selection? =
            runCatching { app.accessibility?.readSelection() }.getOrNull()

        /**
         * Release on a slice (or a TalkBack action, or a list row): listening starts hands-free in that mode.
         * With a [selection], Read aloud reads it and a plugin gets it as its text, with no listening.
         */
        override fun onWheelPick(item: WheelItem, selection: dev.murmur.command.SelectionRead.Selection?) {
            app.debugLog.event("wheel", "pick=${if (item is WheelItem.Plugin) "plugin" else item.label.lowercase().replace(' ', '_')} selection=${selection != null}")
            if (selection != null && (item is WheelItem.Plugin || item == WheelItem.ReadAloud)) {
                presence.touch()
                val started = if (item is WheelItem.Plugin) controller.sendText(item.id, selection.text, selection.app, selection.editable, ::recordSelectionSend)
                else controller.readAloud(selection.text)
                if (started) { haptic(VibrationEffect.EFFECT_CLICK); if (selection.cut) toast(SELECTION_CUT) }
                return
            }
            when (item) {
                // Command Mode: say the instruction; it ends on silence, ✓ or a tap.
                WheelItem.Command -> { presence.touch(); haptic(VibrationEffect.EFFECT_CLICK); beforeStart(); controller.toggleCommand() }
                // D90: speak; it is typed translated. Ends on silence, ✓ or a tap.
                WheelItem.Translate -> { presence.touch(); haptic(VibrationEffect.EFFECT_CLICK); beforeStart(); controller.toggleTranslate() }
                is WheelItem.Plugin -> startPlugin(item.id)
                WheelItem.CopyLast -> lastText?.let { haptic(VibrationEffect.EFFECT_CLICK); copySensitive(it); showCopy.value = false }
                WheelItem.ReadAloud, WheelItem.More, WheelItem.Back -> Unit
            }
        }

        /** A selection sent to a plugin goes into History like a shared text (no insights: nothing was dictated). */
        private fun recordSelectionSend(send: dev.murmur.data.PluginSend, outcome: String, trace: dev.murmur.data.PluginTrace?) {
            app.debugLog.event("plugin_run", "source=selection outcome=$outcome")
            val row = HistoryRow(0, send.nowMs, send.app.ifEmpty { null }, CommitStatus.RAW_TRANSCRIPT.name, send.raw, send.text, false, 0, insertOutcome = outcome, pluginTrace = trace?.toJson())
            val saved = CompletableDeferred<Long?>().also { offeredRow = it }
            scope.launch(Dispatchers.IO) {
                runCatching {
                    val id = app.history.add(row, app.settings.load().retention)
                    if (outcome == dev.murmur.debug.InsertOutcome.PLUGIN_FAILED) pluginFailedRow = id
                    saved.complete(id)
                    app.historyRevision.update { it + 1 }
                }.onFailure { Log.w(TAG, "history: ${it.message}") }
                saved.complete(null)
            }
        }

        override fun onTap(button: BubbleButton) {
            val s = controller.state.value
            if (s is DictationState.Recording && SystemClock.elapsedRealtime() - s.startedAt < DOUBLE_TAP_MS) return
            when (button) {
                BubbleButton.CANCEL -> controller.cancel()
                BubbleButton.DONE -> { haptic(VibrationEffect.EFFECT_CLICK); controller.release() }
                BubbleButton.PASTE -> controller.pasteRetry()
                BubbleButton.RESEND -> { haptic(VibrationEffect.EFFECT_CLICK); controller.resendPlugin() }
                BubbleButton.SEND -> { haptic(VibrationEffect.EFFECT_CLICK); controller.confirmPlugin() }
                BubbleButton.PAUSE -> controller.togglePauseSpeech()
                BubbleButton.COPY -> {
                    // FailedToPaste (target changed / paste failed) or a command's answer: copy that text, not the previous one.
                    val pending = when (val k = (s as? DictationState.Error)?.kind) {
                        is DictationState.ErrorKind.FailedToPaste -> k.text
                        is DictationState.ErrorKind.CommandAnswer -> k.text
                        is DictationState.ErrorKind.PluginFailed -> k.send.text
                        is DictationState.ErrorKind.PluginConfirm -> k.text
                        else -> null
                    }
                    (pending ?: lastText)?.let { copySensitive(it); showCopy.value = false }
                }
                BubbleButton.DISMISS -> if (s is DictationState.Error) onErrorTap(s)
                BubbleButton.MAIN -> if (repair.value && (s == DictationState.Ready || s == DictationState.Idle)) {
                    // The repair alert (Accessibility stopped): straight to where it is fixed.
                    Assistant.open(this@MurmurService, SetupEntry.finishIntent(this@MurmurService))
                } else when (s) {
                    DictationState.Ready, DictationState.Idle -> {
                        presence.touch()
                        haptic(VibrationEffect.EFFECT_CLICK)
                        beforeStart()
                        controller.toggle(hold = false)
                    }
                    is DictationState.Error -> onErrorTap(s)
                    else -> Unit
                }
            }
        }

        private fun onErrorTap(s: DictationState.Error) = when (ErrorTap.of(s.kind)) {
            ErrorTap.Action.RECHECK -> recheck()
            ErrorTap.Action.LIST -> listErrorActions(
                s, (s.kind as? DictationState.ErrorKind.EngineUnavailable)?.message ?: dev.murmur.data.FailReason.noText(CommitStatus.ERROR.name, failed?.reason),
            )
            ErrorTap.Action.DISMISS -> controller.dismissError()
        }

        /** "Still loading" bubble tapped: check the engine again (ready → dictate, else say it is still loading). */
        private fun recheck() {
            presence.touch()
            haptic(VibrationEffect.EFFECT_CLICK)
            beforeStart()
            controller.toggle(hold = false)
        }

        override fun onDragStart() { haptic(VibrationEffect.EFFECT_TICK); presence.onDrag(true) }
        override fun onDragBy(dx: Float, dy: Float) = Unit
        override fun onDragEnd() = presence.onDrag(false)
    }
}
