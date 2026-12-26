package dev.murmur

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * Unit-suite twin of the manifest gate (D17 §1.4, D123): the app declares INTERNET and
 * ACCESS_NETWORK_STATE (is this mobile data, D233, D238) and no other network permission; the main manifest actively strips the rest in case a dependency adds them.
 * Gradle runs unit tests with the module dir as working directory.
 */
class ManifestPrivacyTest {
    private val allowed = setOf("android.permission.INTERNET", "android.permission.ACCESS_NETWORK_STATE")
    private val network = listOf(
        "android.permission.INTERNET",
        "android.permission.ACCESS_NETWORK_STATE",
        "android.permission.CHANGE_NETWORK_STATE",
        "android.permission.ACCESS_WIFI_STATE",
        "android.permission.CHANGE_WIFI_STATE",
    )

    private fun permissions(xml: String) =
        Regex("""<uses-permission[^>]*android:name="([^"]+)"[^>]*>""").findAll(xml)
            .filterNot { it.value.contains("tools:node=\"remove\"") }
            .map { it.groupValues[1] }.toSet()

    private val variant = BuildConfig.BUILD_TYPE

    @Test fun mergedManifestHasOnlyTheAllowedNetworkPermissions() {
        val cap = variant.replaceFirstChar { it.uppercase() }
        val merged = File("build/intermediates/merged_manifest/$variant/process${cap}MainManifest/AndroidManifest.xml")
        assertTrue("merged manifest missing at ${merged.absolutePath} (AGP layout changed?)", merged.isFile)
        val perms = permissions(merged.readText())
        for (p in network - allowed) assertFalse("$p in merged $variant manifest", p in perms)
        for (p in allowed) assertTrue("$p expected in $variant", p in perms)
        assertTrue("RECORD_AUDIO expected", "android.permission.RECORD_AUDIO" in perms)
    }

    /** No backup / device-transfer copy of settings, history or sealed keys. */
    @Test fun backupAndDataExtractionAreOff() {
        val main = File("src/main/AndroidManifest.xml").readText()
        assertTrue(Regex("""android:allowBackup="false"""").containsMatchIn(main))
        val rules = Regex("""android:dataExtractionRules="@xml/([a-z_]+)"""").find(main)?.groupValues?.get(1)
        assertTrue("dataExtractionRules missing", rules != null)
        val xml = File("src/main/res/xml/$rules.xml").readText()
        for (section in listOf("cloud-backup", "device-transfer")) assertTrue("$section in $rules.xml", xml.contains("<$section"))
        for (domain in listOf("root", "file", "database", "sharedpref")) {
            assertEquals("$domain excluded in both sections", 2, Regex("""<exclude\s+domain="$domain"\s+path="\."""").findAll(xml).count())
        }
    }

    /** D238: without a server the app also connects to huggingface.co, for the files on this list and nothing else. */
    @Test fun theModelListNamesNoOtherHost() {
        val list = File(System.getProperty("murmur.catalogue")!!).readText().substringBefore("#[cfg(test)]")
        val hosts = Regex("""https?://([^/"\s`<]+)""").findAll(list).map { it.groupValues[1] }.toSet()
        assertEquals(setOf("huggingface.co"), hosts)
        assertTrue(list.contains("""pub const HUGGING_FACE: &str = "huggingface.co";"""))
    }

    @Test fun mainManifestAddsTheAllowedAndStripsTheRest() {
        val main = File("src/main/AndroidManifest.xml").readText()
        for (p in allowed) assertTrue(p, Regex(Regex.escape(p) + """"\s*/>""").containsMatchIn(main))
        for (p in network - allowed) {
            assertTrue(p, Regex(Regex.escape(p) + """"\s+tools:node="remove"""").containsMatchIn(main))
        }
        assertFalse(main.contains("usesCleartextTraffic=\"true\""))
    }

    @Test fun accessibilityConfigHasInputMethodAndNoKeyFilteringOrGestures() {
        val cfg = File("src/main/res/xml/accessibility_service_config.xml").readText()
        assertTrue(cfg.contains("flagInputMethodEditor"))
        assertTrue(cfg.contains("flagRetrieveInteractiveWindows"))
        assertTrue(cfg.contains("typeWindowsChanged"))
        assertFalse(cfg.contains("canPerformGestures"))
        assertFalse(cfg.contains("flagRequestFilterKeyEvents"))
    }
}
