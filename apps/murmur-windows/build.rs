/// D80 markers no shipped file may contain (tools/checks/no-tts-libs.sh).
const TTS_MARKERS: &[&str] = &["espeak-ng", "espeak_", "piper_phonemize", "phontab"];
/// Release sections (after Unreleased) What's new embeds.
const NOTES_RELEASES: usize = 6;

/// W27: only the newest releases of CHANGELOG.md go into the app, and no
/// entry naming a D80 marker (the exe is checked for them).
fn recent_changelog() {
    println!("cargo:rerun-if-changed=../../CHANGELOG.md");
    let md = std::fs::read_to_string("../../CHANGELOG.md").unwrap_or_default();
    let mut out = String::new();
    let mut entry = String::new();
    let mut versions = 0;
    let flush = |entry: &mut String, out: &mut String| {
        if !TTS_MARKERS.iter().any(|m| entry.contains(m)) {
            out.push_str(entry);
        }
        entry.clear();
    };
    for line in md.lines().skip_while(|l| !l.starts_with("## [")) {
        if line.starts_with("## [") && !line.starts_with("## [Unreleased]") {
            versions += 1;
            if versions > NOTES_RELEASES {
                break;
            }
        }
        if !line.starts_with("  ") || entry.is_empty() {
            flush(&mut entry, &mut out);
        }
        entry.push_str(line);
        entry.push('\n');
    }
    flush(&mut entry, &mut out);
    let dir = std::env::var("OUT_DIR").unwrap();
    std::fs::write(std::path::Path::new(&dir).join("changelog-recent.md"), out).unwrap();
}

fn main() {
    recent_changelog();
    // Local API decoding (src/local_api/media.rs, D203): Media Foundation is
    // delay-loaded, so the app (and every test binary) starts on Windows N
    // or Server without it; media::available() checks before any call.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        for a in [
            "/DELAYLOAD:mfplat.dll",
            "/DELAYLOAD:mfreadwrite.dll",
            "delayimp.lib",
        ] {
            println!("cargo:rustc-link-arg={a}");
        }
    }
    // D26: the installer version is this package's (Tauri reads Cargo.toml);
    // it must equal the repo's VERSION (tools/release.sh stamps both).
    println!("cargo:rerun-if-changed=../../VERSION");
    if let Ok(v) = std::fs::read_to_string("../../VERSION") {
        let pkg = std::env::var("CARGO_PKG_VERSION").unwrap();
        if v.trim() != pkg {
            panic!(
                "VERSION says {} but apps/murmur-windows/Cargo.toml says {pkg}: run tools/release.sh",
                v.trim()
            );
        }
    }
    #[cfg(feature = "app")]
    {
        // Every app command gets an `allow-<command>` permission, so each
        // window can be granted only what it uses (capabilities/*.json;
        // review S18: the overlay may invoke `overlay_action` / `overlay_theme`
        // only, not the history or cloud-key commands).
        const COMMANDS: &[&str] = &[
            "get_prefs",
            "set_prefs",
            "keyboard_language",
            "list_microphones",
            "list_voices",
            "get_model_status",
            "overlay_action",
            "overlay_theme",
            "history_list",
            "history_delete",
            "history_clear",
            "history_copy",
            "history_retry",
            "insights_get",
            "insights_reset",
            "clipboard_copy",
            "note_load",
            "note_edit",
            "note_flush",
            "note_list",
            "note_create",
            "note_delete",
            "note_set_pinned",
            "note_export",
            "note_open",
            "suggestions_list",
            "suggestion_accept",
            "suggestion_dismiss",
            "suggestions_dismiss_many",
            "app_style_choices",
            "recent_apps_clear",
            "dictionary_import",
            "dictionary_export",
            "dictionary_export_text",
            "pick_path",
            "open_external",
            "model_catalog",
            "lid_model_present",
            "llm_backend",
            "machine_fit",
            "whisper_backend",
            "whats_new_seen",
            "whats_new_notes",
            "update_state",
            "update_install",
            "update_cancel",
            "model_download_start",
            "model_import_start",
            "model_folder_scan",
            "model_folder_import",
            "model_download_cancel",
            "server_models",
            "server_model_download",
            "model_delete",
            "voice_action_try",
            "voice_action_template",
            "voice_action_test",
            "plugins_export",
            "plugin_secret_state",
            "plugin_secret_set",
            "webhook_key_state",
            "webhook_key_set",
            "webhook_keys_missing",
            "plugins_import_preview",
            "plugins_import",
            "server_plugins",
            "server_plugin_add",
            "hotkey_capture_start",
            "hotkey_capture_stop",
            "dev_get",
            "dev_validate",
            "dev_set",
            "dev_test_connection",
            "dev_test_session",
            "setup_readiness",
            "setup_server_snapshot",
            "setup_server_restore",
            "setup_ai_server_restore",
            "setup_server_forget",
            "org_view",
            "org_connect",
            "org_apply",
            "org_install_model",
            "admin_status",
            "admin_list_keys",
            "admin_create_key",
            "admin_revoke_key",
            "team_dictionary_refresh",
            "team_dictionary_add",
            "team_dictionary_remove",
            "dev_route_status",
            "dev_cloud_set_key",
            "dev_cloud_clear_key",
            "dev_cloud_set_custom_key",
            "dev_cloud_clear_custom_key",
            "dev_or_custom_models",
            "dev_custom_cleanup_address",
            "dev_cloud_usage",
            "dev_cloud_reset_usage",
            "dev_or_get",
            "dev_or_catalog",
            "dev_or_catalog_status",
            "dev_or_refresh_catalog",
            "dev_or_key_info",
            "dev_or_set_model",
            "dev_or_set_stt",
            "dev_or_set_cleanup",
            "dev_or_set_custom_cleanup",
            "dev_or_set_cleanup_timeouts",
            "dev_cleanup_set_engines",
            "dev_functions_get",
            "dev_function_set",
            "dev_meeting_routes_set",
            "dev_or_set_privacy",
            "dev_or_set_budget",
            "dev_or_ack_notice",
            "dev_or_test_stt",
            "dev_or_test_cleanup",
            "dev_or_cleanup_status",
            "debug_log_status",
            "debug_log_set",
            "debug_log_clear",
            "debug_log_open_folder",
            "backup_save",
            "backup_open",
            "backup_cancel",
            "backup_restore",
            "backup_outcome",
            "meeting_state",
            "meeting_toggle",
            "meeting_list",
            "meeting_get",
            "meeting_copy",
            "meeting_delete",
            "meeting_rename",
            "meeting_name_speaker",
            "meeting_retry",
            "meeting_set_language",
            "meeting_set_context",
            "meeting_summarise",
            "meeting_ask",
            "meeting_ask_cancel",
            "meeting_question_delete",
            "summary_prompt_default",
            "meeting_prompt_answer",
            "meeting_prompt_fit",
            "plugin_popup_fit",
            "local_api_get",
            "local_api_set",
            "local_api_create_key",
            "local_api_remove_key",
        ];
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
        )
        .expect("tauri-build");
    }
}
