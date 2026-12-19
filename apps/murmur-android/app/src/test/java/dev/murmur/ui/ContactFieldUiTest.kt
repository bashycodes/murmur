package dev.murmur.ui

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.view.View
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.bubble.BubbleButton
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePositioner
import dev.murmur.bubble.BubbleUi
import dev.murmur.bubble.BubbleView
import dev.murmur.bubble.PreviewContent
import dev.murmur.data.Contact
import dev.murmur.data.FakePluginsNative
import dev.murmur.data.Plugins
import dev.murmur.session.DictationState
import dev.murmur.session.DictationState.ErrorKind
import dev.murmur.ui.UiTestKit.idle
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

/** D211: the editor's Contact field, and the pick list / "No contact named …" card by the bubble (synthetic contacts). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ContactFieldUiTest {
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }
    private val ctx get() = RuntimeEnvironment.getApplication()
    private val app get() = MurmurApp.of(ctx)
    private val outDir = File("build/reports/screens/contact-field").apply { mkdirs() }

    @After fun restore() { Plugins.native = before }

    private val chat = FakePluginsNative.SAMPLE[0].copy(
        name = "Message a friend", hasAi = true, body = """{"phone":"{{fields.to.phone}}","text":"{{fields.message}}"}""",
        ai = """{"prompt":"A chat message.","fields":[{"name":"to","contact":true},{"name":"message"}]}""",
    )
    private val sams = listOf(Contact(1, "Sam Rivera", "15550104"), Contact(2, "Sam Cohen", "15550105"))

    private val listener = object : BubbleView.Listener {
        override fun onTap(button: BubbleButton) = Unit
        override fun onDragStart() = Unit
        override fun onDragBy(dx: Float, dy: Float) = Unit
        override fun onDragEnd() = Unit
    }

    private fun overlay(u: BubbleUi): BubbleOverlay {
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
        return BubbleOverlay(ctx, store, listener, { false }, { _, _ -> }, host).also { it.attach(); it.render(u) }
    }

    /** The bubble on the right of a plain light app, [card] above it. */
    private fun draw(u: BubbleUi, card: View, name: String) {
        val d = ctx.resources.displayMetrics.density
        val w = ctx.resources.displayMetrics.widthPixels; val h = (480 * d).toInt()
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#e8e6e1"))
        val bubble = BubbleView(ctx, listener)
        bubble.update(u)
        bubble.measure(View.MeasureSpec.UNSPECIFIED, View.MeasureSpec.UNSPECIFIED)
        bubble.layout(0, 0, bubble.measuredWidth, bubble.measuredHeight)
        val bx = w - 20 * d - bubble.measuredWidth; val by = h - 80 * d
        c.save(); c.translate(bx, by); bubble.draw(c); c.restore()
        card.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.AT_MOST), View.MeasureSpec.UNSPECIFIED)
        card.layout(0, 0, card.measuredWidth, card.measuredHeight)
        c.save(); c.translate(w - 20 * d - card.measuredWidth, by - 12 * d - card.measuredHeight); card.draw(c); c.restore()
        File(outDir, name).outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    @Test fun theEditorSavesTheContactField() {
        fake.rows = listOf(chat)
        app.settings.acceptPluginHost("hooks.example.com")
        val a = Robolectric.buildActivity(PluginEditorActivity::class.java, PluginEditorActivity.edit(ctx, chat.id)).setup().get()
        assertEquals("to", a.aiContact.text)
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }.performClick(); idle()
        val fields = fake.edits.last().getJSONObject("ai").getJSONArray("fields")
        assertTrue(fields.getJSONObject(0).getBoolean("contact"))
        assertFalse(fields.getJSONObject(1).has("contact"))
        a.aiContact.text = "who"
        walk(a.window.decorView).first { it is android.widget.Button && it.text == "Save" }.performClick(); idle()
        assertEquals("No field named who", a.aiContact.error.text.toString())
    }

    @Test fun thePickListOffersTheMatchesAndATapPicksOne() {
        val pick = ErrorKind.ContactPick("to", "Sam", sams)
        val state = DictationState.Error(ErrorKind.PluginConfirm("to: Sam\nmessage: I'm 10 minutes late", "Message a friend", pick = pick))
        assertEquals("the list instead of the card", null, PreviewContent.line(state, null, null, enabled = false))
        val u = BubbleUi(state)
        val o = overlay(u)
        var picked: Int? = null
        o.showPick(PreviewContent.whichContact(pick).uppercase(), sams.map { it.name to "+${it.phone}" }, { picked = it }, {})
        ShadowLooper.idleMainLooper()
        val rows = walk(o.pickView!!).filter { it.isClickable && it.contentDescription != null && it.contentDescription != "Close" }
        assertEquals(listOf("Sam Rivera. +15550104", "Sam Cohen. +15550105"), rows.map { it.contentDescription.toString() })
        assertTrue("WHICH SAM?" in walk(o.pickView!!).filterIsInstance<TextView>().map { it.text.toString() })
        draw(u, walk(o.pickView!!).filterIsInstance<dev.murmur.bubble.WheelChooserView>().single(), "pick-list.png")
        rows[1].performClick()
        assertEquals(1, picked)
        o.hidePick()
        assertEquals(null, o.pickView)
    }

    @Test fun noContactShowsTheCardWithoutSend() {
        val state = DictationState.Error(ErrorKind.PluginConfirm("to: Jordan\nmessage: hi", "Message a friend", pick = ErrorKind.ContactPick("to", "Jordan", emptyList())))
        val line = PreviewContent.line(state, null, null, enabled = false)!!
        assertEquals("Send to Message a friend?\nNo contact named Jordan", line.text)
        val u = BubbleUi(state)
        val o = overlay(u)
        o.renderPreview(line)
        ShadowLooper.idleMainLooper()
        val preview = BubbleOverlay::class.java.getDeclaredField("preview").apply { isAccessible = true }.get(o)
        val card = preview.javaClass.getDeclaredField("text").apply { isAccessible = true }.get(preview) as TextView
        draw(u, card, "no-contact.png")
    }
}
