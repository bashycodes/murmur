package dev.murmur

import org.robolectric.shadows.ShadowShortcutManager

/**
 * The app of the Robolectric tests: its start-up threads (the names in [MurmurApp.onCreate]) are over when a test gets
 * it, and so are those left over from an earlier test. They write the launcher shortcuts, the team dictionary and the
 * queue of new call recordings. The shortcuts are empty then: Robolectric keeps every test's in one map without a lock,
 * and a left-over thread can have damaged it.
 */
class TestMurmurApp : MurmurApp() {
    override fun onCreate() {
        super.onCreate()
        for (t in Thread.getAllStackTraces().keys.filter { it.name in START_UP_THREADS }) {
            t.join(10_000)
            check(!t.isAlive) { "${t.name} is still running" }
        }
        ShadowShortcutManager.reset()
    }

    private companion object {
        val START_UP_THREADS = setOf("murmur-team-dict", "murmur-shortcuts", "murmur-calls-arm")
    }
}
