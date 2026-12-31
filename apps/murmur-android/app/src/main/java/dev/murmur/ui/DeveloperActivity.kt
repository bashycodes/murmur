package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.os.Bundle
import dev.murmur.data.DevPages.Page
import dev.murmur.data.Functions.Engine
import dev.murmur.data.SettingsPages

/** Shows nothing: an old link to Server & diagnostics opens About Murmur, one to its server page Engines › Murmur server. */
class DeveloperActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        open(this, if (intent.getStringExtra(EXTRA_PAGE) == Page.SERVER.name) Page.SERVER else Page.HUB)
        finish()
    }

    companion object {
        const val EXTRA_PAGE = "page"

        fun open(ctx: Context, p: Page) =
            if (p == Page.SERVER) EnginesActivity.open(ctx, Engine.SERVER) else SettingsActivity.open(ctx, SettingsPages.Page.ABOUT)
    }
}
