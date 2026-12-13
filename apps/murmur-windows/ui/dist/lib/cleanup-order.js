// The D36 cleanup order (this PC, the Murmur server, the cloud, each with a switch):
// whether the Murmur server cleans text.
/** D96: the Murmur server cleans text: in the order with its switch on, a server set, not known to lack an AI model. */
export function serverCleanupOn(engines, host, remote, serverLlm) {
    return remote && host !== "" && serverLlm !== false && engines.some((e) => e.route === "server" && e.enabled);
}
