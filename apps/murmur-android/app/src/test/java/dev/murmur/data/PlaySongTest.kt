package dev.murmur.data

import android.app.Dialog
import android.content.pm.PackageInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.view.View
import android.view.ViewGroup
import dev.murmur.MurmurApp
import dev.murmur.ui.PluginsActivity
import dev.murmur.ui.UiTestKit.idle
import dev.murmur.ui.UiTestKit.walk
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowDialog
import java.io.File

/** D209: the "Play a song" template: its fields, the query Tasker gets, its setup and the picker row. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = MurmurApp::class, qualifiers = "w411dp-h1400dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PlaySongTest {
    private val app get() = RuntimeEnvironment.getApplication()
    private val fake = FakePluginsNative()
    private val before = Plugins.native.also { Plugins.native = fake }

    @After fun restore() { Plugins.native = before }

    private fun body(fields: String) = """{"text":"t","raw":"t","app":"","time":"","fields":$fields}"""
    private fun fieldsOf(fields: String) = JSONObject(PlaySong.prepare(body(fields)).getOrThrow().first).getJSONObject("fields")

    @Test fun theTemplateIsATaskerOneWithSongAndArtist() {
        val t = Plugins.TEMPLATES.single { it.id == PlaySong.TEMPLATE }
        assertEquals("Play a song", t.title)
        assertEquals("tasker", t.sink)
        assertEquals(listOf("song", "artist"), t.ai!!.second.map { it.name })
        assertTrue("Hebrew names stay as said", "Hebrew" in t.ai!!.first)
        assertTrue(t.useWhen.isNotBlank() && t.icon == "music_note")
        assertEquals("play Bohemian Rhapsody by Queen", Plugins.sampleFor(PlaySong.TEMPLATE))
    }

    @Test fun theQueryJoinsSongAndArtistAndSkipsAMissingArtist() {
        assertEquals("Bohemian Rhapsody Queen", fieldsOf("""{"song":" Bohemian Rhapsody ","artist":"Queen"}""").getString("query"))
        val f = fieldsOf("""{"song":"שיר לדוגמה","artist":null}""")
        assertEquals("שיר לדוגמה", f.getString("query"))
        assertEquals("no literal %artist in Tasker", "", f.getString("artist"))
        assertEquals("Playing “Yellow”", PlaySong.prepare(body("""{"song":"Yellow"}""")).getOrThrow().second)
    }

    @Test fun noSongReachesNothing() {
        var sent = false
        for (f in listOf("{}", """{"song":null}""", """{"song":"  "}""")) {
            assertEquals(PluginOutcome.Failed(PlaySong.NO_SONG), PlaySong.run(body(f)) { sent = true; PluginOutcome.Sent("") })
        }
        assertTrue(!sent)
    }

    @Test fun aRunBroadcastsItsOwnActionWithTheExtras() {
        shadowOf(app.packageManager).installPackage(PackageInfo().apply { packageName = "net.dinglisch.android.taskerm" })
        val hook = Plugins.tasker
        try {
            Plugins.tasker = { name, b, action -> TaskerOutput.send(app, name, b, action) }
            fake.reply = JSONObject().put("outcome", "tasker").put("body", body("""{"song":"Yellow","artist":"Coldplay"}""")).toString()
            val out = Plugins.run(PluginSend("""{"template":"${PlaySong.TEMPLATE}"}""", "Play a song", "t", "t", "", 0))
            assertEquals(PluginOutcome.Sent("Playing “Yellow”"), out)
            val i = shadowOf(app).broadcastIntents.last()
            assertEquals(PlaySong.ACTION, i.action)
            assertEquals(listOf("Yellow", "Coldplay", "Yellow Coldplay"), listOf("song", "artist", "query").map { i.getStringExtra(it) })
        } finally { Plugins.tasker = hook }
    }

    @Test fun theSetupIsAWorkingSendIntent() {
        val s = PlaySong.SETUP
        for (line in listOf("Action: ${PlaySong.ACTION}", "Action: android.media.action.MEDIA_PLAY_FROM_SEARCH",
            "Extra: query:%query", "Extra: android.intent.extra.focus:vnd.android.cursor.item/audio",
            "Extra: android.intent.extra.title:%song", "Package: com.spotify.music", "Target: Activity")) assertTrue(line, line in s.lines())
        assertTrue("Tasker's Send Intent has three extras", s.lines().count { it.startsWith("Extra: ") } <= 3)
        assertTrue("MurmurPlaySong" in s)
    }

    @Test fun thePickerListsTheTemplate() {
        val a = Robolectric.buildActivity(PluginsActivity::class.java).setup().get()
        PluginsActivity::class.java.getDeclaredMethod("pickTemplate").apply { isAccessible = true }.invoke(a)
        idle()
        val d: Dialog = ShadowDialog.getLatestDialog()
        val root = d.window!!.decorView
        val texts = walk(root).filterIsInstance<android.widget.TextView>().map { it.text.toString() }
        assertTrue("Play a song" in texts && "Plays a song on Spotify, via Tasker." in texts)
        // Drawn whole for the owner (app/build/reports/screens/plugins/).
        val col = d.findViewById<ViewGroup>(android.R.id.content).getChildAt(0)
        col.measure(View.MeasureSpec.makeMeasureSpec(root.width.coerceAtLeast(1233), View.MeasureSpec.EXACTLY), View.MeasureSpec.UNSPECIFIED)
        col.layout(0, 0, col.measuredWidth, col.measuredHeight)
        val bmp = Bitmap.createBitmap(col.measuredWidth, col.measuredHeight, Bitmap.Config.ARGB_8888)
        col.draw(Canvas(bmp))
        val dir = File("build/reports/screens/plugins").apply { mkdirs() }
        File(dir, "template-picker-play-song.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }
}
