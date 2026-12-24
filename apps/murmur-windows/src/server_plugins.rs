//! The plugins the saved murmur-server offers (`murmur_protocol::plugins`,
//! D224), for the Plugins page. The last good copy is kept in
//! `server-plugins.json` next to `prefs.json` (`murmur_remote::plugins`,
//! shared with Android). A plugin a person added is in their prefs and
//! needs neither.

use std::path::{Path, PathBuf};

use murmur_core::actions::VoiceActions;

use crate::dev_settings::DevSettings;

/// The cache file next to `prefs_path`.
pub fn cache_path(prefs_path: &Path) -> PathBuf {
    prefs_path.with_file_name("server-plugins.json")
}

/// The saved server's plugins: the last good copy, asking the server first
/// with `fetch` (blocking, ≤ 15 s). None without a server.
/// shortcut: why a fetch failed isn't shown, the page keeps the last copy;
/// show it when people ask why an update is missing.
#[cfg_attr(not(feature = "remote"), allow(unused_variables))]
pub fn load(dev: &DevSettings, cache: &Path, fetch: bool) -> VoiceActions {
    #[cfg(feature = "remote")]
    if let Ok(c) = crate::server_admin::client(dev) {
        let cache = murmur_remote::plugins::PluginsCache::new(cache);
        return match fetch {
            true => cache.refresh(&c).0,
            false => cache.cached(&c),
        };
    }
    VoiceActions::default()
}
