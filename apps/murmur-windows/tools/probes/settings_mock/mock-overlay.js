// Browser stand-in for window.__TAURI__ in ui/dist/overlay.html (and
// meeting-prompt.html and plugin-popup.html, which only invoke and close). Probe only:
// window.__emit(event, payload) fires the backend events the overlay listens to;
// every invoke (overlay_action, overlay_theme, meeting_prompt_*) is logged to window.__actions;
// overlay_theme answers window.__theme (set before load via an init script).
(() => {
  const handlers = {};
  window.__actions = [];
  window.__emit = (event, payload) => (handlers[event] || []).forEach((h) => h({ event, payload }));
  window.__TAURI__ = {
    event: {
      listen: async (event, h) => {
        (handlers[event] = handlers[event] || []).push(h);
        return () => {};
      },
    },
    window: {
      getCurrentWindow: () => ({ close: async () => window.__actions.push({ cmd: "close", args: null }) }),
    },
    core: {
      invoke: async (cmd, args) => {
        window.__actions.push({ cmd, args });
        return cmd === "overlay_theme" ? (window.__theme ?? "system") : null;
      },
    },
  };
})();
