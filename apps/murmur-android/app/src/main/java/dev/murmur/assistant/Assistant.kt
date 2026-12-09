package dev.murmur.assistant

import android.app.role.RoleManager
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.provider.Settings
import android.service.voice.VoiceInteractionService
import android.service.voice.VoiceInteractionSession
import android.service.voice.VoiceInteractionSessionService
import android.speech.RecognitionService
import android.speech.SpeechRecognizer
import dev.murmur.data.Plugins
import dev.murmur.ui.PluginTrampolineActivity

/**
 * D172: Murmur as the phone's digital assistant (the system's "Digital assistant app", role
 * `ROLE_ASSISTANT`). The side key's long press (or the assist gesture) shows a session that has no
 * screen: it hands over to the plugin trampoline, which asks for the unlock, checks permissions,
 * waits for the microphone and starts Auto (D170), or a plain dictation when Auto can't pick.
 * The screen's content (assist structure) is never read, stored or logged (D21).
 */
class AssistantService : VoiceInteractionService()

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

/**
 * The assistant declaration must name a speech recognizer, and the system makes it the default one
 * while Murmur is the assistant. Murmur has no system-wide recognizer, so this one answers every
 * request with an error. shortcut: apps that use the default recognizer get an error while Murmur
 * is the assistant; upgrade to a real recognizer if that bites.
 */
class AssistantRecognizer : RecognitionService() {
    override fun onStartListening(recognizerIntent: Intent?, listener: Callback?) {
        runCatching { listener?.error(SpeechRecognizer.ERROR_CLIENT) }
    }
    override fun onCancel(listener: Callback?) = Unit
    override fun onStopListening(listener: Callback?) = Unit
}

object Assistant {
    /** The trampoline's run for the assistant (non-exported component, so its plugin id is read). */
    fun intent(c: Context): Intent = PluginTrampolineActivity.intent(c, Plugins.AUTO)

    /** Murmur holds the assistant role now. */
    fun held(c: Context): Boolean =
        runCatching { c.getSystemService(RoleManager::class.java)?.isRoleHeld(RoleManager.ROLE_ASSISTANT) == true }.getOrDefault(false)

    /** The system's "Digital assistant app" choice (the assistant role can't be requested by an app). */
    fun settingsIntent(): Intent = Intent(Settings.ACTION_VOICE_INPUT_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /** The fallback when a phone has no voice input screen: Default apps. */
    fun defaultAppsIntent(): Intent = Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    const val TITLE = "Digital assistant"
    const val ROW = "Use Murmur as the digital assistant"
    const val ON = "On: the side key's long press starts Auto"
    const val OFF = "Off"
    const val NOTE = "Choosing Murmur replaces your current assistant. A long press on the side key (or the assist gesture) then starts a dictation that Auto sends to the plugin that fits, or types it like a normal dictation when Auto can't pick (fewer than 2 plugins on, or no AI). " +
        "On Samsung, also set Settings › Advanced features › Side button › Press and hold to Digital assistant; otherwise the long press opens the power menu. " +
        "On a locked phone it asks for the unlock first. To switch back, choose your previous assistant on the same system screen."
}
