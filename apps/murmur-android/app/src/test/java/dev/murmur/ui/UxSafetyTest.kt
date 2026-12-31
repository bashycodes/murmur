package dev.murmur.ui

import dev.murmur.TestMurmurApp
import dev.murmur.data.Carousel
import dev.murmur.data.Plugins
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Looking at the app changes nothing: no screen writes a setting, a file or a History row by being opened, scrolled and left. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = TestMurmurApp::class, qualifiers = "w360dp-h640dp")
class UxSafetyTest {
    private val phone = UxPhone()

    @Before fun setUp() = phone.setUp()
    @After fun tearDown() = phone.tearDown()

    @Test fun openingAScreenChangesNothing() {
        val on = Plugins.rows(phone.app.settings.voiceActions).getOrThrow().filter { it.offered }.map { it.id }
        assertEquals(13, phone.app.settings.load().carousel.wheel(on).size)
        assertEquals(false, phone.app.settings.load().carousel.shows(Carousel.COPY_LAST))

        val changes = ArrayList<String>()
        var was = phone.kept()
        for ((name, i) in phone.screens()) {
            phone.visit(i)
            val now = phone.kept()
            for (k in (was.keys + now.keys).filter { was[it] != now[it] }) changes += "$name: $k was ${was[k]}, is ${now[k]}"
            was = now
        }
        assertEquals("", changes.joinToString("\n"))
    }
}
