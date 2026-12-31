package dev.murmur.bubble

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.hardware.input.InputManager
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.view.animation.OvershootInterpolator
import android.widget.FrameLayout
import android.widget.TextView
import dev.murmur.session.DictationState

/**
 * The `TYPE_APPLICATION_OVERLAY` bubble window. Never focusable (taking focus
 * would end the target field's IME session). Idle = attached but invisible and
 * click-through, so showing it again is instant.
 *
 * Also owns two click-through satellite windows: the live-preview line and the "Hide 15 min"
 * target shown while a resting bubble is dragged; the mode wheel a hold opens (D154), with
 * its list chooser; and the card shown once the bubble is hidden.
 */
class BubbleOverlay(
    private val context: Context,
    private val positionStore: BubblePositioner.Store,
    listener: BubbleView.Listener,
    /** A resting bubble was dropped on the hide target, or TalkBack's action asks the same; true = hidden for a while. */
    private val onSnoozeDrop: () -> Boolean,
    /** Debug log (event, message); never text content. */
    private val log: (String, String) -> Unit,
    private val wheelHost: WheelHost,
) {
    /** What the mode wheel offers and what its picks do (the service). */
    interface WheelHost {
        /** Null: a hold does nothing now (the repair alert). */
        fun wheelContent(): WheelContent?
        /** The wheel, or its list, opened. */
        fun onWheelOpen()
        /** The hovered slice changed: a short haptic tick. */
        fun onWheelTick()
        /** The selected text on screen, asked once per hold that opens the wheel (slice 11); null = none. */
        fun readSelection(): dev.murmur.command.SelectionRead.Selection? = null
        /** [selection]: the one the wheel opened with; a plugin then sends it instead of listening. */
        fun onWheelPick(item: WheelItem, selection: dev.murmur.command.SelectionRead.Selection?)
    }

    private val wm = context.getSystemService(WindowManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val density = context.resources.displayMetrics.density
    private val forwarding = object : BubbleView.Listener by listener {
        override fun onDragStart() { snapAnim?.cancel(); dragStarted(); listener.onDragStart() }
        override fun onDragBy(dx: Float, dy: Float) { moveBy(dx, dy); listener.onDragBy(dx, dy) }
        override fun onDragEnd() { dragEnded(); listener.onDragEnd() }
        override fun onHoldStart() = openWheel()
        override fun onHoldMove(x: Float, y: Float) = wheel.move(x, y)
        override fun onHoldEnd(x: Float, y: Float) = wheel.release(x, y)
        override fun onHoldCancel() = wheel.hide()
    }
    val view = BubbleView(context, forwarding).apply {
        contentDescription = "Murmur"
        // TalkBack: no slide needed. One action per first-page slice; More and the long press open the list of every item.
        accessibilityDelegate = object : View.AccessibilityDelegate() {
            override fun onInitializeAccessibilityNodeInfo(host: View, info: android.view.accessibility.AccessibilityNodeInfo) {
                super.onInitializeAccessibilityNodeInfo(host, info)
                if (canHide()) info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction(dev.murmur.R.id.bubble_action_hide, "Hide for 15 minutes"))
                val c = wheelHost.wheelContent() ?: return
                ModeWheel.accessibilityActions(c).forEachIndexed { i, it ->
                    info.addAction(android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction(WHEEL_ACTIONS[i], it.action))
                }
                if (!c.isEmpty) info.addAction(
                    android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction(android.view.accessibility.AccessibilityNodeInfo.ACTION_LONG_CLICK, "Choose a mode"),
                )
            }

            override fun performAccessibilityAction(host: View, action: Int, args: android.os.Bundle?): Boolean {
                if (action == dev.murmur.R.id.bubble_action_hide) return canHide() && onSnoozeDrop()
                val c = wheelHost.wheelContent() ?: return super.performAccessibilityAction(host, action, args)
                if (action == android.view.accessibility.AccessibilityNodeInfo.ACTION_LONG_CLICK && !c.isEmpty) { wheelHost.onWheelOpen(); chooser.show(c.shown); return true }
                val i = WHEEL_ACTIONS.indexOf(action)
                val item = ModeWheel.accessibilityActions(c).getOrNull(i) ?: return super.performAccessibilityAction(host, action, args)
                if (item == WheelItem.More) chooser.show(c.shown) else wheelHost.onWheelPick(item, null)
                return true
            }
        }
    }
    /** Transparent margin round the bubble so its drop shadow is not clipped by the window edge. */
    private val shadowPad = (BubbleColors.SHADOW_PAD_DP * density).toInt()
    private val root = FrameLayout(context).apply {
        descendantFocusability = ViewGroup.FOCUS_BLOCK_DESCENDANTS
        setPadding(shadowPad, shadowPad, shadowPad, shadowPad)
        clipChildren = false; clipToPadding = false
        addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT))
    }
    private val window = WindowAttachment(
        { wm.addView(root, win()) }, { wm.removeViewImmediate(root) }, { root.isAttachedToWindow }, android.os.SystemClock::elapsedRealtime,
    )
    private var watching = false
    /** Screen size the bubble was last placed for ([refit]). */
    private var placedW = 0
    private var placedH = 0
    private var snapAnim: ValueAnimator? = null
    private var visible = false

    private val maxAlpha = minOf(0.8f, context.getSystemService(InputManager::class.java)?.maximumObscuringOpacityForTouch ?: 0.8f)

    private val params = WindowManager.LayoutParams(
        WindowManager.LayoutParams.WRAP_CONTENT,
        WindowManager.LayoutParams.WRAP_CONTENT,
        WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
            WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
        PixelFormat.TRANSLUCENT,
    ).apply {
        gravity = Gravity.TOP or Gravity.START
        windowAnimations = 0
        title = "MurmurBubble"
    }

    /**
     * [params] holds the bubble's own top-left (all the positioning maths uses it); the window
     * itself sits [shadowPad] up-left of that so the padded root puts the bubble exactly there.
     */
    private val windowParams = WindowManager.LayoutParams()
    private fun win(): WindowManager.LayoutParams = windowParams.apply {
        // Drawn lifted above the keyboard; params keeps the resting spot, so the saved anchor is untouched.
        copyFrom(params); x = params.x - shadowPad; y = positioner().shownY(params.y, bubbleH()) - shadowPad
    }

    /** The bubble's drawn top, as last laid out by [win]. */
    private fun drawnY() = windowParams.y + shadowPad

    /** Keyboard's top edge in screen px (null = no keyboard), from the accessibility service. */
    private var keyboardTop: Int? = null

    /** The keyboard opened, closed or resized: lift the bubble above it, or put it back. */
    fun setKeyboardTop(top: Int?) {
        if (top == keyboardTop) return
        keyboardTop = top
        closeWheel() // its area and centre were for the old keyboard
        update()
        placeAgain()
    }

    /** The screen or the keyboard changed: the hide target and the card go where they belong now. */
    private fun placeAgain() {
        target.place(snoozeGeometry())
        if (target.shown) target.setNear(snoozeGeometry().isNear(centerX(), centerY()))
        hideCard.place(cardRoom(), ::cardSpot)
    }

    private fun positioner(): BubblePositioner {
        val m = context.resources.displayMetrics
        return BubblePositioner(m.widthPixels, m.heightPixels, m.density, positionStore, view.ui.scale, keyboardTop)
    }

    private fun dockedLeft() = positioner().side == BubblePositioner.Side.LEFT

    private fun bubbleW() = (BubbleGeometry.widthDp(view.ui) * density).toInt()
    private fun bubbleH() = (BubbleGeometry.heightDp(view.ui) * density).toInt()

    fun attach() {
        if (window.attached) return
        refit()
        applyVisibility(visible) // drawn before the window was up: nothing else may come to show it
        window.attach()
        startWatchdog()
    }

    /** After unlock: re-add a window the system dropped. */
    fun ensureAttached() {
        refit()
        if (window.ensure()) log("bubble_readded", "by=unlock")
    }

    /** The screen changed size (rotation, fold, resolution): back on the saved anchor, on screen. True = moved. */
    fun refit(): Boolean {
        val m = context.resources.displayMetrics
        val p = positioner().refit(placedW, placedH, bubbleW(), bubbleH()) ?: return false
        closeWheel() // rotated or resized: the wheel was laid out for the old screen
        snapAnim?.cancel()
        params.x = p.x; params.y = p.y
        placedW = m.widthPixels; placedH = m.heightPixels
        update()
        placeAgain()
        return true
    }

    fun detach() {
        main.removeCallbacksAndMessages(null)
        watching = false
        window.detach()
        preview.hide()
        target.hide()
        wheel.hide()
        chooser.hide()
        picker.hide()
        hideCard.hide()
    }

    fun render(ui: BubbleUi) {
        val oldW = bubbleW()
        val oldH = bubbleH()
        val rescaled = ui.scale != view.ui.scale
        view.update(ui.copy(dockedLeft = dockedLeft()))
        val refitted = refit() // at the new size
        val dictating = ui.state is DictationState.Recording || ui.state is DictationState.Processing
        val keepOn = if (dictating) WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON else 0
        params.flags = (params.flags and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON.inv()) or keepOn
        if (rescaled) {
            // "Bubble size" changed: back to the saved anchor with the margins at the new size.
            snapAnim?.cancel()
            val p = positioner().position(bubbleW(), bubbleH())
            params.x = p.x; params.y = p.y
        } else if (!refitted) {
            // Docked right, the bubble grows leftwards; keep it vertically centred on its anchor.
            val newW = bubbleW()
            if (dragging) params.x -= (newW - oldW) / 2 // the dot grows under the finger
            else if (newW != oldW && params.x + oldW / 2 > context.resources.displayMetrics.widthPixels / 2) params.x -= newW - oldW
            val newH = bubbleH()
            if (newH != oldH) params.y -= (newH - oldH) / 2
            // A wide row at a large size can be wider than the gap to the far edge.
            if (newW != oldW || newH != oldH) positioner().clampDrag(params.x, params.y, newW, newH).let { params.x = it.x; params.y = it.y }
            // Let go of, it shrinks on its way to the edge: the edge is elsewhere for the new size.
            if ((newW != oldW || newH != oldH) && snapAnim?.isRunning == true) glideTo(positioner().position(newW, newH))
        }
        applyVisibility(ui.visible)
        if (!ui.visible) { preview.hide(); picker.hide() }
        // The wheel and the list belong to a resting, shown bubble: a dictation starting or the bubble hiding closes them.
        if (!ui.visible || !ui.resting) closeWheel()
        if (!canHide()) target.hide()
        if (!ui.resting) hideCard.hide()
    }

    /** Live preview / hint line (null hides it). */
    fun renderPreview(line: PreviewContent.Line?) {
        if (line == null || !visible) { preview.hide(); return }
        preview.show(line)
        placePreview()
    }

    private fun applyVisibility(show: Boolean) {
        visible = show
        params.alpha = if (show) maxAlpha else 0f
        params.flags = if (show) params.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv()
        else params.flags or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
        update()
    }

    /**
     * D179: while the lock-screen run covers the keyguard, the bubble and its card line show there (Android hides an
     * overlay over a covered lock screen unless it has this flag); off again when the run's screen goes.
     */
    @Suppress("DEPRECATION")
    fun showOverLockScreen(on: Boolean) {
        val f = WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED
        for (p in listOf(params, preview.lp)) p.flags = if (on) p.flags or f else p.flags and f.inv()
        update()
    }

    private fun update() {
        if (window.attached) runCatching { wm.updateViewLayout(root, win()) }
        if (preview.shown) placePreview()
    }

    private fun moveBy(dx: Float, dy: Float) {
        val c = positioner().clampDrag((params.x + dx).toInt(), (params.y + dy).toInt(), bubbleW(), bubbleH(), aboveKeyboard = true)
        params.x = c.x; params.y = c.y
        update()
        if (target.shown) target.setNear(snoozeGeometry().isNear(centerX(), centerY()))
    }

    private fun centerX() = params.x + bubbleW() / 2f
    private fun centerY() = params.y + bubbleH() / 2f

    private fun snoozeGeometry(): SnoozeTarget {
        val m = context.resources.displayMetrics
        val screen = wm.currentWindowMetrics
        val bar = screen.windowInsets.getInsets(android.view.WindowInsets.Type.navigationBars()).bottom
        // Above the keyboard too: it covers overlays, and a dragged bubble can't go under it.
        return SnoozeTarget(m.widthPixels, minOf(screen.bounds.height() - bar, wheelArea().bottom.toInt()), m.density)
    }

    private var dragging = false
    private val showTarget = Runnable { if (canHide()) target.show(snoozeGeometry()) }

    /** Only a bubble at rest can be hidden: not a running dictation, a message or the repair alert. */
    private fun canHide(): Boolean = view.ui.let { it.visible && it.resting && !it.repair }

    private fun dragStarted() {
        params.y = drawnY() // the drag moves the bubble from where it is drawn, not from under the keyboard
        dragging = true
        if (canHide()) main.postDelayed(showTarget, SnoozeTarget.SHOW_AFTER_DRAG_MS)
    }

    private fun dragEnded() {
        main.removeCallbacks(showTarget)
        dragging = false
        val onTarget = target.shown && snoozeGeometry().isNear(centerX(), centerY())
        target.hide()
        if (onTarget && onSnoozeDrop()) {
            // Snoozed: go back to the saved anchor so it reappears where it was.
            val p = positioner().position(bubbleW(), bubbleH())
            params.x = p.x; params.y = p.y
            update()
            return
        }
        snapToEdge()
    }

    private fun snapToEdge() {
        glideTo(positioner().snap(params.x, params.y, bubbleW(), bubbleH()))
        view.update(view.ui.copy(dockedLeft = dockedLeft()))
    }

    private fun glideTo(p: BubblePositioner.Pos) {
        val sx = params.x; val sy = params.y
        snapAnim?.cancel()
        snapAnim = ValueAnimator.ofFloat(0f, 1f).apply {
            duration = 300
            interpolator = OvershootInterpolator(0.8f)
            addUpdateListener {
                val f = it.animatedValue as Float
                params.x = (sx + (p.x - sx) * f).toInt(); params.y = (sy + (p.y - sy) * f).toInt()
                update()
            }
            start()
        }
    }

    private fun placePreview() {
        val m = context.resources.displayMetrics
        val p = PreviewPlacement.place(
            params.x, drawnY(), bubbleW(), bubbleH(), preview.measuredHeight(m.widthPixels),
            m.widthPixels, (10 * density).toInt(), (24 * density).toInt(),
        )
        preview.moveTo(p)
    }

    /** Watchdog: every 15 s ([WindowAttachment.tick]); one loop however often [attach] is retried. */
    private fun startWatchdog() {
        if (watching) return
        watching = true
        main.postDelayed(object : Runnable {
            override fun run() {
                when (window.tick(visible)) {
                    WindowAttachment.Tick.LOST -> if (view.ui.state == DictationState.Ready) log("bubble_hidden", "why=window_detached")
                    WindowAttachment.Tick.READDED -> log("bubble_readded", "by=watchdog")
                    else -> Unit
                }
                main.postDelayed(this, 15_000)
            }
        }, 15_000)
    }

    private companion object {
        val WHEEL_ACTIONS = intArrayOf(
            dev.murmur.R.id.wheel_action_0, dev.murmur.R.id.wheel_action_1, dev.murmur.R.id.wheel_action_2,
            dev.murmur.R.id.wheel_action_3, dev.murmur.R.id.wheel_action_4, dev.murmur.R.id.wheel_action_5,
        )
    }

    private fun satelliteParams(w: Int, h: Int, gravity: Int, title: String) = WindowManager.LayoutParams(
        w, h, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
        PixelFormat.TRANSLUCENT,
    ).apply { this.gravity = gravity; windowAnimations = 0; this.title = title; alpha = maxAlpha }

    private val preview = PreviewWindow()
    private val target = TargetWindow()
    private val wheel = WheelWindow()
    private val chooser = ChooserWindow()
    /** D211's contact pick list, or what can be done about an error: an Error state, so the wheel's closing rules don't apply. */
    private val picker = ChooserWindow()

    /** [rows] (a label and a detail, or "") to tap one of, under [title], beside the bubble until [hidePick]. */
    fun showPick(title: String, rows: List<Pair<String, String>>, onPick: (Int) -> Unit, onClose: () -> Unit) {
        if (!visible) return
        picker.open(WheelChooserView(context, title, rows, onPick, onClose), "$title, ${rows.size} options", outsideHides = false)
    }

    fun hidePick() = picker.hide()

    /** The open pick list, for tests; null when closed. */
    internal val pickView: View? get() = picker.v

    private val hideCard = HideCard(context)

    /** The open card, for tests; null when closed. */
    internal val hideCardView: View? get() = hideCard.view

    /** The hide target, for tests; null when it isn't shown. */
    internal val targetView: View? get() = target.view

    /** Says what hiding did, where the bubble rests; [rows]: a label and what it does. */
    fun showHideCard(title: String, detail: String?, rows: List<Pair<String, () -> Unit>>) =
        hideCard.show(title, detail, rows, cardRoom(), ::cardSpot)

    private fun cardRoom() = wheelArea().let { it.bottom.toInt() - it.top.toInt() }

    private fun cardSpot(cw: Int, ch: Int): BubblePositioner.Pos {
        val area = wheelArea()
        val w = bubbleW(); val h = bubbleH()
        val p = positioner().position(w, h)
        val screenW = context.resources.displayMetrics.widthPixels
        val top = area.top.toInt()
        return BubblePositioner.Pos(
            (if (p.x + w / 2 < screenW / 2) p.x else p.x + w - cw).coerceIn(0, maxOf(0, screenW - cw)),
            positioner().shownY(p.y, h).coerceIn(top, maxOf(top, area.bottom.toInt() - ch)),
        )
    }

    fun closeHideCard() = hideCard.hide()

    private fun closeWheel() { wheel.hide(); chooser.hide() }

    /** The open list chooser, for tests; null when closed. */
    internal val chooserView: View? get() = chooser.v

    /** The open hold's wheel, for tests; null when closed. */
    internal val wheelSession: WheelSession? get() = wheel.session

    /** Long press: the mode wheel round the bubble's main button; with TalkBack's touch exploration, the list. */
    private fun openWheel() {
        chooser.hide()
        val c = wheelHost.wheelContent()?.let { ModeWheel.forSelection(it, wheelHost.readSelection()) } ?: return
        if (c.isEmpty) return
        wheelHost.onWheelOpen()
        val a11y = context.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
        if (a11y?.isTouchExplorationEnabled == true) {
            chooser.show(c.shown, c.selection)
            return
        }
        wheel.show(c)
    }

    /** The area the wheel may use, screen px: below the status bar, above the keyboard (overlays sit under it). */
    private fun wheelArea(): ModeWheel.Area {
        val m = context.resources.displayMetrics
        val bottom = keyboardTop?.takeIf { it >= m.heightPixels * BubblePositioner.MIN_KEYBOARD_TOP_FRACTION } ?: m.heightPixels
        return ModeWheel.Area(0f, 24 * density, m.widthPixels.toFloat(), bottom.toFloat())
    }

    private inner class WheelWindow {
        private val v = ModeWheelView(context)
        private var shown = false
        private val dwell = object : Runnable {
            override fun run() {
                val s = v.session ?: return
                if (s.tick(android.os.SystemClock.uptimeMillis())) { wheelHost.onWheelTick(); v.invalidate() }
            }
        }
        private val lp = WindowManager.LayoutParams(
            WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or
                WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT,
        ).apply { gravity = Gravity.TOP or Gravity.START; windowAnimations = 0; title = "MurmurWheel"; alpha = maxAlpha }

        /** What this hold offers, selection included: a release on More lists these, not a fresh read. */
        private var content: WheelContent? = null
        val session: WheelSession? get() = v.session

        fun show(c: WheelContent) {
            content = c
            val loc = IntArray(2).also(view::getLocationOnScreen)
            val h = view.height.toFloat()
            val cx = loc[0] + h / 2; val cy = loc[1] + h / 2
            val side = if (cx < context.resources.displayMetrics.widthPixels / 2) BubblePositioner.Side.LEFT else BubblePositioner.Side.RIGHT
            val area = wheelArea()
            val s = WheelSession(c, density) { n -> ModeWheel.layout(n, cx, cy, side, area, density) }
            v.area = area; v.session = s
            if (!shown) runCatching { wm.addView(v, lp) }.onSuccess { shown = true }
            v.post { IntArray(2).also(v::getLocationOnScreen).let { v.originX = it[0].toFloat(); v.originY = it[1].toFloat() }; v.invalidate() }
            v.announceForAccessibility("Modes, ${s.items.size} options")
        }

        fun move(x: Float, y: Float) {
            val s = v.session ?: return
            if (s.move(x, y, android.os.SystemClock.uptimeMillis())) {
                main.removeCallbacks(dwell)
                if (s.hovered != null) wheelHost.onWheelTick()
                if (s.hoveredItem == WheelItem.More || s.hoveredItem == WheelItem.Back) main.postDelayed(dwell, ModeWheel.DWELL_MS)
            }
            v.invalidate()
        }

        fun release(x: Float, y: Float) {
            val s = v.session ?: return
            val c = s.items
            val out = s.release(x, y, android.os.SystemClock.uptimeMillis())
            val content = content
            hide()
            when (out) {
                is WheelSession.Outcome.Pick -> wheelHost.onWheelPick(out.item, content?.selection)
                WheelSession.Outcome.List -> content?.let { chooser.show(it.shown, it.selection) }
                WheelSession.Outcome.Cancel -> log("wheel", "cancel options=${c.size}")
            }
        }

        fun hide() {
            main.removeCallbacks(dwell)
            v.session = null
            content = null
            if (shown) runCatching { wm.removeView(v) }
            shown = false
        }
    }

    /** The list chooser card next to the bubble; its ✕ closes it, and a touch outside it unless opened without. */
    private inner class ChooserWindow {
        var v: View? = null; private set
        private val lp = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT,
        ).apply { gravity = Gravity.TOP or Gravity.START; windowAnimations = 0; title = "MurmurChooser" }

        /** [items]: every item the wheel offers (built-ins and plugins), so each is reachable from the list. */
        fun show(items: List<WheelItem>, selection: dev.murmur.command.SelectionRead.Selection? = null) {
            val ps = items.filter { it != WheelItem.More && it != WheelItem.Back }
            open(WheelChooserView(context, ps, { hide(); wheelHost.onWheelPick(it, selection) }, ::hide), "Choose a mode, ${ps.size} options")
        }

        fun open(card: View, announce: String, outsideHides: Boolean = true) {
            hide()
            val root = object : FrameLayout(context) {
                override fun onTouchEvent(e: android.view.MotionEvent): Boolean {
                    if (outsideHides && e.actionMasked == android.view.MotionEvent.ACTION_OUTSIDE) hide()
                    return super.onTouchEvent(e)
                }
            }.apply { addView(card) }
            val m = context.resources.displayMetrics
            root.measure(View.MeasureSpec.makeMeasureSpec(m.widthPixels, View.MeasureSpec.AT_MOST), View.MeasureSpec.UNSPECIFIED)
            val w = root.measuredWidth; val h = root.measuredHeight
            val gap = (8 * density).toInt()
            val area = wheelArea()
            // Beside the bubble on its docked side, above it when there is room, else below; always on screen.
            lp.x = if (params.x + bubbleW() / 2 < m.widthPixels / 2) params.x else params.x + bubbleW() - w
            lp.x = lp.x.coerceIn(0, maxOf(0, m.widthPixels - w))
            val above = drawnY() - gap - h
            lp.y = (if (above >= area.top) above else drawnY() + bubbleH() + gap).coerceIn(area.top.toInt(), maxOf(area.top.toInt(), area.bottom.toInt() - h))
            runCatching { wm.addView(root, lp) }.onSuccess { v = root }
            root.announceForAccessibility(announce)
        }

        fun hide() {
            v?.let { runCatching { wm.removeView(it) } }
            v = null
        }
    }

    private inner class PreviewWindow {
        var shown = false; private set
        private val text = TextView(context).apply {
            // Design tooltip: vast-950 rounded rect (12dp), sand-50 14sp/20sp text, 8×12dp padding.
            setTextColor(BubbleColors.onSurface); textSize = 14f; maxLines = 3; ellipsize = TextUtils.TruncateAt.START
            setLineHeight(TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 20f, resources.displayMetrics).toInt())
            maxWidth = (280 * density).toInt()
            setPadding((12 * density).toInt(), (8 * density).toInt(), (12 * density).toInt(), (8 * density).toInt())
            background = GradientDrawable().apply { cornerRadius = 12 * density; setColor(BubbleColors.surface) }
        }
        val lp = satelliteParams(
            WindowManager.LayoutParams.WRAP_CONTENT, WindowManager.LayoutParams.WRAP_CONTENT, Gravity.TOP or Gravity.START, "MurmurPreview",
        )

        fun show(line: PreviewContent.Line) {
            text.text = line.text
            text.alpha = if (line.dim) 0.6f else 1f
            // A command's answer reads from its start (up to CARD_LINES); a live line keeps its newest words.
            text.maxLines = if (line.card) PreviewContent.CARD_LINES else 3
            text.ellipsize = if (line.card) TextUtils.TruncateAt.END else TextUtils.TruncateAt.START
            if (!shown) { runCatching { wm.addView(text, lp) }.onSuccess { shown = true } }
        }

        fun measuredHeight(screenW: Int): Int {
            text.measure(View.MeasureSpec.makeMeasureSpec(screenW, View.MeasureSpec.AT_MOST), View.MeasureSpec.UNSPECIFIED)
            return text.measuredHeight
        }

        fun moveTo(p: PreviewPlacement.Place) {
            lp.gravity = Gravity.TOP or (if (p.alignRight) Gravity.END else Gravity.START)
            lp.x = p.x; lp.y = p.y
            if (shown) runCatching { wm.updateViewLayout(text, lp) }
        }

        fun hide() { if (shown) runCatching { wm.removeView(text) }; shown = false }
    }

    private inner class TargetWindow {
        val shown get() = view != null
        var view: HideTargetView? = null; private set
        private val lp = satelliteParams(0, 0, Gravity.TOP or Gravity.START, "MurmurSnooze").apply {
            flags = flags or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS // the bubble's own coordinates
        }

        fun show(g: SnoozeTarget) {
            if (shown) return
            val v = HideTargetView(context)
            v.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
            lp.width = v.measuredWidth; lp.height = v.measuredHeight
            centre(g)
            if (runCatching { wm.addView(v, lp) }.isSuccess) view = v
        }

        private fun centre(g: SnoozeTarget) {
            val (cx, cy) = g.center()
            lp.x = (cx - lp.width / 2f).toInt(); lp.y = (cy - lp.height / 2f).toInt()
        }

        fun place(g: SnoozeTarget) { view?.let { centre(g); runCatching { wm.updateViewLayout(it, lp) } } }

        fun setNear(n: Boolean) { view?.near = n }

        fun hide() { view?.let { runCatching { wm.removeView(it) } }; view = null }
    }
}

/** The "✕ Hide 15 min" pill ([SnoozeTarget]), as large as it gets when the bubble is [near]. */
internal class HideTargetView(context: Context) : View(context) {
    private val d = resources.displayMetrics.density
    var near = false
        set(v) { if (v != field) { field = v; invalidate() } }
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.surface }
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.onSurface; style = Paint.Style.STROKE; strokeWidth = 2 * d; strokeCap = Paint.Cap.ROUND }
    /** Sets the light ring off from a light app. */
    private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.shadow; style = Paint.Style.STROKE; strokeWidth = d }
    private val label = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.onSurface; isFakeBoldText = true }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) = setMeasuredDimension(
        ((SnoozeTarget.WIDTH_DP * SnoozeTarget.NEAR_SCALE + 4) * d).toInt(), ((SnoozeTarget.HEIGHT_DP * SnoozeTarget.NEAR_SCALE + 4) * d).toInt(),
    )

    override fun onDraw(c: Canvas) {
        if (near) c.scale(SnoozeTarget.NEAR_SCALE, SnoozeTarget.NEAR_SCALE, width / 2f, height / 2f)
        val w = SnoozeTarget.WIDTH_DP * d; val h = SnoozeTarget.HEIGHT_DP * d
        c.translate((width - w) / 2, (height - h) / 2)
        c.drawRoundRect(0f, 0f, w, h, h / 2, h / 2, fill)
        c.drawRoundRect(d, d, w - d, h - d, h / 2, h / 2, ring)
        c.drawRoundRect(-d / 2, -d / 2, w + d / 2, h + d / 2, h / 2, h / 2, edge)
        // Follows the font size as far as the pill has room.
        label.textSize = 18 * d
        val room = w - 2 * 20 * d - 32 * d
        label.textSize *= minOf(resources.configuration.fontScale, room / label.measureText(TEXT))
        val left = (w - label.measureText(TEXT) - 32 * d) / 2
        c.drawText(TEXT, left + 32 * d, h / 2 - (label.descent() + label.ascent()) / 2, label)
        val cx = left + 11 * d; val r = 5.5f * d
        c.drawLine(cx - r, h / 2 - r, cx + r, h / 2 + r, ring); c.drawLine(cx - r, h / 2 + r, cx + r, h / 2 - r, ring)
    }

    private companion object { const val TEXT = "Hide 15 min" }
}
