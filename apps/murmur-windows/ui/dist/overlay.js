// Murmur bar pill, styled after the design artboard
// docs/design/app-design/MurmurBar.dc.html. The window
// is a fixed 512x614 transparent canvas; states are pure CSS on
// #pill[data-state] (+ data-done while the engine badge shows).
// Backend events: `dictation:status` ({state, message?}), `audio:level`
// (0..1, ~every 150 ms), `dictation:preview`, `dictation:route`,
// `dictation:live-route`, `dictation:max-warning` (ms left).
// Command Mode's answer to a question (`answer`) shows as a card in the
// bubble; nothing was pasted. Read aloud (`speaking`) shows a spinner,
// "Generating…" and Stop until its first audio plays, then the start of
// the selection with Pause / Resume (`overlay_action` pause / resume) and
// Stop (`overlay_action` cancel, like Esc). Error / fell-back bubbles carry a "Fix →" / "Choose a model →" link to
// the settings page that fixes them (`overlay_action` open_settings). The
// window is click-through, so the page reports the link's box
// (`overlay_action` link_rect, null once it is gone) and src/overlay.rs
// makes just that box clickable. Theme: `overlay_theme` + `overlay:theme`.
// `overlay:shown` (show number) is acked with `overlay_action` painted.
// Loaded as an ES module (overlay.html), like settings.js.
import { fixFor } from "./lib/fix-for.js";
import { bubbleFor } from "./lib/overlay-bubble.js";
// Bar heights (px) from the artboard's waveform; the mic level scales them.
const PROFILE = [6, 10, 16, 12, 20, 14, 8, 18, 22, 12, 9, 16, 11, 6, 14, 10, 7, 5];
const GAIN = 5; // --level = min(1, 5 * v) for dictation
const pill = document.getElementById("pill");
const wave = document.getElementById("wave");
const msg = document.getElementById("msg");
const preview = document.getElementById("preview");
const previewText = document.getElementById("preview-text");
const previewFix = document.getElementById("preview-fix");
PROFILE.forEach((h, i) => {
    const b = document.createElement("span");
    b.className = "bar";
    b.style.height = `${h}px`;
    b.style.animationDelay = `${(-0.13 * ((i * 7) % 9)).toFixed(2)}s`;
    wave.appendChild(b);
});
let pillState = "resting";
// Cloud failure notice (see `showCloudNotice`); declared before the first apply().
let noticeText = "";
let noticeUntil = 0;
let target = 0;
let v = 0;
function isActive() {
    return pillState === "active_ptt" || pillState === "active_locked";
}
function frame() {
    // EMA per frame, floored to 2 decimals.
    v = Math.floor((0.85 * v + 0.15 * target) * 100) / 100;
    pill.style.setProperty("--level", String(Math.min(1, GAIN * v)));
    requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
function apply(s) {
    const wasActive = isActive();
    pillState =
        s.state === "active_command"
            ? "active_ptt"
            : s.state === "command_processing"
                ? "processing"
                : s.state;
    pill.dataset.state = pillState;
    if (s.state === "active_command" || s.state === "command_processing") {
        pill.dataset.command = "on";
    }
    else {
        delete pill.dataset.command;
    }
    const bubble = bubbleFor(s);
    const message = bubble?.text ?? "";
    msg.textContent = message;
    if (!isActive()) {
        target = 0;
        v = 0;
        showPreview("");
    }
    // Error / notice text ("Dictation disabled — …", "No speech heard") and
    // a command's answer show in the bubble above the pill for as long as
    // the pill lingers.
    if (bubble) {
        setBubble(bubble.text, bubble.kind, bubble.pause, bubble.generating);
        preview.classList.add("visible");
    }
    else {
        delete preview.dataset.kind;
        previewFix.hidden = true;
        showCloudNotice();
    }
    if (isActive() && !wasActive) {
        pill.dataset.mic = "inactive"; // dim, still bars until real audio arrives
    }
    if (!isActive())
        showMaxWarning(0);
    slowProcessing();
    syncDone();
}
// A long wait after release (e.g. a long dictation on a slow model, D140):
// after SLOW_MS in "processing" with no route line, say what is happening.
const SLOW_MS = 3000;
let slowTimer = 0;
let slowShown = false;
function slowProcessing() {
    if (pillState === "processing") {
        if (!slowTimer && !slowShown) {
            slowTimer = window.setTimeout(() => {
                slowTimer = 0;
                if (pillState !== "processing" || !routeLabel.hidden)
                    return;
                slowShown = true;
                routeLabel.textContent = "Transcribing…";
                routeLabel.hidden = false;
                document.body.classList.add("has-route");
            }, SLOW_MS);
        }
        return;
    }
    window.clearTimeout(slowTimer);
    slowTimer = 0;
    if (slowShown) {
        slowShown = false;
        routeLabel.hidden = true;
        routeLabel.textContent = "";
        document.body.classList.remove("has-route");
    }
}
/** Bubble text; `kind` error / notice adds the dot and, when a settings
 *  page can fix it, the link; answer makes it a card. Live transcript
 *  passes no kind. */
function setBubble(text, kind, pause, generating = false) {
    previewText.textContent = text;
    if (kind)
        preview.dataset.kind = kind;
    else
        delete preview.dataset.kind;
    preview.toggleAttribute("data-generating", generating);
    const fix = kind === "error" || kind === "notice" ? fixFor(text) : null;
    const stop = kind === "speaking";
    previewFix.hidden = !fix && !stop;
    previewFix.textContent = fix?.label ?? "";
    // One link box (the click-through hit area) holding both reading controls.
    if (stop) {
        previewFix.replaceChildren(...(generating ? [] : [control(pause ?? "pause"), " · "]), control("cancel"));
    }
    if (fix)
        previewFix.dataset.page = fix.page;
    else
        delete previewFix.dataset.page;
    scheduleLinkHit();
}
const CONTROL_LABELS = { pause: "Pause", resume: "Resume", cancel: "Stop" };
function control(action) {
    const c = document.createElement("span");
    c.dataset.action = action;
    c.textContent = CONTROL_LABELS[action] ?? action;
    return c;
}
function showPreview(text) {
    setBubble(text);
    preview.classList.toggle("visible", text.length > 0 && isActive());
}
const { listen } = window.__TAURI__.event;
const overlayInvoke = window.__TAURI__.core.invoke;
// Where the bubble's link is (CSS px in the canvas), sent whenever it
// appears, moves (text / chips change the layout) or goes away. Only the
// link box: the bubble text stays click-through.
let linkSent = "null";
let linkFrame = 0;
function syncLinkHit() {
    linkFrame = 0;
    const shown = preview.classList.contains("visible") && !previewFix.hidden;
    const r = shown ? previewFix.getBoundingClientRect() : null;
    const rect = r && r.width > 0 && r.height > 0
        ? { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
        : null;
    const key = JSON.stringify(rect);
    if (key === linkSent)
        return;
    linkSent = key;
    void overlayInvoke("overlay_action", { action: "link_rect", rect }).catch(() => {
        linkSent = ""; // refused (out of bounds): retry on the next change
    });
}
function scheduleLinkHit() {
    if (!linkFrame)
        linkFrame = requestAnimationFrame(syncLinkHit);
}
// Visibility toggles and layout shifts (route / countdown chips, fonts).
new ResizeObserver(scheduleLinkHit).observe(preview);
new ResizeObserver(scheduleLinkHit).observe(document.querySelector(".above"));
new MutationObserver(scheduleLinkHit).observe(preview, {
    attributes: true,
    attributeFilter: ["class", "hidden"],
    subtree: true,
});
// Light / dark: .lw-dark on <html> (overlay.css) from the `theme` pref;
// "system" follows Windows' app mode live.
const darkMedia = window.matchMedia("(prefers-color-scheme: dark)");
let themePref = "system";
function applyTheme() {
    const dark = themePref === "dark" || (themePref === "system" && darkMedia.matches);
    document.documentElement.classList.toggle("lw-dark", dark);
}
function setThemePref(t) {
    themePref = t === "light" || t === "dark" ? t : "system";
    applyTheme();
}
applyTheme();
darkMedia.addEventListener("change", applyTheme);
void overlayInvoke("overlay_theme").then(setThemePref, () => { });
void listen("overlay:theme", (e) => setThemePref(e.payload));
// ✕ / ✓ in hands-free mode. The window never takes focus (WS_EX_NOACTIVATE),
// so clicking does not steal the caret from the target app.
for (const [id, action] of [
    ["btn-cancel", "cancel"],
    ["btn-finish", "finish"],
]) {
    document.getElementById(id)?.addEventListener("mousedown", (e) => {
        e.preventDefault();
        if (pillState === "active_locked")
            void overlayInvoke("overlay_action", { action });
    });
}
// The link opens Settings on its page without taking focus from the app.
previewFix.addEventListener("mousedown", (e) => {
    e.preventDefault();
    const page = previewFix.dataset.page;
    if (page)
        void overlayInvoke("overlay_action", { action: "open_settings", page });
    else if (pillState === "speaking") {
        // Pause / resume / cancel; the next status redraws the card.
        const action = e.target.closest("[data-action]")?.dataset.action;
        if (action)
            void overlayInvoke("overlay_action", { action });
    }
});
// The live transcript only shows while recording. A late clear ("") after
// the recording ended must not blank an error / notice bubble that is up.
void listen("dictation:preview", (e) => {
    if (isActive())
        showPreview(e.payload);
});
void listen("dictation:status", (e) => apply(e.payload));
// The shell showed the window (show number `seq`): ack once a frame has
// been painted, so it can tell a bar that is up but blank (a hidden
// WebView2 slow to repaint) from one that is drawn. Two frames: the first
// callback runs before that frame's paint.
// `ready` once the listener is in place: shows before that are not watched.
void listen("overlay:shown", (e) => {
    const seq = e.payload;
    requestAnimationFrame(() => requestAnimationFrame(() => {
        void overlayInvoke("overlay_action", { action: "painted", seq }).catch(() => { });
    }));
}).then(() => overlayInvoke("overlay_action", { action: "ready" }).catch(() => { }));
void listen("audio:level", (e) => {
    if (!isActive())
        return;
    target = Math.max(0, Math.min(1, e.payload));
    if (target > 0)
        pill.dataset.mic = "active";
});
// Which engine served the last dictation, shown only for a cloud provider
// (C, D18 C7) or a fallback (red dot; D138 removed the always-on badge). A cloud failure ("Cloud STT failed
// (key rejected); used this PC") shows in the bubble above the pill.
const badge = document.getElementById("engine-badge");
let badgeTimer = 0;
// "Done, with engine": the pill shows ✓ + letter while the badge is up and
// nothing newer (recording / working) is on the pill.
function syncDone() {
    const done = !badge.hidden && (pillState === "resting" || pillState === "notice");
    if (done)
        pill.dataset.done = "on";
    else
        delete pill.dataset.done;
}
void listen("dictation:route", (e) => {
    clearTimeout(badgeTimer);
    if (!e.payload) {
        badge.hidden = true;
        syncDone();
        return;
    }
    badge.textContent = e.payload.letter;
    badge.dataset.letter = e.payload.letter;
    badge.classList.toggle("fallback", e.payload.fallback);
    badge.title = e.payload.title ?? (e.payload.fallback ? "fell back" : "");
    badge.hidden = false;
    syncDone();
    badgeTimer = setTimeout(() => {
        badge.hidden = true;
        syncDone();
    }, 4000);
    if (e.payload.message) {
        noticeText = e.payload.message;
        noticeUntil = Date.now() + 4000;
        showCloudNotice();
        setTimeout(showCloudNotice, 4050);
    }
});
// The route event arrives while the pill is still "processing"; the
// notice survives the switch to resting/pasted and expires after 4 s.
function showCloudNotice() {
    // Not over an error: a notice landing just after it would replace it unread.
    if (!noticeText || isActive() || pillState === "error" || pillState === "speaking")
        return;
    if (Date.now() >= noticeUntil) {
        if (previewText.textContent === noticeText) {
            preview.classList.remove("visible");
            delete preview.dataset.kind;
            previewFix.hidden = true;
        }
        noticeText = "";
        return;
    }
    setBubble(noticeText, "notice");
    preview.classList.add("visible");
}
// Live route while recording/processing (router `poll().route`):
// "Transcribing via this PC… / server… / Groq (model)…", relabelled when a
// failover switches route mid-dictation. `null` = hide.
const routeLabel = document.getElementById("route-label");
void listen("dictation:live-route", (e) => {
    const r = e.payload;
    slowShown = false;
    routeLabel.hidden = !r;
    document.body.classList.toggle("has-route", !!r);
    routeLabel.textContent = r ? r.text : "";
    routeLabel.title = r?.title ?? "";
    if (r)
        routeLabel.dataset.engine = r.engine;
    else
        delete routeLabel.dataset.engine;
});
// Max dictation length: the controller warns with the time left; count it
// down on a chip above the pill until the recording ends.
const maxWarn = document.getElementById("max-warn");
let maxWarnTimer = 0;
let maxWarnEnd = 0;
function showMaxWarning(remainingMs) {
    clearInterval(maxWarnTimer);
    maxWarnEnd = Date.now() + remainingMs;
    const tick = () => {
        const left = Math.ceil((maxWarnEnd - Date.now()) / 1000);
        if (left <= 0 || !isActive()) {
            clearInterval(maxWarnTimer);
            maxWarn.hidden = true;
            return;
        }
        maxWarn.textContent = `Recording stops in ${left} s`;
        maxWarn.hidden = false;
    };
    tick();
    if (!maxWarn.hidden)
        maxWarnTimer = setInterval(tick, 250);
}
void listen("dictation:max-warning", (e) => showMaxWarning(e.payload));
const meetingRec = document.getElementById("meeting-rec");
let meetingTimer = 0;
function showMeeting(r) {
    clearInterval(meetingTimer);
    meetingRec.hidden = !r;
    if (!r)
        return;
    const tick = () => {
        const s = Math.max(0, Math.floor((Date.now() - r.started_ms) / 1000));
        const mm = Math.floor(s / 60);
        const ss = String(s % 60).padStart(2, "0");
        meetingRec.textContent = `Recording meeting · ${mm}:${ss}`;
    };
    tick();
    meetingTimer = setInterval(tick, 1000);
}
void listen("meeting:recording", (e) => showMeeting(e.payload));
// Last: apply() touches the badge / countdown elements declared above.
apply({ state: "resting" });
