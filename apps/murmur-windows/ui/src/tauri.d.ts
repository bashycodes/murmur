// Minimal typing for the global Tauri API (app.withGlobalTauri = true), so
// the front-end needs no bundler and no npm runtime dependencies.
interface TauriEvent<T> {
  payload: T;
}

interface Window {
  /** The plugin pop-up's text (src/app.rs `show_plugin_popup`). */
  __MURMUR_POPUP__?: string;
  __TAURI__: {
    core: {
      invoke<T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T>;
    };
    event: {
      listen<T>(event: string, cb: (e: TauriEvent<T>) => void): Promise<() => void>;
    };
    window: {
      getCurrentWindow(): { close(): Promise<void> };
    };
  };
}
