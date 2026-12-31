package dev.murmur.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle

/** Passes on to the steps setup still misses ([SetupEntry.finishIntent]): plugin shortcuts and an older version's notifications open it. */
class PermissionsActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        startActivity(SetupEntry.finishIntent(this))
        finish()
    }

    companion object {
        fun intent(c: Context) = Intent(c, PermissionsActivity::class.java)
    }
}
