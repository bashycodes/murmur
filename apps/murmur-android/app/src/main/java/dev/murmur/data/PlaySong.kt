package dev.murmur.data

import org.json.JSONObject

/**
 * D209: the "Play a song" template's Tasker run. The AI reads `song` and `artist`; this adds `query`
 * ("song artist", or just the song), so the Tasker task never sees a literal `%artist` when no
 * artist was said. Its own [ACTION] keeps it apart from other Tasker plugins' shared profile.
 */
object PlaySong {
    const val TEMPLATE = "tasker_play_song"
    const val ACTION = "dev.murmur.action.PLAY_SONG"
    const val NO_SONG = "Couldn't read which song to play"

    val AI = ("A song to play on Spotify. Give the names exactly as said, in their own language and script " +
        "(a Hebrew title stays in Hebrew letters); leave out words like play, put on, some or by.") to listOf(
        PluginField("song", "the song's title only"),
        PluginField("artist", "the singer or band, or null if not said"),
    )

    /** The envelope [body] with `query` added and the bubble's line, or why not. */
    fun prepare(body: String): Result<Pair<String, String>> {
        val env = JSONObject(body)
        val f = env.optJSONObject("fields") ?: JSONObject()
        val song = text(f, "song") ?: return Result.failure(IllegalArgumentException(NO_SONG))
        val artist = text(f, "artist")
        f.put("song", song).put("artist", artist.orEmpty()).put("query", listOfNotNull(song, artist).joinToString(" "))
        return Result.success(env.put("fields", f).toString() to "Playing “$song”")
    }

    private fun text(f: JSONObject, k: String) =
        if (f.isNull(k)) null else f.optString(k).trim().takeIf { it.isNotEmpty() && it != "null" }

    /** Runs [send] with the prepared envelope; its "Sent" line becomes the song. */
    fun run(body: String, send: (String) -> PluginOutcome): PluginOutcome =
        prepare(body).fold({ (b, line) -> send(b).let { if (it is PluginOutcome.Sent) PluginOutcome.Sent(line) else it } },
            { PluginOutcome.Failed(it.message ?: NO_SONG) })

    /** The editor's Tasker setup for this template (INSTALL.md has the long form). */
    const val SETUP = """In Tasker: Profiles › + › Event › System › Intent Received
Action: $ACTION
Task MurmurPlaySong: System › Send Intent
Action: android.media.action.MEDIA_PLAY_FROM_SEARCH
Extra: query:%query
Extra: android.intent.extra.focus:vnd.android.cursor.item/audio
Extra: android.intent.extra.title:%song
Package: com.spotify.music
Target: Activity
Tasker needs Display over other apps; Spotify must be logged in."""
}
