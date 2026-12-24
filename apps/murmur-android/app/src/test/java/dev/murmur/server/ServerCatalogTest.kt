package dev.murmur.server

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * D41: the Android catalogue ids and pins are the Windows ones (apps/murmur-windows/src/model_download.rs),
 * and its ids and tag engines are in the shared list (crates/murmur-protocol/src/library.rs `CATALOGUE`, `ENGINES`).
 */
class ServerCatalogTest {
    private val windows: String = File(requireNotNull(System.getProperty("murmur.windowsCatalog")) { "murmur.windowsCatalog not set by build.gradle.kts" }).readText()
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

    @Test fun everyPinIsTheWindowsPin() {
        for (e in ServerCatalog.ALL) {
            for (p in e.pins) {
                val size = "%,d".format(java.util.Locale.ROOT, p.size).replace(',', '_')
                assertTrue("${e.id}/${p.name}: sha256 not in the Windows catalogue", windows.contains("\"${p.sha256}\""))
                val line = windows.lines().firstOrNull { it.contains("\"${p.sha256}\"") }.orEmpty()
                assertTrue("${e.id}/${p.name}: name/size differ from Windows: $line", line.contains("\"${p.name}\"") && line.contains(size))
            }
        }
    }

    /** D119: the language-ID file Android takes along with a Hebrew model is Windows' `LID_FILES` pin. */
    @Test fun theLanguageIdPinIsTheWindowsOne() {
        val p = dev.murmur.data.HebrewModels.LID
        val size = "%,d".format(java.util.Locale.ROOT, p.size).replace(',', '_')
        // model_file!(base, name, size, sha) may span lines: read the call ending at the hash.
        val at = windows.indexOf("\"${p.sha256}\"")
        assertTrue("LID sha256 not in the Windows catalogue", at >= 0)
        val call = windows.substring(windows.lastIndexOf("model_file!(", at), at)
        assertTrue("LID pin differs from Windows: $call", call.contains("\"${p.name}\"") && call.contains(size))
    }

    @Test fun everyIdIsAWindowsCatalogueId() {
        val ids = Regex("""id: "([^"]+)"""").findAll(windows).map { it.groupValues[1] }.toSet() +
            Regex("""pub const \w+_ID: &str = "([^"]+)"""").findAll(windows).map { it.groupValues[1] }.toSet()
        for (e in ServerCatalog.ALL) assertTrue("${e.id} is not a Windows catalogue id", e.id in ids)
        assertEquals(ServerCatalog.ALL.size, ServerCatalog.ALL.map { it.id }.toSet().size)
    }
}
