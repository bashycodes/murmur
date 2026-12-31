package dev.murmur.bubble

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityManager
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.ui.Tokens
import dev.murmur.ui.messageMs

/**
 * What stands where the bubble was after it was hidden: a sentence and what can be done about it. A window of its own,
 * since the bubble's is hidden. A tap outside or the time closes it; the time stands still under a finger.
 */
internal class HideCard(private val context: Context) {
    private val wm = context.getSystemService(WindowManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val d = context.resources.displayMetrics.density
    private fun px(v: Int) = (v * d).toInt()
    private val close = Runnable { hide() }

    var view: View? = null; private set

    /** [place]: the top-left corner for this width and height. A row closes the card, then acts. */
    fun show(title: String, detail: String?, rows: List<Pair<String, () -> Unit>>, maxHeight: Int, place: (Int, Int) -> BubblePositioner.Pos) {
        hide()
        val exploring = context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true
        // TalkBack: read at one's own pace, so it needs a way to close; never longer than what it says is true.
        val stays = if (exploring) BubblePresence.SNOOZE_MS else messageMs(context).toLong()
        val root = @SuppressLint("ViewConstructor") object : ScrollView(context) {
            override fun dispatchTouchEvent(e: MotionEvent): Boolean {
                when (e.actionMasked) {
                    MotionEvent.ACTION_OUTSIDE -> { hide(); return true }
                    MotionEvent.ACTION_DOWN -> main.removeCallbacks(close)
                    MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> if (view === this) main.postDelayed(close, stays)
                }
                return super.dispatchTouchEvent(e)
            }
        }.apply {
            background = GradientDrawable().apply { cornerRadius = 16 * d; setColor(BubbleColors.surface); setStroke(px(1), BubbleColors.raised) }
            clipToOutline = true
            addView(LinearLayout(context).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(0, px(6), 0, px(6))
                addView(LinearLayout(context).apply {
                    orientation = LinearLayout.VERTICAL
                    setPadding(px(16), px(10), px(16), px(8))
                    addView(text(title, BubbleColors.onSurface))
                    if (detail != null) addView(text(detail, Tokens.DARK.badgeNeutralFg))
                })
                for ((label, act) in rows + (if (exploring) listOf("Close" to {}) else emptyList())) addView(text(label, BubbleColors.onSurface).apply {
                    paint.isFakeBoldText = true
                    gravity = Gravity.CENTER_VERTICAL
                    minHeight = px(52)
                    setPadding(px(16), px(6), px(16), px(6))
                    setOnClickListener { hide(); act() }
                })
            })
        }
        val lp = WindowManager.LayoutParams(
            px(WIDTH_DP), 0, WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_WATCH_OUTSIDE_TOUCH or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT,
        ).apply { gravity = Gravity.TOP or Gravity.START; windowAnimations = 0; this.title = "MurmurHidden" }
        fit(root, lp, maxHeight, place)
        if (runCatching { wm.addView(root, lp) }.isFailure) return
        view = root
        main.postDelayed(close, stays)
        root.announceForAccessibility(listOfNotNull(title, detail).joinToString(" "))
    }

    /** The open card again, where the screen or the keyboard leaves room now. */
    fun place(maxHeight: Int, place: (Int, Int) -> BubblePositioner.Pos) {
        val v = view ?: return
        val lp = v.layoutParams as WindowManager.LayoutParams
        fit(v, lp, maxHeight, place)
        runCatching { wm.updateViewLayout(v, lp) }
    }

    private fun fit(v: View, lp: WindowManager.LayoutParams, maxHeight: Int, place: (Int, Int) -> BubblePositioner.Pos) {
        v.measure(View.MeasureSpec.makeMeasureSpec(lp.width, View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        lp.height = minOf(v.measuredHeight, maxHeight)
        place(lp.width, lp.height).let { lp.x = it.x; lp.y = it.y }
    }

    fun hide() {
        main.removeCallbacks(close)
        view?.let { runCatching { wm.removeView(it) } }
        view = null
    }

    private fun text(s: String, color: Int) = TextView(context).apply {
        text = s
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 15f)
        setTextColor(color)
        textDirection = View.TEXT_DIRECTION_FIRST_STRONG
        setLineSpacing(px(3).toFloat(), 1f)
    }

    private companion object { const val WIDTH_DP = 280 }
}
