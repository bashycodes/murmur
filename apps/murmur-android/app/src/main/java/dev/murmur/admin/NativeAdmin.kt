package dev.murmur.admin

import dev.murmur.core.NativeMurmurCore

/**
 * D39 admin API natives (`crates/murmur-ffi/src/jni_admin.rs`, feature `admin`). Contract:
 * apps/murmur-android/JNI_CONTRACT.md "Admin API". Only the `hybrid` / `remote` libraries export
 * them; the `local` one has none, which [NativeAdminApi] reads as "not in this build".
 * All but [nativeTeamDictionaryCached] (file I/O only) are **blocking** (one HTTP request, ≤ 15 s) and answer the JSON envelope
 * `{"ok":true,"value":…}` / `{"ok":false,"code":…,"message":…}`. Never null.
 */
object NativeAdmin {
    /** The library is `libmurmur_ffi.so`, loaded (once) by [NativeMurmurCore.loadLibrary]. */
    fun loaded(): Boolean = NativeMurmurCore.loadLibrary() is NativeMurmurCore.LibraryState.Loaded

    @JvmStatic external fun nativeAdminWhoami(serverConfigJson: String): String
    @JvmStatic external fun nativeAdminListKeys(serverConfigJson: String): String
    @JvmStatic external fun nativeAdminCreateKey(serverConfigJson: String, name: String, admin: Boolean): String
    @JvmStatic external fun nativeAdminRevokeKey(serverConfigJson: String, id: String): String

    // Team dictionary ([TeamDictionaryApi]); `cachePath` = `filesDir/team-dictionary.json`.
    @JvmStatic external fun nativeTeamDictionaryCached(serverConfigJson: String, cachePath: String): String
    @JvmStatic external fun nativeTeamDictionaryRefresh(serverConfigJson: String, cachePath: String): String
    @JvmStatic external fun nativeTeamDictionaryAdd(serverConfigJson: String, cachePath: String, word: String, replacement: String): String
    @JvmStatic external fun nativeTeamDictionaryRemove(serverConfigJson: String, cachePath: String, word: String): String

    /** D214: the server's organization setup, `{setup?, changed, error?}`; `cachePath` = a cache file of its own. */
    @JvmStatic external fun nativeOrgSetupRefresh(serverConfigJson: String, cachePath: String): String

    /** D224: the server's plugins, `{file, error?}` ([ServerPlugins]); without [fetch] the cached copy only (file I/O). */
    @JvmStatic external fun nativeServerPlugins(serverConfigJson: String, cachePath: String, fetch: Boolean): String

    /** D220: swap the person's AI key for this device's Murmur key, `{key, secret}`; [deviceId] = random, made once, kept private. */
    @JvmStatic external fun nativeSignIn(serverConfigJson: String, aiKey: String, deviceId: String, deviceName: String): String

    /** D225 "Set up with my organization": one call of `org_api`, `{"do":…}` ([OrgSetup]). Most block. */
    @JvmStatic external fun nativeOrg(request: String): String

    /** D137 Read aloud, blocking: murmur-server's WAV, or null (nothing saved, or any failure). Not the JSON envelope. */
    @JvmStatic external fun nativeServerSpeech(serverConfigJson: String, text: String, voice: String, lang: String, speed: Float): ByteArray?

    /** [nativeServerSpeech]; null too when the library lacks it. */
    fun serverSpeech(serverConfigJson: String, text: String, voice: String, lang: String, speed: Float): ByteArray? =
        if (!loaded()) null else try { nativeServerSpeech(serverConfigJson, text, voice, lang, speed) } catch (e: UnsatisfiedLinkError) { null }
}
