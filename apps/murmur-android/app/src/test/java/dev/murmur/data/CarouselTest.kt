package dev.murmur.data

import dev.murmur.data.Carousel.Companion.COMMAND
import dev.murmur.data.Carousel.Companion.COPY_LAST
import dev.murmur.data.Carousel.Companion.READ_ALOUD
import dev.murmur.data.Carousel.Companion.TRANSLATE
import dev.murmur.data.Carousel.Companion.plugin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** D168: the Carousel's items, order, show / hide and the migration from the settings it replaced. */
class CarouselTest {
    private val ids = listOf("a", "b", "c")

    @Test fun byDefaultEveryItemButCopyLastShowsBuiltInsFirst() {
        val c = Carousel()
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, COPY_LAST, plugin("a"), plugin("b"), plugin("c")), c.keys(ids))
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("a"), plugin("b"), plugin("c")), c.wheel(ids, emptyMap()))
    }

    @Test fun mostUsedFirstKeepsTheModesThenSortsPluginsTiesInListOrder() {
        val c = Carousel(order = listOf(plugin("a"), TRANSLATE, plugin("b"), COMMAND))
        assertEquals(listOf(TRANSLATE, COMMAND, READ_ALOUD, plugin("c"), plugin("b"), plugin("a")), c.wheel(ids, mapOf("c" to 3, "b" to 1)))
        assertEquals("ties keep the user's order", listOf(plugin("a"), plugin("b"), plugin("c")), c.wheel(ids, emptyMap()).filter { it.startsWith(Carousel.PLUGIN) })
    }

    @Test fun fixedOrderIsExactlyTheShownItemsInOrder() {
        val c = Carousel(order = listOf(plugin("b"), TRANSLATE, plugin("a"), READ_ALOUD), hidden = setOf(plugin("a"), COMMAND), mostUsed = false)
        assertEquals(listOf(plugin("b"), TRANSLATE, READ_ALOUD, COPY_LAST, plugin("c")), c.wheel(ids, mapOf("c" to 9)))
    }

    @Test fun deletedPluginsDropOutAndNewOnesFollowShown() {
        val c = Carousel(order = listOf(plugin("gone"), plugin("b"), COMMAND))
        assertEquals(listOf(plugin("b"), COMMAND, READ_ALOUD, TRANSLATE, COPY_LAST, plugin("a"), plugin("new")), c.keys(listOf("a", "b", "new")))
        assertTrue(c.shows(plugin("new")))
    }

    @Test fun movingSwapsWithTheNeighbourAndStopsAtTheEnds() {
        val c = Carousel()
        val keys = c.keys(ids)
        val up = c.moved(keys, plugin("a"), -1)
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("a"), COPY_LAST, plugin("b"), plugin("c")), up.keys(ids))
        assertEquals(c, c.moved(keys, READ_ALOUD, -1))
        assertEquals(c, c.moved(keys, plugin("c"), +1))
    }

    @Test fun showAndHide() {
        val c = Carousel().withShown(plugin("a"), false).withShown(COPY_LAST, true)
        assertFalse(c.shows(plugin("a")))
        assertTrue(c.shows(COPY_LAST))
    }

    @Test fun migrationKeepsWhatTheWheelShowed() {
        assertEquals("defaults: When text is selected, Translate automatic", Carousel(), Carousel.migrate(null, null))
        assertEquals(Carousel(), Carousel.migrate("selection", true))
        assertEquals(Carousel(), Carousel.migrate("always", null))
        assertEquals(setOf(COPY_LAST, COMMAND), Carousel.migrate("off", null).hidden)
        assertEquals(setOf(COPY_LAST, TRANSLATE), Carousel.migrate("selection", false).hidden)
    }
}
