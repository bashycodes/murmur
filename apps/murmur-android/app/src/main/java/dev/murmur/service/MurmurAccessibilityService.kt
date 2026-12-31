package dev.murmur.service

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.InputMethod
import android.content.Intent
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.widget.Toast
import dev.murmur.AccessibilityBridge
import dev.murmur.MurmurApp
import dev.murmur.R
import dev.murmur.command.CommandApply
import dev.murmur.command.CommandField
import dev.murmur.command.CommandGuard
import dev.murmur.command.CommandTarget
import dev.murmur.command.SelectionSnapshot
import dev.murmur.core.FieldContext
import dev.murmur.data.FieldContextBuilder
import dev.murmur.data.ScreenWords
import dev.murmur.health.AccessibilityHealth
import dev.murmur.health.ServiceWatchdog
import dev.murmur.insert.ClipboardPort
import dev.murmur.insert.EditableNode
import dev.murmur.insert.ImeKeepAlive
import dev.murmur.insert.InputConnectionPort
import dev.murmur.insert.InsertionCoordinator
import dev.murmur.insert.InsertionEnvironment
import dev.murmur.insert.V3Inserter
import dev.murmur.policy.BubbleVisibilityPolicy
import dev.murmur.policy.EditorInputType
import dev.murmur.policy.InsertGuard
import dev.murmur.policy.OwnAppGate
import dev.murmur.policy.PolicyLists
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Keyboard-visibility watcher + insertion channel.
 *
 * Events only poke a CONFLATED channel; one loop evaluates state then sleeps 50 ms
 * (≈20 Hz), which keeps the main thread free under event storms.
 */
class MurmurAccessibilityService : AccessibilityService(), AccessibilityBridge {
    private var scope = newScope()
    private val wake = Channel<Unit>(Channel.CONFLATED)
    private var inputMethod: ShellInputMethod? = null

    @Volatile private var currentPackageName: String? = null
    @Volatile private var keyboardVisible = false
    @Volatile private var replyContext = false
    @Volatile private var lastDecision: BubbleVisibilityPolicy.Decision? = null

    /** Dictation-start snapshot. */
    private data class StartSnapshot(val pkg: String?, val hash: Long?, val looseHash: Long?)
    @Volatile private var startSnapshot: StartSnapshot? = null

    private lateinit var coordinator: InsertionCoordinator
    private lateinit var keepAlive: ImeKeepAlive
    private val watchdog = ServiceWatchdog()

    private fun newScope() = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = MurmurApp.of(this)

    override fun onCreateInputMethod(): InputMethod =
        ShellInputMethod(this) { wake.trySend(Unit) }.also { inputMethod = it }

    override fun onServiceConnected() {
        super.onServiceConnected()
        val env = Environment()
        coordinator = InsertionCoordinator(V3Inserter(env, SystemClock::elapsedRealtime), Clipboard(), SystemClock::elapsedRealtime)
        keepAlive = ImeKeepAlive(KeepAliveDeps(env), SystemClock::elapsedRealtime)
        connected()
        // Host the bubble. Starting the FGS from a bound a11y service is allowed.
        if (!app.settings.serviceStoppedByUser) startMurmurService()
    }

    private fun connected() {
        app.accessibility = this
        app.a11yConnectedAt = SystemClock.elapsedRealtime()
        app.a11yHeartbeatAt = null
        FrontApp.recheck = { runCatching { evaluateCurrentState() }.onFailure { Log.w(TAG, "evaluate failed", it) } }
        startLoop()
        startHealthTick()
    }

    private fun startMurmurService() {
        runCatching { startForegroundService(Intent(this, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW)) }
            .onFailure { Log.w(TAG, "could not start MurmurService", it) }
    }

    /**
     * Every 15 s: prove the binding is alive (a `getWindows()` probe that returns windows is
     * the heartbeat the ghost check reads), and respawn MurmurService if it died unexpectedly
     * (`MainServiceWatchdog`, ≥ 5 s apart).
     */
    private fun startHealthTick() {
        scope.launch {
            while (true) {
                if (probeAlive()) app.a11yHeartbeatAt = SystemClock.elapsedRealtime()
                val wanted = android.provider.Settings.canDrawOverlays(this@MurmurAccessibilityService) && !app.settings.serviceStoppedByUser
                if (watchdog.shouldRestart(wanted, MurmurService.running, SystemClock.elapsedRealtime())) {
                    Log.w(TAG, "MurmurService not running; restarting")
                    startMurmurService()
                }
                delay(AccessibilityHealth.HEARTBEAT_INTERVAL_MS)
            }
        }
    }

    private fun startLoop() {
        scope.launch {
            while (true) {
                wake.receive()
                runCatching { evaluateCurrentState() }.onFailure { Log.w(TAG, "evaluate failed", it) }
                delay(50)
            }
        }
        wake.trySend(Unit)
    }

    override fun probeAlive(): Boolean =
        runCatching { windows.isNotEmpty() || rootInActiveWindow != null }.getOrDefault(false)

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        // Text-changed events are only subscribed while an edit watch runs (editChanges) and
        // feed only that watch: the bubble's state loop doesn't need a wake per keystroke.
        if (event?.eventType == AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED) {
            editSubs.current?.let { (pkg, ch) -> if (event.packageName?.toString() == pkg) ch.trySend(Unit) }
            return
        }
        wake.trySend(Unit)
    }

    /** The open [editChanges] handle: the watched app and its conflated signal. */
    private val editSubs = dev.murmur.learn.ChangeSubscriptions<Pair<String, Channel<Unit>>>(::setTextEvents)

    /**
     * Subscribe to TYPE_VIEW_TEXT_CHANGED for the field [editReader] reads, until the handle is
     * closed (at most one at a time; a newer handle replaces an older one). The event's text is
     * never looked at: it only triggers a read through [editReader]'s checks.
     */
    override fun editChanges(): dev.murmur.learn.FieldChanges? {
        val snap = startSnapshot ?: return null
        if (startFieldProtected || BubbleVisibilityPolicy.isRestricted(snap.pkg)) return null
        val pkg = snap.pkg ?: return null // a null package would match null-package events
        val signal = pkg to Channel<Unit>(Channel.CONFLATED)
        editSubs.open(signal)
        return object : dev.murmur.learn.FieldChanges {
            override suspend fun await(timeoutMs: Long): Boolean =
                withTimeoutOrNull(timeoutMs) { signal.second.receive() } != null

            override fun close() = editSubs.close(signal)
        }
    }

    private fun setTextEvents(on: Boolean) {
        runCatching {
            val info = serviceInfo ?: return
            val type = AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED
            info.eventTypes = if (on) info.eventTypes or type else info.eventTypes and type.inv()
            serviceInfo = info
        }.onFailure { Log.w(TAG, "text events", it) }
    }

    override fun onInterrupt() { app.keyboardTop.value = null }

    override fun onUnbind(intent: Intent?): Boolean {
        teardown()
        return true // → onRebind
    }

    override fun onRebind(intent: Intent?) {
        super.onRebind(intent)
        scope = newScope()
        connected()
    }

    override fun onDestroy() {
        teardown()
        super.onDestroy()
    }

    private fun teardown() {
        if (::keepAlive.isInitialized) keepAlive.disarm()
        scope.cancel()
        if (app.accessibility === this) { app.accessibility = null; app.a11yConnectedAt = null }
        app.fieldFocus.value = null
        app.bubbleAnywhere.value = false
        FrontApp.now.value = FrontApp.Now()
        FrontApp.recheck = {}
        lastDecision = null // else the first field after a rebind matches it and is never published
        app.keyboardTop.value = null
    }

    // ---- evaluateCurrentState ----

    private fun evaluateCurrentState() {
        val ws = runCatching { windows }.getOrDefault(emptyList())
        val ime = ws.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
        val imeVisible = ime != null && imeVisibleFraction(ime) >= 0.3f
        val appWindow = ws.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_APPLICATION && it.isFocused }
        val root = appWindow?.root
            ?: (if (ime != null) ws.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_SYSTEM && it.isFocused }?.root else null)
        val pkg = root?.packageName?.toString()
        currentPackageName = pkg
        keyboardVisible = imeVisible
        // The bubble lifts above the keyboard (BubblePositioner.shownY); the flow only emits when the top edge moves.
        app.keyboardTop.value = ime?.takeIf { imeVisible }?.let { w -> Rect().also(w::getBoundsInScreen).top }
        replyContext = BubbleVisibilityPolicy.isNotificationReplyContext(pkg, ime != null, appWindow != null)
        val editor = inputMethod?.focusedEditor ?: FocusedEditor.EMPTY
        val node = if (imeVisible) FocusedNodeFinder.find(this, root, true) else null
        val dataSensitive = Build.VERSION.SDK_INT >= 34 && node?.isAccessibilityDataSensitive == true
        val settings = app.settings.load()
        val decision = BubbleVisibilityPolicy.evaluate(
            BubbleVisibilityPolicy.Input(
                inputType = editor.inputType, imeOptions = editor.imeOptions,
                packageName = if (pkg == packageName) null else pkg,
                nodePassword = node?.isPassword, imeVisible = imeVisible && !ownAppBlocked(pkg),
                notificationReplyContext = replyContext, accessibilityDataSensitive = dataSensitive,
            ),
            settings.userDenylist,
        )
        val published = decision.takeIf { it.show }
        if (published != lastDecision) {
            lastDecision = published
            app.fieldFocus.value = published
        }
        // The setting changes on our own screen (no bubble there); leaving it is a window event that re-runs this.
        fun mayRest(locked: Boolean, blocked: Boolean, recents: Boolean) = BubbleVisibilityPolicy.showsWithoutField(
            pkg, appWindowFocused = appWindow != null, locked = locked, blockedFieldFocused = blocked,
            ownApp = pkg == packageName, userDenylist = settings.userDenylist, recents = recents,
        )
        // Every event comes here: what is known already first, then what has to be asked of Android.
        val allowed = mayRest(locked = false, blocked = imeVisible && published == null, recents = false) && mayRest(
            locked = getSystemService(android.app.KeyguardManager::class.java)?.isKeyguardLocked == true,
            blocked = sensitiveFocus(if (imeVisible) node else null),
            recents = pkg != null && pkg == homePackage && root?.let { r ->
                BubbleVisibilityPolicy.recentsViewIds(pkg).any { r.findAccessibilityNodeInfosByViewId(it).isNotEmpty() }
            } == true,
        )
        FrontApp.now.value = FrontApp.Now(pkg, home = pkg != null && pkg == homePackage, bubbleAllowed = allowed)
        app.bubbleAnywhere.value = settings.bubbleEverywhere && allowed
    }

    /** The focused input field is sensitive, keyboard up or not ([node], else the input focus: hardware keyboard, dismissed keyboard). */
    private fun sensitiveFocus(node: AccessibilityNodeInfo?): Boolean {
        val f = node ?: runCatching { findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull() ?: return false
        return BubbleVisibilityPolicy.isSensitiveField(
            f.inputType, f.isPassword, Build.VERSION.SDK_INT >= 34 && f.isAccessibilityDataSensitive,
        )
    }

    /** The home app (its recents screen hides the resting bubble). shortcut: read once, a new default launcher counts after a service restart. */
    private val homePackage: String? by lazy {
        runCatching {
            packageManager.resolveActivity(
                Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME), android.content.pm.PackageManager.MATCH_DEFAULT_ONLY,
            )?.activityInfo?.packageName
        }.getOrNull()
    }

    /** Our own fields get no Ready bubble and no insert, except a note editor's while it is in front ([OwnAppGate]). */
    private fun ownAppBlocked(pkg: String?) = OwnAppGate.blocks(pkg, packageName, app.ownScreens.front.value.dictationScreen)

    /** SoftKeyboardStateTracker: visible fraction of the IME window rect. */
    private fun imeVisibleFraction(w: AccessibilityWindowInfo): Float {
        val r = Rect(); w.getBoundsInScreen(r)
        if (r.height() <= 0) return 0f
        val screenH = resources.displayMetrics.heightPixels
        val visible = maxOf(0, screenH - r.top).coerceAtMost(r.height())
        return visible.toFloat() / r.height()
    }

    private fun rootForInsert(): AccessibilityNodeInfo? = rootInActiveWindow

    private fun focusedNode(): AccessibilityNodeInfo? = FocusedNodeFinder.find(this, rootForInsert(), keyboardVisible)

    // ---- AccessibilityBridge ----

    override suspend fun insertTextAndVerify(text: String): Boolean = withContext(Dispatchers.Main) {
        val r = coordinator.insertTextAndVerify(text)
        Log.i(TAG, "insert ${r.status} ${r.reason ?: ""} steps=${r.steps}")
        lastInsertSteps = listOfNotNull(r.status.name, r.reason?.name) + r.steps
        r.succeeded
    }

    /** D21: the last insertion's status + step trail, for the debug log. */
    @Volatile override var lastInsertSteps: List<String> = emptyList(); private set
    /** D21: the field pinned at dictation start is a password / sensitive field (debug log redacts it). */
    @Volatile override var startFieldProtected: Boolean = false; private set

    /** Pin [node] as the dictation / command target ([insertTarget], learn-from-edits). */
    private fun pinStart(pkg: String?, node: AccessibilityNodeInfo?) {
        startSnapshot = StartSnapshot(
            pkg ?: node?.packageName?.toString(),
            node?.let { FocusedNodeFinder.identityHash(it, true) },
            node?.let { FocusedNodeFinder.identityHash(it, false) },
        )
    }

    override fun captureFieldContext(): FieldContext? {
        val pkg = currentPackageName
        val node = focusedNode()
        pinStart(pkg, node)
        val editor = inputMethod?.focusedEditor ?: FocusedEditor.EMPTY
        val type = editor.inputType.takeIf { editor.packageName != null } ?: node?.inputType ?: 0
        startFieldProtected = dev.murmur.debug.DebugRedact.isProtectedField(
            type, node?.isPassword == true, Build.VERSION.SDK_INT >= 34 && node?.isAccessibilityDataSensitive == true,
        )
        if (node?.isPassword == true) return FieldContextBuilder.build(pkg, 0x81, null, 0, 0)
        val s = inputMethod?.readSurrounding(500, 500)
        // The node's whole text (without its hint); the IME only gives a window around the cursor.
        val nodeText = node?.let { NodeAdapter(it).snapshot() }?.let {
            dev.murmur.insert.TextMatching.readNodeText(it, editor.hintText, emptySet())
        }
        val ctx = if (s != null) {
            FieldContextBuilder.build(pkg, type, s.first, s.second, s.third)
        } else {
            // IME read null → node text with selection.
            FieldContextBuilder.build(pkg, type, nodeText, node?.textSelectionStart ?: -1, node?.textSelectionEnd ?: -1)
        }
        val gate = ScreenWords.Gate(
            pkg = pkg ?: node?.packageName?.toString(),
            fieldProtected = startFieldProtected || EditorInputType.isContentExtractionExcluded(type),
            userDenylist = app.settings.load().userDenylist,
        )
        return ScreenWords.attach(ctx, gate, { rootForInsert()?.let { ScreenNode(it, node) } }, nodeText, s?.first)
    }

    /**
     * Learn from my edits: re-read the field pinned at dictation start. Never for a password /
     * sensitive / content-excluded field or a banking app: those return no reader, and a field
     * that turns protected (or focus moving to another field or app) ends the watch before any
     * text is read.
     */
    override fun editReader(): dev.murmur.learn.FieldReader? {
        val snap = startSnapshot ?: return null
        if (startFieldProtected || BubbleVisibilityPolicy.isRestricted(snap.pkg)) return null
        return dev.murmur.learn.FieldReader { readEditedField(snap) }
    }

    private fun readEditedField(snap: StartSnapshot): dev.murmur.learn.FieldRead {
        val node = focusedNode() ?: return dev.murmur.learn.FieldRead.Unavailable
        if (node.packageName?.toString() != snap.pkg) return dev.murmur.learn.FieldRead.FocusChanged
        if (snap.looseHash != null && FocusedNodeFinder.identityHash(node, false) != snap.looseHash) return dev.murmur.learn.FieldRead.FocusChanged
        val editor = inputMethod?.focusedEditor ?: FocusedEditor.EMPTY
        val type = editor.inputType.takeIf { editor.packageName != null } ?: node.inputType
        if (dev.murmur.debug.DebugRedact.isProtectedField(type, node.isPassword, Build.VERSION.SDK_INT >= 34 && node.isAccessibilityDataSensitive) ||
            FocusedNodeFinder.isExcludedField(node) || EditorInputType.isContentExtractionExcluded(type)
        ) return dev.murmur.learn.FieldRead.FocusChanged
        val text = dev.murmur.insert.TextMatching.readNodeText(NodeAdapter(node).snapshot(), editor.hintText, emptySet())
        return text?.let { dev.murmur.learn.FieldRead.Text(it) } ?: dev.murmur.learn.FieldRead.Unavailable
    }

    // ---- Command Mode ----

    override fun captureCommand(): CommandTarget {
        runCatching { evaluateCurrentState() }
        val pkg = currentPackageName
        val node = focusedNode()
        pinStart(pkg, node)
        val editor = inputMethod?.focusedEditor ?: FocusedEditor.EMPTY
        val type = editor.inputType.takeIf { editor.packageName != null } ?: node?.inputType ?: 0
        val sensitive = Build.VERSION.SDK_INT >= 34 && node?.isAccessibilityDataSensitive == true
        startFieldProtected = dev.murmur.debug.DebugRedact.isProtectedField(type, node?.isPassword == true, sensitive)
        val appPkg = pkg ?: node?.packageName?.toString()
        CommandGuard.refusal(
            hasField = node != null || inputMethod?.isInputSessionActive == true, inputType = type,
            nodePassword = node?.let(FocusedNodeFinder::isExcludedField) == true, dataSensitive = sensitive,
            pkg = appPkg, userDenylist = app.settings.load().userDenylist, ownAppBlocked = ownAppBlocked(pkg),
        )?.let {
            Log.i(TAG, "command refused")
            return CommandTarget.Refused(it)
        }
        // The node: the whole text + selection (what ACTION_SET_TEXT rewrites).
        val nodeText = node?.let { dev.murmur.insert.TextMatching.readNodeText(NodeAdapter(it).snapshot(), editor.hintText, emptySet()) }
        val fromNode = SelectionSnapshot.of(nodeText, node?.textSelectionStart ?: -1, node?.textSelectionEnd ?: -1)
        if (fromNode?.hasSelection == true) return CommandTarget.Field(appPkg, fromNode)
        // The IME: a window around its selection (apps whose node hides the selection).
        val fromIme = inputMethod?.readSurrounding(COMMAND_WINDOW, COMMAND_WINDOW)?.let { SelectionSnapshot.of(it.first, it.second, it.third) }
        if (fromIme?.hasSelection == true) return CommandTarget.Field(appPkg, fromIme)
        // Text is selected but unreadable: refuse rather than turn "make it shorter" into new text at the cursor.
        if (inputMethod?.hasSelection == true) return CommandTarget.Refused(CommandTarget.UNREADABLE_SELECTION_MESSAGE)
        return CommandTarget.Field(appPkg, fromNode ?: fromIme)
    }

    // ---- Selected text on the mode wheel ----

    /** One read at a time, off the main thread; a read that hangs past its timeout leaves only this pool busy. */
    private val selectionPool = java.util.concurrent.Executors.newCachedThreadPool { Thread(it, "wheel-selection").apply { isDaemon = true } }

    /**
     * Called on the main thread when the wheel opens: at most [dev.murmur.command.SelectionRead.TIMEOUT_MS],
     * the queries run on [selectionPool]. Never on the lock screen. The app is checked on the node the
     * text comes from, not on the last window event's package.
     */
    override fun readSelection(): dev.murmur.command.SelectionRead.Selection? {
        if (getSystemService(android.app.KeyguardManager::class.java)?.isKeyguardLocked == true) return null
        val denylist = app.settings.load().userDenylist
        val blocked = { p: String? -> dev.murmur.debug.DebugRedact.isProtectedApp(p, denylist) || ownAppBlocked(p) }
        return dev.murmur.command.SelectionRead.bounded(selectionPool, dev.murmur.command.SelectionRead.TIMEOUT_MS) {
            val focused = runCatching { findFocus(AccessibilityNodeInfo.FOCUS_INPUT) }.getOrNull()
            val editor = inputMethod?.focusedEditor
            val imeProtected = editor?.packageName != null &&
                dev.murmur.policy.EditorInputType.let { it.isPassword(editor.inputType) || it.isContentExtractionExcluded(editor.inputType) }
            dev.murmur.command.SelectionRead.read(
                focused?.let(::SelectionNode),
                ime = { if (imeProtected) null else inputMethod?.selectedText() },
                root = { selectionRoot()?.let(::SelectionNode) },
                blocked = blocked,
            )
        }
    }

    /**
     * The app window under the bubble. The bubble's windows are not focusable, so the active window is the
     * app's; with TalkBack's touch exploration a touched overlay can become active, so then the focused
     * application window is used instead.
     */
    private fun selectionRoot(): AccessibilityNodeInfo? {
        val r = rootInActiveWindow
        if (r != null && r.packageName?.toString() != packageName) return r
        return runCatching {
            windows.firstOrNull { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_APPLICATION && it.isFocused }?.root
        }.getOrNull()?.takeIf { it.packageName?.toString() != packageName }
    }

    /** [dev.murmur.command.SelectionRead.Node] over a live node. */
    private class SelectionNode(private val n: AccessibilityNodeInfo) : dev.murmur.command.SelectionRead.Node {
        override val text: String? get() = n.text?.toString()
        override val selStart: Int get() = n.textSelectionStart
        override val selEnd: Int get() = n.textSelectionEnd
        override val isProtected: Boolean
            get() = FocusedNodeFinder.isExcludedField(n) || (Build.VERSION.SDK_INT >= 34 && n.isAccessibilityDataSensitive)
        override val isEditable: Boolean get() = FocusedNodeFinder.isEditable(n)
        override val isVisible: Boolean get() = n.isVisibleToUser
        override val pkg: String? get() = n.packageName?.toString()
        override val childCount: Int get() = n.childCount
        override fun child(i: Int) = n.getChild(i)?.let(::SelectionNode)
    }

    override suspend fun applyCommand(target: CommandTarget.Field, text: String): Boolean = withContext(Dispatchers.Main) {
        val sel = target.selection?.takeIf { it.hasSelection }
            // Nothing selected: the answer goes in at the cursor like a dictation.
            ?: return@withContext insertTextAndVerify(text)
        val node = focusedNode()
        val hint = inputMethod?.focusedEditor?.hintText
        val field = object : CommandField {
            override fun readText(): String? = node?.let {
                runCatching { it.refresh() }
                dev.murmur.insert.TextMatching.readNodeText(NodeAdapter(it).snapshot(), hint, emptySet())
            }
            override val canSetText: Boolean get() = node != null && NodeAdapter(node).canSetText
            override fun setText(text: String): Boolean = node != null && NodeAdapter(node).setText(text)
            override fun setCursor(at: Int): Boolean = node?.performAction(
                AccessibilityNodeInfo.ACTION_SET_SELECTION,
                android.os.Bundle().apply {
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, at)
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, at)
                },
            ) == true
            override fun imeSelectedText(): String? = inputMethod?.selectedText()
            override fun imeCommit(text: String): Boolean = inputMethod?.commitText(text) == true
        }
        val ok = runCatching { CommandApply.replaceSelection(sel, text, field) }.getOrDefault(false)
        lastInsertSteps = listOf(if (ok) "COMMAND_REPLACED" else "COMMAND_NOT_REPLACED")
        Log.i(TAG, "command replace ok=$ok")
        ok
    }

    override suspend fun sendKey(key: dev.murmur.core.PasteKey): Boolean = withContext(Dispatchers.Main) {
        val code = when (key) {
            dev.murmur.core.PasteKey.ENTER -> android.view.KeyEvent.KEYCODE_ENTER
            dev.murmur.core.PasteKey.TAB -> android.view.KeyEvent.KEYCODE_TAB
            dev.murmur.core.PasteKey.BREAK -> return@withContext true
        }
        val ok = inputMethod?.sendKey(code) == true
        Log.i(TAG, "sendKey $key ok=$ok")
        ok
    }

    override fun insertTarget(explicit: Boolean): dev.murmur.session.InsertTarget {
        runCatching { evaluateCurrentState() }
        val pkg = currentPackageName
        val node = focusedNode()
        val editor = inputMethod?.focusedEditor ?: FocusedEditor.EMPTY
        // The keyboard may have closed during processing (the node tier still inserts): judge the field, not the IME.
        val allowed = BubbleVisibilityPolicy.evaluate(
            BubbleVisibilityPolicy.Input(
                inputType = editor.inputType.takeIf { editor.packageName != null } ?: node?.inputType ?: 0,
                imeOptions = editor.imeOptions,
                packageName = if (pkg == packageName) null else pkg,
                nodePassword = node?.isPassword, imeVisible = true,
                notificationReplyContext = replyContext,
                accessibilityDataSensitive = Build.VERSION.SDK_INT >= 34 && node?.isAccessibilityDataSensitive == true,
            ),
            app.settings.load().userDenylist,
        ).show && !ownAppBlocked(pkg)
        val start = startSnapshot?.let { InsertGuard.Field(it.pkg, it.looseHash) }
        val now = InsertGuard.Field(pkg ?: node?.packageName?.toString(), node?.let { FocusedNodeFinder.identityHash(it, false) })
        val r = InsertGuard.check(start, now, allowed, explicit)
        if (r != dev.murmur.session.InsertTarget.OK) Log.i(TAG, "insert target $r (explicit=$explicit)")
        return r
    }

    override fun onDictationActive(active: Boolean) {
        scope.launch {
            if (active) keepAlive.arm(scope) else { keepAlive.disarm(); }
        }
    }

    // ---- InsertionEnvironment over the live service ----

    private inner class Environment : InsertionEnvironment {
        private fun im() = inputMethod
        override fun isInputSessionActive() = im()?.isInputSessionActive == true
        override fun hasSessionEverStarted() = im()?.hasSessionEverStarted == true
        override fun currentInputConnection(): InputConnectionPort? = im()?.connectionPort()
        override suspend fun awaitInputStart(timeoutMs: Long) = im()?.awaitNextInputStart(timeoutMs) ?: run { delay(timeoutMs); false }
        override fun imeBoundPackage() = im()?.focusedEditor?.packageName
        override fun focusedInputPackage() = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.packageName?.toString()
        override fun editorInputType() = im()?.focusedEditor?.takeIf { it.packageName != null }?.inputType
        override fun editorHint() = im()?.focusedEditor?.hintText
        override fun boundEditorRestarted() = im()?.focusedEditor?.restarted == true
        override fun isInNotificationReplyContext() = replyContext
        override fun currentPackage() = currentPackageName
        override fun dictationStartPackage() = startSnapshot?.pkg

        private fun nudgeTarget(): AccessibilityNodeInfo? = if (replyContext) null else focusedNode()

        override fun reacquireInputSession(): Boolean =
            nudgeTarget()?.performAction(AccessibilityNodeInfo.ACTION_FOCUS) == true

        override fun reacquireStaleSession(): Boolean {
            val n = nudgeTarget() ?: return false
            val cleared = n.performAction(AccessibilityNodeInfo.ACTION_CLEAR_FOCUS)
            var focused = n.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
            if (cleared && !focused) focused = n.performAction(AccessibilityNodeInfo.ACTION_FOCUS)
            return focused
        }

        override fun findFocusedInputNode(): EditableNode? = focusedNode()?.let(::NodeAdapter)

        override fun relocateDictationStartNode(): EditableNode? {
            val snap = startSnapshot ?: return null
            val root = rootForInsert() ?: return null
            val deadline = System.currentTimeMillis() + 2000
            snap.hash?.let { h ->
                FocusedNodeFinder.walk(root, 0, deadline) { FocusedNodeFinder.isEditable(it) && FocusedNodeFinder.identityHash(it, true) == h }
                    ?.let { return NodeAdapter(it) }
            }
            val loose = snap.looseHash ?: return null
            val matches = mutableListOf<AccessibilityNodeInfo>()
            FocusedNodeFinder.walk(root, 0, deadline) {
                if (FocusedNodeFinder.isEditable(it) && FocusedNodeFinder.identityHash(it, false) == loose) matches += it
                false
            }
            return matches.singleOrNull()?.let(::NodeAdapter) // unique match only
        }
    }

    private inner class KeepAliveDeps(private val env: Environment) : ImeKeepAlive.Deps {
        private fun anchorPkg() = startSnapshot?.pkg ?: currentPackageName
        private fun livenessExcluded(): Boolean {
            val t = env.editorInputType() ?: return true
            return EditorInputType.isContentExtractionExcluded(t) || BubbleVisibilityPolicy.isRestricted(anchorPkg())
        }
        private fun staleProbeSurface(p: String?) = PolicyLists.isRestartProne(p)
        override fun shouldSkip(): Boolean {
            val p = anchorPkg()
            return coordinator.pendingInsertions > 0 || coordinator.isLocked || !env.isInputSessionActive() ||
                replyContext || livenessExcluded() ||
                (PolicyLists.isKnownNullSurroundingText(p) && !staleProbeSurface(p)) ||
                env.imeBoundPackage() != p
        }
        override fun connection() = env.currentInputConnection()
        override fun inputSessionEpoch() = inputMethod?.epoch ?: 0L
        override fun onStaleTick() = staleProbeSurface(anchorPkg()) && env.reacquireStaleSession()
    }

    /** ClipData with EXTRA_IS_SENSITIVE so the system clip preview stays masked; removed after 60 s. */
    private inner class Clipboard : ClipboardPort {
        override fun copySensitive(text: String) {
            app.clipboard.copy(text)
            Toast.makeText(this@MurmurAccessibilityService, R.string.toast_copied_for_a_minute, Toast.LENGTH_SHORT).show()
        }
    }

    companion object {
        private const val TAG = "MurmurA11y"
        /** Command Mode via the IME: characters read on each side of the selection. */
        private const val COMMAND_WINDOW = 2000
    }
}
