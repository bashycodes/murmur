package dev.murmur.calls

import android.Manifest
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import dev.murmur.MurmurApp
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/** D245: Samsung Voice Recorder and the phone around it, for [SamsungSend]. */
class SamsungRecorder(private val ctx: Context) : SamsungSend.Phone {
    private val audio get() = ctx.getSystemService(AudioManager::class.java)
    private val prefs get() = ctx.getSharedPreferences(AutoCalls.PREFS, Context.MODE_PRIVATE)

    override val hasAccess: Boolean get() = Environment.isExternalStorageManager()

    /**
     * Voice Recorder is in front when its recording is opened, and Android only lets an app in the
     * background open a screen when it is a connected accessibility service or may appear on top.
     * A blocked start fails silently, so this is checked before the recording is touched.
     */
    override val blocker: String?
        get() = when {
            !hasAccess -> "Allow all files access first"
            MurmurApp.of(ctx).accessibility == null && !Settings.canDrawOverlays(ctx) -> "Turn on Murmur's accessibility service first"
            else -> null
        }

    override fun index(file: File): Long? {
        val id = CompletableFuture<Long?>()
        MediaScannerConnection.scanFile(ctx, arrayOf(file.path), null) { _, uri -> id.complete(uri?.let { runCatching { ContentUris.parseId(it) }.getOrNull() }) }
        return runCatching { id.get(SCAN_WAIT_MS, TimeUnit.MILLISECONDS) }.getOrNull()
    }

    /**
     * Opening a recording plays the call aloud. Audio focus alone can only stop that after it has
     * started, so media is muted first, while Murmur is still in front (Android restricts volume
     * changes from the background). The flag outlives the process, so a killed send is unmuted later.
     */
    override fun mute(): Boolean {
        if (silent()) return true
        prefs.edit().putBoolean(KEY_MUTED, true).commit()
        audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_MUTE, 0)
        return silent()
    }

    private fun silent() = audio.isStreamMute(AudioManager.STREAM_MUSIC) || audio.getStreamVolume(AudioManager.STREAM_MUSIC) == 0

    /** Only undoes our own [mute], and not while something plays: that would be the call. */
    override fun unmute(): Boolean {
        if (!prefs.getBoolean(KEY_MUTED, false)) return true
        if (audio.isStreamMute(AudioManager.STREAM_MUSIC)) {
            if (audio.isMusicActive) return false
            audio.adjustStreamVolume(AudioManager.STREAM_MUSIC, AudioManager.ADJUST_UNMUTE, 0)
            if (audio.isStreamMute(AudioManager.STREAM_MUSIC)) return false
        }
        prefs.edit().remove(KEY_MUTED).apply()
        return true
    }

    override fun leaves(file: File) = MurmurApp.of(ctx).autoCalls.sentToSamsung(file.name)

    override fun showRecorder() {
        val i = ctx.packageManager.getLaunchIntentForPackage(PACKAGE) ?: throw SamsungRefused("Voice Recorder isn't installed")
        ctx.startActivity(i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    override fun openRecording(id: Long) = ctx.startActivity(
        Intent(Intent.ACTION_VIEW, Uri.parse("voice://recording.id/$id"))
            .setClassName(PACKAGE, "$PACKAGE.activity.SimpleActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
    )

    /** Taking audio focus for good pauses the player; repeated, since the moment it starts is not known. */
    override fun stopPlayback() {
        val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build()).build()
        repeat(PLAY_POLLS) {
            if (audio.isMusicActive) audio.requestAudioFocus(focus)
            Thread.sleep(PLAY_POLL_MS)
        }
        audio.abandonAudioFocusRequest(focus)
    }

    companion object {
        const val PACKAGE = "com.sec.android.app.voicenote"
        private const val KEY_MUTED = "media_muted"
        private const val SCAN_WAIT_MS = 10_000L
        /** 6 s: longer than Voice Recorder takes to open a recording and start playing it. */
        private const val PLAY_POLLS = 30
        private const val PLAY_POLL_MS = 200L

        fun installed(ctx: Context): Boolean = ctx.packageManager.getLaunchIntentForPackage(PACKAGE) != null

        /** The media index shows Murmur the phone's recordings; without this [find] sees none and says nothing. */
        fun canLook(ctx: Context): Boolean =
            ctx.checkSelfPermission(Manifest.permission.READ_MEDIA_AUDIO) == PackageManager.PERMISSION_GRANTED || Environment.isExternalStorageManager()

        /**
         * The finished call recording [t] was made from, or null. Looked up by name in Samsung's
         * call folder, where a name is unique, so old transcripts work too; the length must fit,
         * so a file of the same name picked from elsewhere is not taken for it.
         */
        fun find(ctx: Context, t: CallTranscript): File? = runCatching {
            ctx.contentResolver.query(
                MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY), arrayOf(MediaStore.MediaColumns.DATA),
                FIND, findArgs(t), null,
            )?.use { c -> if (c.count == 1 && c.moveToFirst()) File(c.getString(0)) else null }
        }.getOrNull()

        const val FIND = "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} = ? AND " +
            "${MediaStore.MediaColumns.DURATION} > ? AND ${MediaStore.MediaColumns.DURATION} < ?"

        fun findArgs(t: CallTranscript) =
            arrayOf(MediaStoreRecordings.CALL_DIR, t.sourceName, (t.durationMs - LENGTH_SLACK_MS).coerceAtLeast(0).toString(), (t.durationMs + LENGTH_SLACK_MS).toString())

        /** The decoder and the media index round a recording's length differently. */
        private const val LENGTH_SLACK_MS = 3_000L
    }
}
