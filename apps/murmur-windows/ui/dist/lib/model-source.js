// "Download from: Murmur server | Hugging Face" (D79): what setup shows for
// it, and whether the server has a model. Where downloads really come from is
// the backend's call (server_library::Origin, seen as the catalogue's
// from_server); this only lays the user's pick over it. Pure, so `npm test`
// runs it on the built dist without a page.
/**
 * The server's library holds a usable copy of catalogue model `id` (tagged with
 * its id, pins matching, engine in this build). undefined = not known: not read
 * yet or unreadable, so Download stays offered and its error says why.
 */
export function onServer(id, lib) {
    if (!lib || lib.error)
        return undefined;
    return lib.models.some((m) => m.catalogue_id === id && !!m.slot);
}
/** Setup's "Download from" switch over the backend's source. */
export function sourceView(s) {
    const shown = s.remote ? (s.pick ?? s.effective) : "huggingface";
    return {
        shown,
        serverButton: s.remote,
        serverForm: shown === "server" && !s.serverSet,
        downloads: shown === s.effective,
        hfLinks: shown === "huggingface",
    };
}
/** The line next to the "Download from" switch. */
export function sourceHint(v, host) {
    if (v.shown === "huggingface")
        return "huggingface.co · needs the internet";
    if (v.serverForm)
        return "Add the Murmur server below. No internet needed.";
    return `${host || "Murmur server"} · no internet needed`;
}
