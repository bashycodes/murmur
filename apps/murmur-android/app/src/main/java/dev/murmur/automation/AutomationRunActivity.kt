package dev.murmur.automation

import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.os.Bundle
import dev.murmur.service.MurmurService

/**
 * D157 "Tap to run": the notification opens this (not exported, no UI) instead of the service, so a tap on
 * the lock screen first asks for the unlock; only then does it hand the call to [MurmurService]. An activity
 * in front may start the foreground service and the mic.
 */
class AutomationRunActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val km = getSystemService(KeyguardManager::class.java)
        if (km?.isKeyguardLocked != true) return run()
        setShowWhenLocked(true) // so the dismiss request can show the bouncer
        km.requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = run()
            override fun onDismissCancelled() = finish()
            override fun onDismissError() = finish()
        })
    }

    private fun run() {
        val service = Intent(intent).setClass(this, MurmurService::class.java)
        runCatching { if (MurmurService.running) startService(service) else startForegroundService(service) }
        finish()
    }
}
