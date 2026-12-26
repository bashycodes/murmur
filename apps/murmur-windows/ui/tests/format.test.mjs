// D112: a server lockout ("throttled") reads as its own sentence with the
// wait, never as "can't reach the server". Runs on the built dist: `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { bareVersion, serverFailText, serverFix, throttledLeft, throttledText } from "../dist/lib/format.js";

const hint = (code) => (code === "connect_failed" ? "is murmur-server running?" : "");
const later = "Too many wrong keys from this address. Try again later. Your key isn't checked until then.";

test("the lockout sentence names the wait when the server sent one", () => {
  assert.equal(
    throttledText(42),
    "Too many wrong keys from this address. Try again in 42 s. Your key isn't checked until then.",
  );
  assert.equal(throttledText(null), later);
  assert.equal(throttledText(undefined), later);
  assert.equal(throttledText(0), "Too many wrong keys from this address. The wait is over: try again.");
});

test("the wait counts down from the probe time", () => {
  const h = { retry_after_s: 60, checked_at_ms: 1_000_000 };
  assert.equal(throttledLeft(h, 1_000_000), 60);
  assert.equal(throttledLeft(h, 1_045_500), 15);
  assert.equal(throttledLeft(h, 1_090_000), 0);
  assert.equal(throttledLeft({ retry_after_s: 9 }, 5), 9);
  assert.equal(throttledLeft({ retry_after_s: null, checked_at_ms: 1 }, 5), null);
});

test("a throttled Test result is the sentence with the wait left, not the can't-reach hint", () => {
  const h = { error: "throttled", message: "x", retry_after_s: 30, checked_at_ms: 10_000 };
  assert.equal(serverFailText(h, hint, 20_000), throttledText(20));
  assert.equal(serverFailText({ error: "throttled", message: null }, hint), later);
});

test("other failures keep code, message and hint", () => {
  assert.equal(
    serverFailText({ error: "connect_failed", message: "refused" }, hint),
    "connect_failed: refused — is murmur-server running?",
  );
  assert.equal(serverFailText({ error: null, message: null }, hint), "error");
});


test("common server Test failures read as one sentence with the fix", () => {
  const dns = { error: "connect_failed", message: "nosuch.example:7313: cannot resolve: No such host is known. (os error 11001)" };
  assert.equal(serverFix(dns, "https://nosuch.example", 7313), `Can't find a computer called "nosuch.example". Check the name, or that your VPN is on.`);
  const refused = { error: "connect_failed", message: "box.example:7313: Connection refused (os error 111)" };
  const noAnswer = (port) => `Server didn't answer on port ${port}. Check murmur-server is running and your VPN is on.`;
  assert.equal(serverFix(refused, "box.example", 7313), noAnswer(7313));
  assert.equal(serverFix({ error: "timeout", message: null }, "box.example", 7400), noAnswer(7400));
  assert.equal(serverFix({ error: "connect_failed", message: "no handshake within 1500 ms" }, "box.example", 7313), noAnswer(7313));
  const win = "box.example:7313: A connection attempt failed because the connected party did not properly respond after a period of time, or established connection failed because connected host has failed to respond. (os error 10060)";
  assert.equal(serverFix({ error: "connect_failed", message: win }, "box.example", 7313), noAnswer(7313));
  assert.equal(
    serverFix({ error: "auth_failed", message: "server rejected the Murmur key (HTTP 401)" }, "box.example", 7313),
    "Wrong Murmur key. Copy it again, or ask the server's admin.",
  );
  assert.equal(serverFix({ error: "proto_mismatch", message: "x" }, "box.example", 7313), null);
  assert.equal(serverFix({ error: "connect_failed", message: "unexpected reply to hello" }, "box.example", 7313), null);
});

test("the server version is shown without its build hash", () => {
  assert.equal(bareVersion("murmur-server 1.15.0+0123456789abcdef0123456789abcdef01234567"), "murmur-server 1.15.0");
  assert.equal(bareVersion("murmur-server 0.2.0+abc1234.dirty"), "murmur-server 0.2.0");
  assert.equal(bareVersion("murmur-server 0.1.0"), "murmur-server 0.1.0");
});
