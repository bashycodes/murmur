// D96, D198: what the cloud route is called, from the saved provider:
// "OpenRouter", or "AI server" for the OpenAI-compatible path (D52, wire
// "custom", e.g. a LiteLLM proxy); "Murmur server" is murmur-server. D200:
// each function picks one of the two on Settings → Functions.
// Pure, so `npm test` runs it on the built dist without a page.
export const OWN_AI_SERVER = "AI server";
export const OWN_AI_SERVER_FULL = "AI server (OpenAI-compatible)";
const OWN_IN_SENTENCE = "the AI server";
const isOwn = (p) => p === "custom";
/** The cloud engine speech (default) or AI cleanup runs on (D200); OpenRouter when unknown. */
export function providerOf(or, purpose = "stt") {
    return (purpose === "stt" ? or?.stt.provider : or?.cleanup.provider) ?? "openrouter";
}
/** The cloud route's short name (Insights, Meetings, history): "OpenRouter" / "AI server". */
export function cloudShortName(p) {
    return isOwn(p) ? OWN_AI_SERVER : "OpenRouter";
}
/** The cloud route's title in an engine list or a card heading. */
export function cloudRouteTitle(p) {
    return isOwn(p) ? OWN_AI_SERVER : "OpenRouter";
}
/** The cloud route inside a sentence: "OpenRouter in the cloud" / "the AI server". */
export function cloudRouteInSentence(p) {
    return isOwn(p) ? OWN_IN_SENTENCE : "OpenRouter in the cloud";
}
/** Where the cloud route did the work: "in the cloud" / "on the AI server". */
export function cloudWhere(p) {
    return isOwn(p) ? `on ${OWN_IN_SENTENCE}` : "in the cloud";
}
/** The own AI server by its host, or by name while no host is set. */
export function ownServerOr(host) {
    return host || OWN_IN_SENTENCE;
}
export function setupCloudCopy(p) {
    if (isOwn(p)) {
        return {
            sttTitle: OWN_AI_SERVER,
            sttDesc: "The OpenAI-compatible server you set up. Audio goes to it.",
            sttFacts: ["Needs a speech model on that server", "Set up in Settings → Engines", "Nothing to download"],
            cleanTitle: OWN_AI_SERVER,
            cleanDesc: "Your OpenAI-compatible server. Sends text, never audio.",
        };
    }
    return {
        sttTitle: "OpenRouter",
        sttDesc: "Best accuracy. Audio is sent online.",
        sttFacts: ["Needs an account key", "Pay per use, a few cents an hour of audio", "Nothing to download"],
        cleanTitle: "OpenRouter",
        cleanDesc: "A large online AI model. Best quality. Sends text, never audio.",
    };
}
