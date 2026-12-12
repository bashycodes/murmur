package dev.murmur.ui

import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * UI copy stays short (CODING_STANDARDS.md "UI copy"): every string literal in the app's source and
 * strings.xml fits in [LIMIT] characters, with `${…}` / `$name` counted as one character. Literals
 * joined with `+` across lines count as one. [ALLOWED] lists the few that may be longer, by a
 * piece of their text: consent and privacy wording, AI prompts, logs, SQL and links.
 */
class ShortCopyTest {
    private val src = File("src/main/java/dev/murmur")
    private val strings = File("src/main/res/values/strings.xml")

    @Test fun noParagraphsInTheUi() {
        assertTrue("run from the app module", src.isDirectory && strings.isFile)
        val long = (src.walk().filter { it.extension == "kt" }.flatMap { f -> literals(f.readText()).map { "${f.name}: $it" } } +
            Regex("""<string name="[^"]+">(.*?)</string>""", RegexOption.DOT_MATCHES_ALL).findAll(strings.readText()).map { "strings.xml: ${it.groupValues[1]}" })
            .filter { measure(it.substringAfter(": ")) > LIMIT && ALLOWED.none(it::contains) }
            .toList()
        assertTrue("Over $LIMIT characters; shorten it (one line per setting) or allow-list it:\n" + long.joinToString("\n"), long.isEmpty())
    }

    @Test fun measureCountsATemplateAsOneCharacter() {
        assertTrue(measure("a \${b.c(d) { e }} f \$g") == 7)
    }

    private fun literals(text: String): List<String> {
        val lit = Regex(""""((?:[^"\\]|\\.)*)"""")
        val out = mutableListOf<String>()
        var joined: String? = null
        for (line in text.lines()) {
            if ("\"\"\"" in line) { joined = null; continue }
            val parts = lit.findAll(line).map { it.groupValues[1] }.toList()
            val continues = Regex(""""\s*\+\s*$""").containsMatchIn(line)
            if (joined != null) joined += parts.joinToString("")
            else if (continues) joined = parts.joinToString("")
            else out += parts
            if (joined != null && !continues) { out += joined; joined = null }
        }
        return out
    }

    private fun measure(s: String): Int {
        val b = StringBuilder()
        var i = 0
        while (i < s.length) {
            if (s.startsWith("\${", i)) {
                var depth = 0
                while (i < s.length) { if (s[i] == '{') depth++ else if (s[i] == '}' && --depth == 0) break; i++ }
                b.append('X')
            } else if (s[i] == '$' && i + 1 < s.length && s[i + 1].isLetter()) {
                i++; while (i + 1 < s.length && s[i + 1].isLetterOrDigit()) i++
                b.append('X')
            } else b.append(s[i])
            i++
        }
        return b.length
    }

    companion object {
        const val LIMIT = 90
        val ALLOWED = listOf(
            // Consent and privacy wording (shortened, meaning kept).
            "go to OpenRouter (openrouter.ai)", "text goes to OpenRouter (openrouter.ai)", "Reads the text around the cursor",
            "Murmur shows the dictation bubble when your keyboard opens",
            // AI prompts, not shown as UI copy.
            "Write this Arabic", "Fix the spelling, grammar", "HH:mm when it should end",
            // Links, SQL, language codes, logs.
            "https://", "SELECT ", "en zh de es", "LIKE ? AND", "DevSettings(server=", "commit \${r.status}",
            // Error messages: kept in full.
            "This backup was made by a newer version", "Part of your data may already be restored",
            "AI cleanup plugin lib", "Dictation disabled — set up an engine",
        )
    }
}
