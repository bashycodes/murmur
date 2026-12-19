package dev.murmur.data

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** D211: a contact field's lookup, on synthetic contacts (names and numbers are invented). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class ContactsTest {
    private val book = listOf(
        Contact(1, "Dana Levi", "15550100", mobile = false),
        Contact(1, "Dana Levi", "15550101", mobile = true),
        Contact(2, "Dana", "15550102"),
        Contact(3, "Zoë Park", "15550103"),
        Contact(4, "Sam Rivera", "15550104"),
        Contact(5, "Sam Cohen", "15550105"),
        Contact(6, "דנה כהן", "972505550106", mobile = true),
        Contact(7, "Alex Moran", "15550107", mobile = true),
        Contact(7, "Alex Moran", "15550108", mobile = false),
    )

    private fun names(spoken: String) = Contacts.match(spoken, book).map { it.name }

    @Test fun anExactWholeNameWinsOverFirstNames() {
        assertEquals(listOf("Dana Levi"), names("Dana Levi"))
        assertEquals("exact beats a first-name match", listOf("Dana"), names("Dana"))
    }

    @Test fun caseAndAccentsAreIgnored() {
        assertEquals(listOf("Dana Levi"), names("DANA levi"))
        assertEquals(listOf("Zoë Park"), names("zoe park"))
        assertEquals("a first name alone", listOf("Zoë Park"), names("Zoe"))
    }

    @Test fun hebrewNamesMatchWithOrWithoutPoints() {
        assertEquals(listOf("דנה כהן"), names("דנה"))
        assertEquals(listOf("דנה כהן"), names("דָּנָה"))
        assertEquals(listOf("דנה כהן"), names("דנה כהן"))
    }

    @Test fun severalFirstNameMatchesAreAllOffered() {
        assertEquals(listOf("Sam Rivera", "Sam Cohen"), names("Sam"))
    }

    @Test fun noMatchOrNoNameFindsNothing() {
        assertEquals(listOf<String>(), names("Jordan"))
        assertEquals(listOf<String>(), names(" "))
        assertEquals("no partial matches", listOf<String>(), names("Ale"))
    }

    @Test fun theSameNameAndNumberTwiceIsOneRow() {
        val twice = listOf(Contact(8, "Riley Park", "15550109"), Contact(9, "Riley Park", "15550109"), Contact(10, "Riley Stone", "15550110"))
        assertEquals(listOf("Riley Park", "Riley Stone"), Contacts.match("Riley", twice).map { it.name })
        assertEquals(1, Contacts.match("Riley Park", twice).size)
    }

    @Test fun aPersonWithSeveralNumbersGivesTheMobileOne() {
        assertEquals(listOf("15550101"), Contacts.match("Dana Levi", book).map { it.phone })
        assertEquals("a first name finds the mobile too", listOf("15550107"), Contacts.match("Alex", book).map { it.phone })
        assertEquals("no mobile: the first", listOf("15550104"), Contacts.match("Sam Rivera", book).map { it.phone })
    }

    @Test fun numbersBecomeDigitsWithTheCountryCode() {
        assertEquals("the provider's E.164", "12025550100", Contacts.phone("(202) 555-0100", "+12025550100", "US"))
        assertEquals("a local number placed in the phone's region", "972505550100", Contacts.phone("050-555-0100", null, "IL"))
        assertEquals("an international number as is", "972505550100", Contacts.phone("+972 50-555-0100", null, "US"))
        assertEquals("00 dropped when it can't be placed", "15550100", Contacts.phone("00 1 555 0100", null, ""))
        assertEquals("unplaceable: its digits", "15550100", Contacts.phone("+1 555 0100", null, ""))
    }

    @Test fun thePickedContactJoinsTheFieldsAndTheCardShowsIt() {
        val f = Contacts.put("""{"to":"Dana","message":"I'm 10 minutes late"}""", "to", book[1])
        val o = JSONObject(f)
        assertEquals("Dana", o.getString("to"))
        assertEquals("15550101", o.getString("to.phone"))
        assertEquals("Dana Levi", o.getString("to.name"))
        assertEquals("Dana", Contacts.spoken(f, "to"))
        assertEquals("", Contacts.spoken("""{"to":null}""", "to"))
        val s = PluginSend("{}", "Message a friend", "", "", "", 0, fields = f)
        assertEquals("to: Dana Levi, +15550101\nmessage: I'm 10 minutes late", Plugins.confirmText(s))
        assertFalse("D21", book[1].toString().contains("Dana"))
    }

    @Test fun aContactFieldRoundTripsThroughTheAiStep() {
        val ai = Plugins.ai("A chat message.", listOf(PluginField("to", contact = true), PluginField("message")))
        assertEquals("""{"prompt":"A chat message.","fields":[{"name":"to","contact":true},{"name":"message"}]}""", ai.toString())
        assertEquals(listOf("to"), Contacts.fields(ai.toString()))
        assertEquals(listOf<String>(), Contacts.fields(""))
    }
}
