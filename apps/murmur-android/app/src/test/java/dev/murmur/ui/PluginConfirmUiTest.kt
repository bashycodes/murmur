package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.bubble.BubbleButton
import dev.murmur.bubble.BubbleGeometry
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.BubbleUi
import dev.murmur.bubble.BubbleView
import dev.murmur.bubble.PreviewContent
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.session.DictationState
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.texts
import dev.murmur.ui.UiTestKit.walk
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper
import java.io.File

/** D209: the editor's Ask before sending and webhook body template, and the ask-first card by the bubble. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PluginConfirmUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val outDir = File("build/reports/screens/plugin-confirm").apply { mkdirs() }

    @After fun restore() { Plugins.native = before }

    private val template = """{"session":"default","chatId":"{{fields.to}}","text":"{{fields.message}}"}"""
    private val chat = FakePluginsNative.SAMPLE[0].copy(
        name = "Message a friend", hasAi = true, body = template, confirm = true,
        ai = """{"prompt":"A chat message.","fields":[{"name":"to"},{"name":"message"}]}""",
    )

    private fun editor(id: String) =
        Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, id)).setup().get()

    private fun button(a: PluginEditorActivity, text: String) =
        walk(a.window.decorView).first { it is android.widget.Button && it.text == text && it.isShown }

    @Test fun theEditorShowsAndSavesTheBodyTemplateAndAskBeforeSending() {
        fake.rows = listOf(chat)
        app.settings.acceptPluginHost("hooks.example.com")
        val a = editor(chat.id)
        assertTrue(PluginEditorActivity.ASK in texts(a))
        assertTrue(a.ask!!.isChecked)
        assertEquals(template, a.body!!.text)
        UiTestKit.shot(a, "plugin-confirm", "editor-body-and-ask.png")
        button(a, "Save").performClick(); idle()
        val e = fake.edits.last()
        assertEquals(template, e.getString("body"))
        assertTrue(e.getBoolean("confirm"))
        a.ask!!.isChecked = false
        button(a, "Save").performClick(); idle()
        assertFalse(fake.edits.last().getBoolean("confirm"))
    }

    @Test fun aBodyThatIsNotJsonIsRefusedWithItsReason() {
        fake.rows = listOf(chat)
        app.settings.acceptPluginHost("hooks.example.com")
        app.settings.voiceActions = "before"
        fake.saveError = "body template isn't valid JSON (placeholders go inside quotes)"
        val a = editor(chat.id)
        a.body!!.text = """{"text":{{text}}}"""
        button(a, "Save").performClick(); idle()
        assertEquals("nothing saved", "before", app.settings.voiceActions)
        assertEquals(View.VISIBLE, a.body!!.error.visibility)
        assertEquals("Body template isn't valid JSON (placeholders go inside quotes)", a.body!!.error.text.toString())
    }

    @Test fun aPastePluginHasNoAskSwitch() {
        fake.rows = FakePluginsNative.SAMPLE
        val a = editor("va_0002")
        assertFalse(PluginEditorActivity.ASK in texts(a))
        button(a, "Save").performClick(); idle()
        assertFalse(fake.edits.last().getBoolean("confirm"))
    }

    @Test fun theAskFirstCardByTheBubble() {
        val state = DictationState.Error(DictationState.ErrorKind.PluginConfirm("to: Dana\nmessage: I'm 10 minutes late", "Message a friend"))
        val line = PreviewContent.line(state, null, null, enabled = false)!!
        assertEquals("Send to Message a friend?\nto: Dana\nmessage: I'm 10 minutes late", line.text)
        assertTrue(line.card)
        val u = BubbleUi(state)
        assertEquals(116f, BubbleGeometry.widthDp(u))
        assertEquals(listOf(BubbleButton.SEND, BubbleButton.DISMISS), BubbleGeometry.slots(u, 232f, 112f, { it * 2 }).map { it.button })
        val listener = object : BubbleView.Listener {
            override fun onTap(button: BubbleButton) = Unit
            override fun onDragStart() = Unit
            override fun onDragBy(dx: Float, dy: Float) = Unit
            override fun onDragEnd() = Unit
        }
        val store = object : BubblePositioner.Store {
            override fun load(): BubblePositioner.Saved? = null
            override fun save(s: BubblePositioner.Saved) = Unit
        }
        val host = object : BubbleOverlay.WheelHost {
            override fun wheelContent(): dev.murmur.bubble.WheelContent? = null
            override fun onWheelOpen() = false
            override fun onWheelEmpty(notice: Boolean) = Unit
            override fun onWheelTick() = Unit
            override fun onWheelPick(item: dev.murmur.bubble.WheelItem, selection: dev.murmur.command.SelectionRead.Selection?) = Unit
        }
        val overlay = BubbleOverlay(ctx, store, listener, { false }, { _, _ -> }, host)
        overlay.attach()
        overlay.render(u)
        overlay.renderPreview(line)
        ShadowLooper.idleMainLooper()
        val preview = BubbleOverlay::class.java.getDeclaredField("preview").apply { isAccessible = true }.get(overlay)
        val card = preview.javaClass.getDeclaredField("text").apply { isAccessible = true }.get(preview) as TextView
        // Drawn on a plain light app, the bubble on the right with the card beside it.
        val d = ctx.resources.displayMetrics.density
        val w = ctx.resources.displayMetrics.widthPixels; val h = (360 * d).toInt()
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#e8e6e1"))
        val bubble = BubbleView(ctx, listener)
        bubble.update(u)
        bubble.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        bubble.layout(0, 0, bubble.measuredWidth, bubble.measuredHeight)
        val bx = w - 20 * d - bubble.measuredWidth; val by = 200 * d
        c.save(); c.translate(bx, by); bubble.draw(c); c.restore()
        card.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.AT_MOST), View.MeasureSpec.UNSPECIFIED)
        card.layout(0, 0, card.measuredWidth, card.measuredHeight)
        c.save(); c.translate(w - 20 * d - card.measuredWidth, by - 12 * d - card.measuredHeight); card.draw(c); c.restore()
        File(outDir, "bubble-ask-first-card.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
