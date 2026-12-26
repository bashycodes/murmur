package dev.murmur.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * D41: the Android catalogue ids and pins are the shared list's (crates/murmur-core/src/catalogue.rs, Windows' too),
 * and its ids and tag engines are in the shared list (crates/murmur-protocol/src/library.rs `CATALOGUE`, `ENGINES`).
 */
class ServerCatalogTest {
    private val catalogue: String = File(requireNotNull(System.getProperty("murmur.catalogue")) { "murmur.catalogue not set by build.gradle.kts" }).readText()
    private val protocol: String = File(requireNotNull(System.getProperty("murmur.protocolLibrary")) { "murmur.protocolLibrary not set by build.gradle.kts" }).readText()

    @Test fun everyIdIsInTheSharedList() {
        val shared = Regex("""cat\(\s*"([^"]+)"""").findAll(protocol).map { it.groupValues[1] }.toSet()
        assertTrue("no ids read from murmur-protocol", shared.size >= ServerCatalog.ALL.size)
        for (e in ServerCatalog.ALL) assertTrue("${e.id} is not in murmur_protocol::library::CATALOGUE", e.id in shared)
    }

    @Test fun enginesAreTheSharedList() {
        val list = protocol.substringAfter("pub const ENGINES").substringBefore("];")
        assertEquals(Regex(""""([a-z_]+)"""").findAll(list).map { it.groupValues[1] }.toList(), ServerSlots.ENGINES)
    }

    @Test fun everyPinIsTheSharedPin() {
        for (e in ServerCatalog.ALL) {
            for (p in e.pins) {
                val size = "%,d".format(java.util.Locale.ROOT, p.size).replace(',', '_')
                assertTrue("${e.id}/${p.name}: sha256 not in the shared catalogue", catalogue.contains("\"${p.sha256}\""))
                val line = catalogue.lines().firstOrNull { it.contains("\"${p.sha256}\"") }.orEmpty()
                assertTrue("${e.id}/${p.name}: name/size differ from the shared catalogue: $line", line.contains("\"${p.name}\"") && line.contains(size))
            }
        }
    }

    /** D119: the language-ID file Android takes along with a Hebrew model is the shared `LID_FILES` pin. */
    @Test fun theLanguageIdPinIsTheSharedOne() {
        val p = dev.murmur.data.HebrewModels.LID
        val size = "%,d".format(java.util.Locale.ROOT, p.size).replace(',', '_')
        // model_file!(base, name, size, sha) may span lines: read the call ending at the hash.
        val at = catalogue.indexOf("\"${p.sha256}\"")
        assertTrue("LID sha256 not in the shared catalogue", at >= 0)
        val call = catalogue.substring(catalogue.lastIndexOf("model_file!(", at), at)
        assertTrue("LID pin differs from the shared catalogue: $call", call.contains("\"${p.name}\"") && call.contains(size))
    }

    /** D238: without an entry a model of the phone's list would install as an unknown one, under another name. */
    @Test fun everyModelThePhoneOffersIsHere() {
        val offered = LibraryJson.parseList(javaClass.classLoader!!.getResource("phone-models.json")!!.readText()) as ListResult.Ok
        assertTrue(offered.models.isNotEmpty())
        assertEquals(emptyList<String>(), offered.models.map { it.id }.filter { ServerCatalog.entry(it) == null })
    }

    @Test fun everyIdIsASharedCatalogueId() {
        val ids = Regex("""id: "([^"]+)"""").findAll(catalogue).map { it.groupValues[1] }.toSet() +
            Regex("""pub const \w+_ID: &str = "([^"]+)"""").findAll(catalogue).map { it.groupValues[1] }.toSet()
        for (e in ServerCatalog.ALL) assertTrue("${e.id} is not a shared catalogue id", e.id in ids)
        assertEquals(ServerCatalog.ALL.size, ServerCatalog.ALL.map { it.id }.toSet().size)
    }
}
