package dev.murmur.assistant

import android.app.KeyguardManager
import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.provider.Settings
import android.service.voice.VoiceInteractionService
import android.service.voice.VoiceInteractionSession
import android.service.voice.VoiceInteractionSessionService
import dev.murmur.data.Plugins
import dev.murmur.service.MurmurService
import dev.murmur.ui.PluginTrampolineActivity
import java.lang.ref.WeakReference

/**
 * D172: Murmur as the phone's digital assistant (the system's "Digital assistant app", role
 * `ROLE_ASSISTANT`). The side key's long press (or the assist gesture) shows a session that has no
 * screen: it hands over to the plugin trampoline, which asks for the unlock, checks permissions,
 * waits for the microphone and starts Auto (D170), or a plain dictation when Auto can't pick.
 * The screen's content (assist structure) is never read, stored or logged (D21).
 * D176: on the lock screen it needs no unlock: the trampoline shows over the keyguard.
 */
class AssistantService : VoiceInteractionService() {
    /** D176: the lock screen's voice assist affordance (`supportsLaunchVoiceAssistFromKeyguard`). */
    override fun onLaunchVoiceAssistFromKeyguard() {
        runCatching { startActivity(Assistant.intent(this).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
    }
}

class AssistantSessionService : VoiceInteractionSessionService() {
    override fun onNewSession(args: Bundle?): VoiceInteractionSession = AssistantSession(this)
}

open class AssistantSession(context: Context) : VoiceInteractionSession(context) {
    override fun onShow(args: Bundle?, showFlags: Int) {
        super.onShow(args, showFlags)
        // An activity started by the session may start the microphone service; the session itself shows nothing.
        runCatching { launch(Assistant.intent(context)) }
        finish()
    }

    /** Tests capture it. */
    internal open fun launch(i: Intent) = startAssistantActivity(i)
}

object Assistant {
    /** The trampoline's run for the assistant (non-exported component, so its extras are read; D186: `assistant` = over the keyguard). */
    fun intent(c: Context): Intent = PluginTrampolineActivity.intent(c, Plugins.AUTO).putExtra(MurmurService.EXTRA_ASSISTANT, true)

    /** D176: the assistant's trampoline while it shows over the keyguard, else null. */
    @Volatile var overKeyguard: WeakReference<PluginTrampolineActivity>? = null

    /** D176: the assistant runs over the lock screen now (its run and cards may draw; answers need not wait). */
    fun overLockScreen(): Boolean = overKeyguard?.get()?.isFinishing == false

    /**
     * D176: opens a screen; while the assistant runs over the locked keyguard, asks for the unlock first
     * (nothing private over the keyguard). True = started now; false = it waits for the unlock (and is
     * dropped if that is cancelled or the start then fails: the caller can't report it).
     * D186: locked with no assistant cover (a shortcut's run), it starts behind the keyguard and shows at the unlock: false.
     */
    fun open(c: Context, i: Intent): Boolean {
        i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        val t = overKeyguard?.get()?.takeIf { !it.isFinishing }
        val locked = c.getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true
        if (t == null || !locked) {
            c.startActivity(i)
            return !locked
        }
        t.unlockThen { runCatching { c.startActivity(i) } }
        return false
    }

    /** Murmur holds the assistant role now. */
    fun held(c: Context): Boolean =
        runCatching { c.getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_ASSISTANT) == true }.getOrDefault(false)

    /** The system's "Digital assistant app" choice (the assistant role can't be requested by an app). */
    fun settingsIntent(): Intent = Intent(Settings.ACTION_VOICE_INPUT_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /** The fallback when a phone has no voice input screen: Default apps. */
    fun defaultAppsIntent(): Intent = Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /**
     * UX A12: Samsung's side key settings (the page's name differs across One UI versions), the first
     * that resolves; null on other phones, where the setup steps show without the button.
     */
    fun sideKeyIntent(pm: PackageManager): Intent? = SIDE_KEY_PAGES
        .map { Intent().setClassName(SETTINGS_PACKAGE, it).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK) }
        .firstOrNull { pm.resolveActivity(it, 0) != null }

    private const val SETTINGS_PACKAGE = "com.android.settings"
    private val SIDE_KEY_PAGES = listOf("$SETTINGS_PACKAGE.Settings\$FunctionKeySettingsActivity", "$SETTINGS_PACKAGE.Settings\$SideKeySettingsActivity")

    const val TITLE = "Digital assistant"
    const val ROW = "Use Murmur as the digital assistant"
    const val ON = "On · hold the side key to dictate"
    const val OFF = "Off · hold the side key to dictate"
    const val HOW = "How to set up"
    val STEPS = listOf(
        "1. Turn this on: pick Murmur as the digital assistant app.",
        "2. Samsung: Side button › Press and hold › Digital assistant.",
        "3. Hold the side key and speak.",
    )
    const val SIDE_KEY_BUTTON = "Open side button settings"
}
