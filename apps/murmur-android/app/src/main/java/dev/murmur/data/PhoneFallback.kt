package dev.murmur.data

import dev.murmur.MurmurApp
import dev.murmur.data.Functions.Engine
import dev.murmur.data.Functions.Fn

/**
 * "Use this phone" after speech failed elsewhere: moves only the job that failed, and only when the phone can really do it.
 * `spoken`: the language of the dictation that failed, where it is known; null = the next dictation's.
 */
object PhoneFallback {
    fun offered(app: MurmurApp, spoken: String? = null): Boolean = move(app, spoken) != null

    /** Moves the failed job to this phone. Returns the undo (its place and its OpenRouter OK back), or null when it is not [offered]. */
    fun use(app: MurmurApp, spoken: String? = null): (() -> Unit)? {
        val (f, change) = move(app, spoken) ?: return null
        val old = app.dev.load()
        save(app, change.dev)
        app.failures.clear(f.engine)
        return {
            val d = app.dev.load()
            // The old lists too: [Functions.set] keeps them in step with the place.
            save(app, d.copy(
                functions = d.functions + (f.fn to f.engine),
                openRouterConsent = if (f.fn in old.openRouterConsent) d.openRouterConsent + f.fn else d.openRouterConsent,
                routeOrder = old.routeOrder, allowClient = old.allowClient,
            ))
        }
    }

    private fun move(app: MurmurApp, spoken: String?): Pair<PlaceFailure, Functions.Change>? {
        val f = app.failures.speech.value ?: return null
        val d = app.dev.load()
        val s = app.settings.load()
        // Another place was chosen since.
        if (Functions.engine(d, f.fn) != f.engine) return null
        val l = language(app, s, f.fn, spoken)
        if (l?.let { PhoneLanguages.runs(app, it) } == false) return null
        val o = Functions.set(d, s, app.functionsSetup(s), f.fn, Engine.DEVICE, confirmed = true, System.currentTimeMillis())
        val change = (o as? Functions.Outcome.Done)?.change ?: return null
        // Moving Speech leaves Hebrew speech where it is: the next Hebrew dictation would still go there.
        val hebrew = Functions.engine(change.dev, Fn.HEBREW_SPEECH)
        if (HebrewModels.isHebrew(l) && hebrew != null && hebrew != Engine.DEVICE) return null
        return f to change
    }

    /** The language to run: [spoken], else the next dictation's; the keyboard's is the best guess under Automatic. Null = no way to tell. */
    private fun language(app: MurmurApp, s: Settings, f: Fn, spoken: String?): String? = when {
        f == Fn.HEBREW_SPEECH -> HebrewModels.LANGUAGE
        spoken != null && spoken != Settings.LANGUAGE_AUTO -> spoken
        s.language == Settings.LANGUAGE_AUTO -> app.keyboardLanguage()
        s.language == Settings.LANGUAGE_KEYBOARD -> app.keyboardLanguage() ?: phone()
        s.language == Settings.LANGUAGE_UNSET -> phone()
        else -> s.language
    }

    private fun phone() = java.util.Locale.getDefault().language

    private fun save(app: MurmurApp, d: DevSettings) {
        app.dev.save(d)
        app.engine.applyDevSettings(app.dev.load())
    }
}
