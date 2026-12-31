// The app window's shell: the sidebar (main pages, the Engines card,
// Settings), the main panel and the Settings dialog with its own
// sub-navigation. Every page renders its own template into an empty
// container made here (ui/src/pages/**); logic shared by several settings
// pages lives in ui/src/features/*. Prefs fields marked data-save="prefs"
// save on change through the prefs store (the only caller of set_prefs).
import { enginesCard } from "./engines-card.js";
import { engineCards } from "./features/engine-cards.js";
import { functions } from "./features/functions.js";
import { ai, collectAi } from "./features/ai.js";
import { engines } from "./features/engines.js";
import { collectGeneral, general } from "./features/general.js";
import { modelFolderFeature } from "./features/model-folder.js";
import { modelsFeature } from "./features/models.js";
import { openrouter } from "./features/openrouter.js";
import { summaryPrompt } from "./features/summary-prompt.js";
import { shouldFocusSearch, shouldOpenSettings } from "./lib/app-keys.js";
import { $, el, html, setStatus, showSaved } from "./lib/dom.js";
import { ICON, iconEl } from "./lib/icons.js";
import { onEvent } from "./lib/ipc.js";
import { prefsStore } from "./lib/prefs-store.js";
import { router } from "./lib/router.js";
import { mountSettingsSearch } from "./lib/settings-search.js";
import { teamStore } from "./lib/team-store.js";
import { followSystemTheme } from "./lib/theme.js";
import { views } from "./lib/views.js";
import { MAIN_NAV, SETTINGS_NAV } from "./nav.js";
import { onboarding } from "./onboarding/index.js";
import { dictionaryPage, snippetsPage } from "./pages/dictionary.js";
import { homePage } from "./pages/home.js";
import { insightsPage } from "./pages/insights.js";
import { meetingsPage } from "./pages/meetings.js";
import { NOTETAKER_ENABLED, notetakerPage } from "./pages/notetaker.js";
import { pluginsPage } from "./pages/plugins.js";
import { scratchpadPage } from "./pages/scratchpad.js";
import { settingsAppPage } from "./pages/settings/app.js";
import { settingsAppsPage } from "./pages/settings/apps.js";
import { settingsCleanupPage } from "./pages/settings/cleanup.js";
import { settingsDictationPage } from "./pages/settings/dictation.js";
import { settingsEnginePcPage, settingsEnginesPage } from "./pages/settings/engines.js";
import { functionPages, settingsFunctionsPage } from "./pages/settings/functions.js";
import { adminStore, settingsKeysPage } from "./pages/settings/keys.js";
import { settingsOpenrouterPage, settingsOwnAiPage } from "./pages/settings/openrouter.js";
import { settingsPrivacyPage, showRestored } from "./pages/settings/privacy.js";
import { settingsReadAloudPage } from "./pages/settings/read-aloud.js";
import { settingsServerPage } from "./pages/settings/server.js";
import { settingsSpeechPage } from "./pages/settings/speech.js";
import { settingsShortcutsPage } from "./pages/settings/shortcuts.js";
import { stylePage } from "./pages/style.js";
import { updateCard } from "./update-card.js";
import { whatsNew } from "./whats-new.js";
followSystemTheme();
const PAGES = [
    homePage,
    insightsPage,
    dictionaryPage,
    snippetsPage,
    stylePage,
    pluginsPage,
    scratchpadPage,
    // D51: the Notetaker is hidden behind its preview page unless switched on.
    NOTETAKER_ENABLED ? meetingsPage : notetakerPage,
    settingsDictationPage,
    settingsShortcutsPage,
    settingsReadAloudPage,
    settingsAppPage,
    settingsPrivacyPage,
    settingsAppsPage,
    // D194: Engines and Functions, each a list of sub-pages.
    settingsEnginesPage,
    settingsEnginePcPage,
    settingsServerPage,
    settingsKeysPage,
    settingsOwnAiPage,
    settingsOpenrouterPage,
    settingsFunctionsPage,
    settingsSpeechPage,
    settingsCleanupPage,
    ...functionPages,
];
const FEATURES = [general, ai, engines, openrouter, modelsFeature, modelFolderFeature, engineCards, functions, summaryPrompt];
/** Old tray / event tab names -> pages (the tray still sends `settings:tab`). */
const OLD_TABS = {
    general: "settings-dictation",
    ai: "settings-cleanup",
    history: "home",
    insights: "insights",
    dictionary: "dictionary",
    openrouter: "settings-openrouter",
};
function navButton(n) {
    const b = el("button", "fl-nav");
    b.type = "button";
    if (n.id)
        b.id = n.id;
    if (n.page)
        b.dataset.page = n.page;
    b.append(iconEl(n.icon, 20), el("span", "fl-nav-label", n.label));
    if (n.badge) {
        const badge = el("span", "fl-badge fl-badge-dark", n.badge === "or_badge" ? "!" : "");
        badge.id = n.badge;
        badge.hidden = true;
        b.append(badge);
    }
    if (n.beta)
        b.append(el("span", "fl-badge fl-badge-light", "Beta"));
    if (n.later) {
        b.disabled = !n.page;
        b.classList.add("is-later");
        b.title = "Not built yet";
        b.append(el("span", "fl-badge fl-badge-light", "Later"));
    }
    return b;
}
function buildNav() {
    $("main_nav").append(...MAIN_NAV.map(navButton));
    const settings = navButton({ page: "settings", label: "Settings", icon: ICON.settings });
    settings.id = "nav_settings";
    $("foot_nav").append(settings);
    const top = $("settings_nav");
    SETTINGS_NAV.forEach(([title, items, id], i) => {
        const sec = el("div", "lw-nav-group");
        if (id)
            sec.id = id;
        if (i > 0)
            sec.append(el("div", "fl-nav-rule"));
        sec.append(el("div", "fl-nav-section", title), ...items.map(navButton));
        top.append(sec);
    });
}
/** Render every page into its own empty container, then wire. */
function mountPages() {
    for (const p of PAGES) {
        router.register(p);
        const root = el("section", "lw-page-root");
        root.id = `page_${p.id}`;
        root.dataset.pageRoot = p.id;
        root.hidden = true;
        root.append(html(p.template));
        $(p.area === "main" ? "main" : "settings_body").append(root);
    }
    for (const p of PAGES)
        p.init?.();
    for (const f of FEATURES)
        f.init();
    enginesCard.init();
}
// ------------------------------------------------------------ navigation
let lastMain = "home";
let lastSettings = "settings-dictation";
function showPage(area, id) {
    for (const r of document.querySelectorAll("[data-page-root]")) {
        const p = PAGES.find((x) => x.id === r.dataset.pageRoot);
        if (p?.area === area)
            r.hidden = r.dataset.pageRoot !== id;
    }
}
function markNav() {
    const settingsOpen = !$("settings").hidden;
    for (const b of document.querySelectorAll(".lw-sidebar [data-page]")) {
        const on = b.dataset.page === "settings" ? settingsOpen : !settingsOpen && b.dataset.page === lastMain;
        b.classList.toggle("is-active", on);
        if (on)
            b.setAttribute("aria-current", "page");
        else
            b.removeAttribute("aria-current");
    }
    // A sub-page marks its top page (D194).
    let top = lastSettings;
    for (let p = parentOf(top); p; p = parentOf(top))
        top = p;
    for (const b of document.querySelectorAll("#settings_nav [data-page]")) {
        const on = b.dataset.page === top;
        b.classList.toggle("is-active", on);
        if (on)
            b.setAttribute("aria-current", "page");
        else
            b.removeAttribute("aria-current");
    }
}
const parentOf = (id) => PAGES.find((x) => x.id === id)?.parent;
/** Back on a page from one of its sub-pages (breadcrumb, Esc): focus the
 *  row that opened it. Into a sub-page: focus its heading (the row is gone). */
function focusRowOf(id, prev) {
    if (parentOf(id) && parentOf(prev) !== id)
        document.querySelector(`#page_${id} h2`)?.focus({ preventScroll: true });
    let child = prev;
    while (parentOf(child) && parentOf(child) !== id)
        child = parentOf(child) ?? "";
    if (parentOf(child) === id)
        document.querySelector(`#page_${id} [data-go="${child}"]`)?.focus();
}
router.onNavigate((id, prev) => {
    const p = PAGES.find((x) => x.id === id);
    if (!p)
        return;
    const settings = $("settings");
    const wasOpen = !settings.hidden;
    if (p.area === "main") {
        lastMain = id;
        settings.hidden = true;
        showPage("main", id);
        $("main").scrollTop = 0;
    }
    else {
        lastSettings = id;
        settings.hidden = false;
        showPage("settings", id);
        $("settings_body").scrollTop = 0;
        focusRowOf(id, prev);
    }
    // W6: Settings is modal: the app behind it is inert while it is open;
    // focus goes to its search field, and back to the Settings button after.
    const open = !settings.hidden;
    if (open !== wasOpen) {
        $("app_shell").inert = open;
        $(open ? "settings_search" : "nav_settings").focus();
    }
    markNav();
});
function closeSettings() {
    router.go(lastMain);
}
function go(page) {
    router.go(page === "settings" ? lastSettings : page);
}
// ------------------------------------------------------------ saving
let saveTimer = 0;
let statusTimer = 0;
/** A prefs field changed: save those the settings pages show that differ. */
async function savePrefs() {
    if (!prefsStore.get())
        return;
    // AI last: Rules only switches the formatting rules (a general field) on.
    const shown = { ...collectGeneral(), ...collectAi() };
    try {
        await prefsStore.saveShown(shown);
        showSaved("status");
    }
    catch (e) {
        setStatus("status", String(e), false);
    }
    clearTimeout(statusTimer);
    statusTimer = setTimeout(() => ($("status").textContent = ""), 4000);
}
// ------------------------------------------------------------ build gates
/** data-needs: local / remote = an engine in this build, cloud = OpenRouter, dev = engine settings loaded. */
function applyNeeds() {
    const caps = views.dev?.caps;
    const has = {
        local: !!caps?.local,
        remote: !!caps?.remote,
        cloud: !!views.or?.supported,
        dev: !!views.dev,
    };
    for (const e of document.querySelectorAll("[data-needs]"))
        e.hidden = !has[e.dataset.needs ?? ""];
    const admin = !!caps?.remote && adminStore.get().admin;
    $("srv_keys").hidden = !admin;
    // Lost admin (key revoked, server changed) while on the page: leave it.
    if (!admin && router.active() === "settings-keys")
        router.go("settings-server");
    $("engine_row_openrouter").hidden = !views.or || (!views.or.supported && !views.or.notice);
}
// ------------------------------------------------------------ boot
buildNav();
mountPages();
applyNeeds();
mountSettingsSearch($("settings_nav"), PAGES, (id) => router.go(id), (id) => document.getElementById(`page_${id}`), (e) => shouldFocusSearch(e, windowState()));
for (const b of document.querySelectorAll(".lw-sidebar [data-page], #settings_nav [data-page]")) {
    b.addEventListener("click", () => go(b.dataset.page ?? "home"));
}
$("settings_close").addEventListener("click", closeSettings);
$("settings").addEventListener("click", (e) => {
    if (e.target === e.currentTarget)
        closeSettings();
});
/** What is on screen, for the window's own keys (Esc, Ctrl+,). */
function windowState() {
    return {
        settingsOpen: !$("settings").hidden,
        onboardingOpen: onboarding.isOpen(),
        dialogOpen: !!document.querySelector("dialog[open]"),
    };
}
document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape")
        return;
    const w = windowState();
    // An open dialog closes first; a sub-page goes back to its page (D194).
    if (!w.settingsOpen || w.onboardingOpen || w.dialogOpen)
        return;
    const up = parentOf(router.active());
    if (up)
        router.go(up);
    else
        closeSettings();
});
// Ctrl+, opens Settings: this window only, never a global hotkey.
document.addEventListener("keydown", (e) => {
    if (!shouldOpenSettings(e, windowState()))
        return;
    e.preventDefault();
    go("settings");
});
document.addEventListener("change", (e) => {
    const t = e.target;
    if (t.dataset?.save !== "prefs")
        return;
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => void savePrefs(), 30);
});
// Links between pages inside templates.
document.addEventListener("click", (e) => {
    const t = e.target.closest("[data-go]");
    if (t)
        router.go(t.dataset.go ?? "");
});
views.onDev((v) => {
    $("version_row").textContent = `Murmur ${v.version}`;
    applyNeeds();
});
adminStore.onChange((s) => {
    $("srv_keys_who").textContent = s.admin && s.name ? `This app uses the key “${s.name}”.` : "";
    applyNeeds();
});
views.onOr((v) => {
    $("or_badge").hidden = !v?.notice;
    applyNeeds();
});
void onEvent("settings:tab", (e) => go(OLD_TABS[e.payload] ?? e.payload));
async function load() {
    await prefsStore.load();
    for (const f of [...FEATURES, enginesCard]) {
        try {
            await f.load?.();
        }
        catch (e) {
            console.error("load failed", e);
        }
    }
}
router.onNavigate((id, prev) => {
    for (const f of FEATURES)
        f.shown?.(id, id !== prev);
});
// First-run setup: over the shell until finished; Settings → Appearance and app can
// run it again. Finishing reloads every page's state from the backend.
onboarding.init(load);
whatsNew.init();
void updateCard.init();
document.addEventListener("click", (e) => {
    const run = e.target.closest("[data-run-setup]");
    if (!run)
        return;
    closeSettings();
    void onboarding.open((run.dataset.runSetup || undefined));
});
// The server's team dictionary: fetched again (usually a 304) when Settings
// loads or comes back into view, and after a server save.
void teamStore.refresh();
document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible")
        teamStore.refreshIfOlder(30000);
});
views.onDev(() => teamStore.refreshIfOlder(2000));
router.go("home");
void load().then(async () => {
    if (await showRestored())
        return;
    if (prefsStore.get()?.onboarded === false)
        void onboarding.open();
    else if (prefsStore.get()?.whats_new_2)
        whatsNew.show();
});
