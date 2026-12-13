// Which settings page the Murmur bar's "Fix →" link opens for a bubble
// text (src/overlay.ts). Pure, so `npm test` checks it on the built dist.
/** Which settings page fixes what the bubble says; null = nothing to fix
 *  there ("No speech heard", a microphone or paste error). Cloud first:
 *  "Cloud STT failed (…); used the Murmur server" is about OpenRouter. */
export function fixFor(text) {
    if (/AI cleanup model not found/i.test(text))
        return { page: "settings-cleanup", label: "Choose a model →" };
    if (/(speech|whisper|parakeet) model (not found|failed)|model file not found/i.test(text)) {
        return { page: "settings-speech", label: "Choose a model →" };
    }
    // A key, certificate or other setup is fixed on its engine's page (D194);
    // the AI server's text may name OpenRouter as the other choice.
    if (/\bai server\b/i.test(text))
        return { page: "settings-own-ai", label: "Fix →" };
    if (/cloud stt|openrouter/i.test(text))
        return { page: "settings-openrouter", label: "Fix →" };
    if (/cloud cleanup|ai cleanup/i.test(text))
        return { page: "settings-cleanup", label: "Fix →" };
    if (/dictation disabled|local model not loaded/i.test(text))
        return { page: "settings-speech", label: "Fix →" };
    // The Murmur server's address and token: Engines → Murmur server.
    if (/server/i.test(text))
        return { page: "settings-server", label: "Fix →" };
    return null;
}
