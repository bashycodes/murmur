package dev.murmur.ui

import android.app.Activity
import android.widget.LinearLayout
import dev.murmur.data.ModelPages
import java.io.File

/**
 * D41: the "From the Murmur server" block of a model screen ([ModelImportActivity]), built by
 * `dev.murmur.server.ServerModels`.
 */
internal interface ServerModelsSection {
    /** Adds the block to [parent] (called from the screen's render). */
    fun render(parent: LinearLayout)

    /** The screen goes away; a running download goes on and is shown again when the screen is back. */
    fun detach()
}

/** What the block needs from its screen. */
internal interface ServerModelsHost {
    val activity: Activity
    val ui: DevUi
    /** The kinds of model the screen offers. */
    val screens: List<ModelPages.Screen>

    /** The file / folder in use for [screen] now (null = none). */
    fun activePath(screen: ModelPages.Screen): String?

    /** A model finished (or was chosen): use [target] for [screen], reload, toast and re-render. */
    fun use(screen: ModelPages.Screen, target: File)

    /** Re-render the screen (keeps the scroll position). */
    fun refresh()
}
