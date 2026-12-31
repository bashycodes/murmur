package dev.murmur.data

import dev.murmur.data.ServerAddress.Parts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerAddressTest {
    private val stored = Parts("murmur.example", "8443")
    private fun parse(text: String, over: Parts = Parts("", "7313")) = ServerAddress.parse(text, over)

    @Test fun anAddressIsSplitIntoHostAndPort() {
        val table = mapOf(
            "https://murmur.example:8443" to Parts("https://murmur.example", "8443"),
            "https://murmur.example:8443/" to Parts("https://murmur.example", "8443"),
            "murmur.example" to Parts("murmur.example", "7313"),
            " 192.0.2.7:9000 " to Parts("192.0.2.7", "9000"),
            "[2001:db8::5]:7313" to Parts("2001:db8::5", "7313"),
            "[2001:db8::5]:9000" to Parts("2001:db8::5", "9000"),
            "[2001:db8::5]" to Parts("2001:db8::5", "7313"),
            "2001:db8::5" to Parts("2001:db8::5", "7313"),
            "https://[2001:db8::5]:9000" to Parts("https://[2001:db8::5]", "9000"),
            "" to Parts("", "7313"),
        )
        for ((text, want) in table) assertEquals(text, want, parse(text))
    }

    @Test fun withoutAPortTheSameHostKeepsItsPortAndAnotherGetsTheUsualOne() {
        assertEquals(stored, parse("murmur.example", stored))
        assertEquals("only the scheme is new", Parts("https://MURMUR.example", "8443"), parse("https://MURMUR.example", stored))
        assertEquals(Parts("other.example", "7313"), parse("other.example", stored))
        assertEquals("back to the usual one", Parts("murmur.example", "7313"), parse("murmur.example:7313", stored))
    }

    @Test fun theFieldShowsAnUnusualPortAndReadingItBackChangesNothing() {
        val table = mapOf(
            stored to "murmur.example:8443",
            Parts("wss://murmur.example", "7313") to "wss://murmur.example",
            Parts("2001:db8::5", "8443") to "[2001:db8::5]:8443",
            Parts("wss://[2001:db8::5]", "8443") to "wss://[2001:db8::5]:8443",
            Parts("2001:db8::5", "7313") to "2001:db8::5",
            Parts("", "8443") to "",
        )
        for ((parts, text) in table) {
            assertEquals(text, ServerAddress.show(parts))
            assertEquals(parts, ServerAddress.parse(text, parts))
        }
    }

    @Test fun aWrongAddressIsStillWrongInTheForm() {
        for (text in listOf("murmur.example:0", "murmur.example:abc", "murmur.example/path", "murmur.example:8443/path", "1:2:3")) {
            val p = parse(text)
            val r = DevSettingsForm.validate(DevSettingsForm.Input.of(DevSettings.defaults()).copy(host = p.host, port = p.port))
            assertNull(text, r.settings)
            assertTrue(text, DevSettingsForm.Field.HOST in r.errors || DevSettingsForm.Field.PORT in r.errors)
        }
    }
}
