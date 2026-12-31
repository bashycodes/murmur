package dev.murmur.data

/** The Murmur server's one Address field: scheme, host and port together, kept as [DevSettings.host] and [DevSettings.port]. */
object ServerAddress {
    /** As [DevSettingsForm.Input] holds them: typed text, not checked yet. */
    data class Parts(val host: String, val port: String)

    /** [stored] as the field shows it: the port only when it isn't the usual one, so nothing is hidden. */
    fun show(stored: Parts): String {
        if (stored.host.isBlank() || stored.port == DevSettings.DEFAULT_PORT.toString()) return stored.host
        val bare = HostRules.withoutScheme(stored.host)
        // Without brackets an IPv6 address would swallow the port.
        val host = if (bare.count { it == ':' } > 1 && !bare.startsWith("[")) stored.host.dropLast(bare.length) + "[$bare]" else stored.host
        return "$host:${stored.port}"
    }

    /** [text] as typed over [stored]. Without a port: the stored one for the same host, else the usual one. */
    fun parse(text: String, stored: Parts): Parts {
        // Opening and leaving the page changes nothing, whatever is stored.
        if (text == show(stored)) return stored
        val t = text.trim().removeSuffix("/")
        val bare = HostRules.withoutScheme(t)
        val scheme = t.dropLast(bare.length)
        val at = when {
            bare.startsWith("[") -> bare.indexOf("]:").let { if (it < 0) -1 else it + 1 }
            // More than one: an IPv6 address without a port.
            bare.count { it == ':' } == 1 -> bare.indexOf(':')
            else -> -1
        }
        val host = if (at < 0) bare else bare.take(at)
        val port = when {
            at >= 0 -> bare.substring(at + 1)
            HostRules.bare(host).equals(HostRules.bare(HostRules.withoutScheme(stored.host)), ignoreCase = true) -> stored.port
            else -> DevSettings.DEFAULT_PORT.toString()
        }
        return Parts(scheme + if (scheme.isEmpty()) HostRules.bare(host) else host, port)
    }
}
