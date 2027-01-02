package dev.murmur.bubble

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.RectF
import android.graphics.Shader
import android.graphics.drawable.Drawable
import android.graphics.drawable.GradientDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import dev.murmur.R
import dev.murmur.data.Plugins
import dev.murmur.ui.Tokens

/**
 * Draws one hold's mode wheel ([WheelSession]) full screen, in screen px offset by the view's own position:
 * the dimmed disc round the bubble, the slices (the hovered one grown with its label), and the tip line
 * (or, once, [ModeWheel.NOTICE]). Not touchable: the bubble's window keeps the finger.
 */
@SuppressLint("ViewConstructor")
class ModeWheelView(context: Context) : View(context) {
    private val d = resources.displayMetrics.density
    var session: WheelSession? = null
        set(v) { field = v; invalidate() }
    /** Show [ModeWheel.NOTICE] in the tip line (the first hold after hold-to-talk went away). */
    var notice = false
    /** Where this view's top-left sits on screen; the session works in screen px. */
    var originX = 0f
    var originY = 0f
    /** The area slices may use (screen px), for the label and tip placement. */
    var area = ModeWheel.Area(0f, 0f, 0f, 0f)

    private val disc = Paint(Paint.ANTI_ALIAS_FLAG)
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { setShadowLayer(4 * d, 0f, 2 * d, Color.argb(0x80, 0, 0, 0)) }
    private val ring = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val glyph = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER; isFakeBoldText = true }
    private val label = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 12 * d; isFakeBoldText = true; color = BubbleColors.surface }
    private val labelBg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.onSurface }
    private val tipText = Paint(Paint.ANTI_ALIAS_FLAG).apply { textSize = 14 * d; color = BubbleColors.onSurface }
    private val tipBg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.surface; setShadowLayer(4 * d, 0f, 2 * d, BubbleColors.shadow) }
    private val tipEdge = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = BubbleColors.raised; style = Paint.Style.STROKE; strokeWidth = d }
    private val icons = HashMap<Int, Drawable>()

    override fun onDraw(c: Canvas) {
        val s = session ?: return
        c.save()
        c.translate(-originX, -originY)
        val l = s.layout
        val outer = l.radius + 48 * d
        disc.shader = RadialGradient(
            l.cx, l.cy, outer, intArrayOf(alpha(0.85f), alpha(0.6f), Color.TRANSPARENT), floatArrayOf(0f, 0.7f, 1f), Shader.TileMode.CLAMP,
        )
        c.drawCircle(l.cx, l.cy, outer, disc)
        val hovered = s.hovered
        // The hovered slice last, so it is drawn over its neighbours.
        val order = l.slices.indices.sortedBy { it == hovered }
        for (i in order) slice(c, s.items[i], l.slices[i], i == hovered)
        hovered?.let { tag(c, s.items[it].label, l.slices[it], l) }
        tip(c, if (notice) ModeWheel.NOTICE else s.tip(), l)
        c.restore()
    }

    private fun alpha(a: Float) = Color.argb((255 * a).toInt(), Color.red(BubbleColors.surface), Color.green(BubbleColors.surface), Color.blue(BubbleColors.surface))

    /** Background and glyph colour: the plugin's accent (as in the Plugins list; Auto's bolt always glows), else the neutral raised grey. */
    private fun colours(it: WheelItem): Pair<Int, Int> = if (it is WheelItem.Plugin) when (if (it.id == Plugins.AUTO) Plugins.Accent.GLOW else Plugins.accent(it.id)) {
        Plugins.Accent.FATHOM -> Tokens.DARK.routePhoneBg to Tokens.DARK.routePhoneFg
        Plugins.Accent.DAWN -> Tokens.DARK.routeServerBg to Tokens.DARK.routeServerFg
        Plugins.Accent.GLOW -> Tokens.DARK.routeCloudBg to Tokens.DARK.routeCloudFg
    } else Tokens.DARK.badgeNeutralBg to BubbleColors.onSurface

    private fun icon(it: WheelItem): Int? = when (it) {
        WheelItem.More -> R.drawable.ic_lw_more
        WheelItem.Back -> R.drawable.ic_lw_back
        WheelItem.ReadAloud -> R.drawable.ic_lw_read_aloud
        is WheelItem.Plugin -> dev.murmur.ui.PluginIcons.res(it.icon) ?: when (it.sink) {
            "paste" -> R.drawable.ic_lw_plugin_paste
            "popup" -> R.drawable.ic_lw_plugin_popup
            "script" -> R.drawable.ic_lw_plugin_script
            Plugins.AUTO -> R.drawable.ic_lw_plugin_auto
            else -> R.drawable.ic_lw_plugin_webhook
        }
        else -> null
    }

    private fun slice(c: Canvas, it: WheelItem, p: ModeWheel.Pt, hover: Boolean) {
        val r = ModeWheel.SLICE_DP * d * (if (hover) ModeWheel.HOVER_SCALE else 1f)
        val (bg, fg) = colours(it)
        fill.color = bg
        c.drawCircle(p.x, p.y, r, fill)
        ring.color = if (hover) BubbleColors.onSurface else Color.parseColor("#464544")
        ring.strokeWidth = (if (hover) 2f else 1f) * d
        c.drawCircle(p.x, p.y, r - ring.strokeWidth / 2, ring)
        val box = r * 0.92f
        val res = icon(it)
        if (res != null) {
            val dr = icons.getOrPut(res) { context.getDrawable(res)!!.mutate() }
            dr.setTint(fg)
            val h = (box / 2).toInt()
            dr.setBounds((p.x - h).toInt(), (p.y - h).toInt(), (p.x + h).toInt(), (p.y + h).toInt())
            dr.draw(c)
        } else {
            glyph.color = fg
            glyph.textSize = box * 0.85f
            c.drawText(when (it) { WheelItem.Command -> "✎"; WheelItem.CopyLast -> "⧉"; else -> "⇄" }, p.x, p.y - (glyph.descent() + glyph.ascent()) / 2, glyph)
        }
    }

    /** The hovered slice's name in a light pill just outside the ring (never over a neighbour), kept on screen. */
    private fun tag(c: Canvas, text: String, p: ModeWheel.Pt, l: ModeWheel.Layout) {
        val padX = 10 * d; val h = 22 * d
        val t = TextUtils.ellipsize(text, android.text.TextPaint(label), area.right - area.left - 2 * padX - 16 * d, TextUtils.TruncateAt.END).toString()
        val w = label.measureText(t) + 2 * padX
        val r = ModeWheel.SLICE_DP * ModeWheel.HOVER_SCALE * d
        // Outward from the bubble's centre through the slice: neighbours lie along the arc, not out here.
        val len = maxOf(1f, kotlin.math.hypot(p.x - l.cx, p.y - l.cy))
        val ux = (p.x - l.cx) / len; val uy = (p.y - l.cy) / len
        val reach = r + 6 * d + kotlin.math.abs(ux) * w / 2 + kotlin.math.abs(uy) * h / 2
        val left = (p.x + ux * reach - w / 2).coerceIn(area.left + 8 * d, maxOf(area.left + 8 * d, area.right - 8 * d - w))
        val top = (p.y + uy * reach - h / 2).coerceIn(area.top, maxOf(area.top, area.bottom - h))
        c.drawRoundRect(RectF(left, top, left + w, top + h), h / 2, h / 2, labelBg)
        c.drawText(t, left + padX, top + h / 2 - (label.descent() + label.ascent()) / 2, label)
    }

    /** The tip line, centred across the screen, above the wheel (below it when there is no room). */
    private fun tip(c: Canvas, text: String, l: ModeWheel.Layout) {
        val padX = 12 * d; val h = 36 * d
        val maxW = area.right - area.left - 32 * d
        val t = TextUtils.ellipsize(text, android.text.TextPaint(tipText), maxW - 2 * padX, TextUtils.TruncateAt.END).toString()
        val w = tipText.measureText(t) + 2 * padX
        val r = ModeWheel.SLICE_DP * ModeWheel.HOVER_SCALE * d
        val topSlice = l.slices.minOfOrNull { it.y } ?: l.cy
        val bottomSlice = l.slices.maxOfOrNull { it.y } ?: l.cy
        var top = topSlice - r - 38 * d - h
        if (top < area.top + 8 * d) top = bottomSlice + r + 38 * d
        val left = (area.left + area.right - w) / 2
        c.drawRoundRect(RectF(left, top, left + w, top + h), 12 * d, 12 * d, tipBg)
        c.drawRoundRect(RectF(left, top, left + w, top + h), 12 * d, 12 * d, tipEdge)
        c.drawText(t, left + padX, top + h / 2 - (tipText.descent() + tipText.ascent()) / 2, tipText)
    }
}

/**
 * The list chooser behind More (and TalkBack's long press): every item the wheel offers, plugins with what
 * they do, scrolling past five, with a close control. [onPick] gets the row's index; [onClose] the ✕.
 * D211's contact pick list is the same card under its own [title].
 */
@SuppressLint("ViewConstructor")
class WheelChooserView(
    context: Context, title: String, items: List<Pair<String, String>>, onPick: (Int) -> Unit, onClose: () -> Unit,
) : LinearLayout(context) {
    /** The mode list: each item's label and a plugin's detail line. */
    constructor(context: Context, items: List<WheelItem>, onPick: (WheelItem) -> Unit, onClose: () -> Unit) :
        this(context, "PICK A MODE", items.map { it.label to (it as? WheelItem.Plugin)?.detail.orEmpty() }, { onPick(items[it]) }, onClose)

    private val d = resources.displayMetrics.density
    private fun px(v: Int) = (v * d).toInt()

    init {
        orientation = VERTICAL
        background = GradientDrawable().apply { cornerRadius = 16 * d; setColor(BubbleColors.surface); setStroke(px(1), BubbleColors.raised) }
        clipToOutline = true
        val head = LinearLayout(context).apply {
            gravity = Gravity.CENTER_VERTICAL
            setPadding(px(14), px(2), px(2), px(2))
            addView(TextView(context).apply {
                text = title; textSize = 12f; letterSpacing = 0.06f; setTextColor(Tokens.DARK.badgeNeutralFg); paint.isFakeBoldText = true
            }, LayoutParams(0, LayoutParams.WRAP_CONTENT, 1f))
            addView(ImageView(context).apply {
                setImageResource(R.drawable.ic_lw_close); setColorFilter(BubbleColors.onSurface)
                scaleType = ImageView.ScaleType.CENTER; contentDescription = "Close"
                setOnClickListener { onClose() }
            }, LayoutParams(px(48), px(48)))
        }
        addView(head)
        val list = LinearLayout(context).apply { orientation = VERTICAL }
        for ((i, p) in items.withIndex()) list.addView(LinearLayout(context).apply {
            val (label, detail) = p
            orientation = VERTICAL
            gravity = Gravity.CENTER_VERTICAL
            minimumHeight = px(56)
            setPadding(px(16), px(6), px(16), px(6))
            addView(TextView(context).apply { text = label; textSize = 15f; setTextColor(BubbleColors.onSurface) })
            if (detail.isNotEmpty()) addView(TextView(context).apply { text = detail; textSize = 12f; setTextColor(Tokens.DARK.badgeNeutralFg); maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END })
            isClickable = true
            setOnClickListener { onPick(i) }
            contentDescription = listOf(label, detail).filter { it.isNotEmpty() }.joinToString(". ")
        })
        addView(ScrollView(context).apply { addView(list) }, LayoutParams(LayoutParams.MATCH_PARENT, minOf(items.size, 5) * px(56) + if (items.size > 5) px(28) else 0))
        layoutParams = FrameLayout.LayoutParams(px(280), FrameLayout.LayoutParams.WRAP_CONTENT)
    }
}
