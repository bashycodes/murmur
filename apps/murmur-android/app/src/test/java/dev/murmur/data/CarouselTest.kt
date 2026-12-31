package dev.murmur.data

import dev.murmur.data.Carousel.Companion.AUTO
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
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, COPY_LAST, plugin("a"), plugin("b"), plugin("c"), AUTO), c.keys(ids))
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("a"), plugin("b"), plugin("c"), AUTO), c.wheel(ids))
    }

    @Test fun autoNeedsTwoPluginsItCanPick() {
        // D187: selected-text plugins are listed but Auto never picks one.
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("a"), plugin("b"), plugin("c")), Carousel().wheel(ids, routable = 1))
        assertEquals(null, Carousel().withAutoPlaced(ids, routable = 1))
    }

    @Test fun fixedOrderIsExactlyTheShownItemsInOrder() {
        val c = Carousel(order = listOf(plugin("b"), TRANSLATE, plugin("a"), READ_ALOUD), hidden = setOf(plugin("a"), COMMAND))
        assertEquals(listOf(plugin("b"), TRANSLATE, READ_ALOUD, COPY_LAST, plugin("c"), AUTO), c.wheel(ids))
    }

    @Test fun withEveryItemOffTheWheelStillOffersCopyLast() {
        assertEquals(listOf(COPY_LAST), Carousel(hidden = Carousel().keys(ids).toSet()).wheel(ids))
    }

    @Test fun migrationFreezesTodaysMostUsedOrderThenNewPluginsGoLast() {
        val c = Carousel.migrate(null, null, mapOf("c" to 3, "b" to 1, "a" to 0))
        assertEquals("nothing moves on upgrade", listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("c"), plugin("b"), plugin("a"), AUTO), c.wheel(ids))
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("c"), plugin("b"), plugin("a"), plugin("new"), AUTO), c.wheel(ids + "new"))
        assertEquals("starts no longer reorder it", c.wheel(ids), c.wheel(ids))
    }

    @Test fun deletedPluginsDropOutAndNewOnesFollowShown() {
        val c = Carousel(order = listOf(plugin("gone"), plugin("b"), COMMAND))
        assertEquals(listOf(plugin("b"), COMMAND, READ_ALOUD, TRANSLATE, COPY_LAST, plugin("a"), plugin("new"), AUTO), c.keys(listOf("a", "b", "new")))
        assertTrue(c.shows(plugin("new")))
    }

    @Test fun movingSwapsWithTheNeighbourAndStopsAtTheEnds() {
        val c = Carousel()
        val keys = c.keys(ids)
        val up = c.moved(keys, plugin("a"), -1)
        assertEquals(listOf(READ_ALOUD, COMMAND, TRANSLATE, plugin("a"), COPY_LAST, plugin("b"), plugin("c"), AUTO), up.keys(ids))
        assertEquals(c, c.moved(keys, READ_ALOUD, -1))
        assertEquals(c, c.moved(keys, AUTO, +1))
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

    @Test fun autoIsListedAndShownOnlyWithTwoOrMorePlugins() {
        val c = Carousel()
        assertFalse(AUTO in c.keys(listOf("a")))
        assertFalse(AUTO in c.keys(emptyList()))
        assertTrue(AUTO in c.wheel(listOf("a", "b")))
        assertFalse(AUTO in c.withShown(AUTO, false).wheel(listOf("a", "b")))
    }

    @Test fun autoIsStoredLastWhenItFirstShowsSoLaterPluginsFollowIt() {
        val c = Carousel(order = listOf(plugin("b"), READ_ALOUD))
        val placed = c.withAutoPlaced(listOf("a", "b"))!!
        assertEquals(listOf(plugin("b"), READ_ALOUD, COMMAND, TRANSLATE, COPY_LAST, plugin("a"), AUTO), placed.order)
        assertEquals(null, placed.withAutoPlaced(listOf("a", "b", "new")))
        assertEquals(placed.order + plugin("new"), placed.keys(listOf("a", "b", "new")))
        assertEquals("one plugin: no Auto yet", null, c.withAutoPlaced(listOf("a")))
    }
}
