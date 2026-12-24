package dev.murmur.admin

import android.content.Context
import dev.murmur.core.BlockingCalls
import dev.murmur.data.ImportRow
import dev.murmur.data.Plugins
import dev.murmur.data.DevSettings
import java.io.File

/**
 * The plugins the server offers (D224, `murmur_protocol::plugins`): a plugins file, so the preview and the
 * merge are the import's ([Plugins.importPreview]). Cache, ETag and offline: Rust (`murmur_remote::plugins`);
 * JNI_CONTRACT.md "Plugins from the server". One a person added is in their own settings and needs neither.
 */
object ServerPlugins {
    const val CACHE_FILE = "server-plugins.json"

    /**
     * The file's text, "" = no server or not in this build: the last good copy, or with `fetch` the
     * server's now (blocking: call off the main thread). Tests replace it.
     */
    @Volatile var load: (Context, fetch: Boolean) -> String = { ctx, fetch ->
        read(dev.murmur.MurmurApp.of(ctx).dev.load(), File(ctx.filesDir, CACHE_FILE), fetch)
    }

    private fun read(s: DevSettings, cache: File, fetch: Boolean): String {
        if (!TeamDictionary.available(s) || !NativeAdmin.loaded()) return ""
        if (fetch) BlockingCalls.check("nativeServerPlugins")
        val json = try { NativeAdmin.nativeServerPlugins(s.toServerConfigJson().toString(), cache.path, fetch) } catch (e: UnsatisfiedLinkError) { return "" }
        return (AdminJson.decode(json) { it.optString("file") } as? AdminResult.Ok)?.value.orEmpty()
    }

    /** The server's plugins against the saved ones; none when there are none to show. */
    fun rows(actionsJson: String, file: String): List<ImportRow> =
        if (file.isEmpty()) emptyList() else Plugins.importPreview(actionsJson, file, server = true).getOrDefault(emptyList())
}
