//! JNI exports for the Android "Users & keys" page (D39; features `jni` +
//! `admin`, so only the `hybrid` / `remote` flavours' library has them).
//!
//! Static natives on `dev.murmur.admin.NativeAdmin` (Kotlin `object` +
//! `@JvmStatic external`), kept apart from `NativeMurmurCore` so the admin
//! surface is one file on each side. Contract:
//! `apps/murmur-android/JNI_CONTRACT.md` "Admin API". Each call is blocking
//! (≤ `murmur_remote::admin::REQUEST_TIMEOUT`) and answers the JSON envelope of
//! [`crate::admin_api`]; it never returns null, panics into the JVM or leaves
//! a Java exception pending. Nothing is logged.

use std::panic::{catch_unwind, AssertUnwindSafe};

use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jstring};
use jni::JNIEnv;

use crate::admin_api;

const PANIC: &str = r#"{"ok":false,"code":"server_error","message":"panic inside murmur-ffi"}"#;

fn clear(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

fn arg(env: &mut JNIEnv, s: &JString) -> Option<String> {
    if s.is_null() {
        return None;
    }
    match env.get_string(s) {
        Ok(s) => Some(s.into()),
        Err(_) => {
            clear(env);
            None
        }
    }
}

fn bad_arg(what: &str) -> String {
    serde_json::json!({"ok": false, "code": "bad_request", "message": format!("{what}: null or invalid string")})
        .to_string()
}

/// Run `f` (panics become an error answer) and hand its answer to Java,
/// wiping the Rust copy (it may hold a new key's secret).
fn reply(env: &mut JNIEnv, f: impl FnOnce(&mut JNIEnv) -> String) -> jstring {
    let mut s = catch_unwind(AssertUnwindSafe(|| f(env))).unwrap_or_else(|_| PANIC.to_owned());
    let r = match env.new_string(&s) {
        Ok(j) => j.into_raw(),
        Err(_) => {
            clear(env);
            match env.new_string(PANIC) {
                Ok(j) => j.into_raw(),
                Err(_) => {
                    clear(env);
                    std::ptr::null_mut()
                }
            }
        }
    };
    admin_api::wipe(&mut s);
    r
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeAdminWhoami(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
) -> jstring {
    reply(&mut env, |env| match arg(env, &server) {
        Some(cfg) => admin_api::whoami(&cfg),
        None => bad_arg("server config"),
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeAdminListKeys(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
) -> jstring {
    reply(&mut env, |env| match arg(env, &server) {
        Some(cfg) => admin_api::list_keys(&cfg),
        None => bad_arg("server config"),
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeAdminCreateKey(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    name: JString,
    admin: jboolean,
) -> jstring {
    reply(&mut env, |env| match (arg(env, &server), arg(env, &name)) {
        (Some(cfg), Some(name)) => admin_api::create_key(&cfg, &name, admin != 0),
        (None, _) => bad_arg("server config"),
        (_, None) => bad_arg("key name"),
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeAdminRevokeKey(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    id: JString,
) -> jstring {
    reply(&mut env, |env| match (arg(env, &server), arg(env, &id)) {
        (Some(cfg), Some(id)) => admin_api::revoke_key(&cfg, &id),
        (None, _) => bad_arg("server config"),
        (_, None) => bad_arg("key id"),
    })
}

// ---- team dictionary (`murmur_protocol::dictionary`): any key reads, admin
// keys edit; `cache` is the app's cache file path.

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryCached(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (arg(env, &server), arg(env, &cache)) {
            (Some(cfg), Some(cache)) => admin_api::team_dictionary_cached(&cfg, &cache),
            (None, _) => bad_arg("server config"),
            (_, None) => bad_arg("cache path"),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryRefresh(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (arg(env, &server), arg(env, &cache)) {
            (Some(cfg), Some(cache)) => admin_api::team_dictionary_refresh(&cfg, &cache),
            (None, _) => bad_arg("server config"),
            (_, None) => bad_arg("cache path"),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryAdd(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
    word: JString,
    replacement: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (
            arg(env, &server),
            arg(env, &cache),
            arg(env, &word),
            arg(env, &replacement),
        ) {
            (Some(cfg), Some(cache), Some(w), r) => {
                admin_api::team_dictionary_add(&cfg, &cache, &w, r.as_deref().unwrap_or(""))
            }
            (None, ..) => bad_arg("server config"),
            (_, None, ..) => bad_arg("cache path"),
            _ => bad_arg("word"),
        }
    })
}

#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeTeamDictionaryRemove(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
    word: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (arg(env, &server), arg(env, &cache), arg(env, &word)) {
            (Some(cfg), Some(cache), Some(w)) => {
                admin_api::team_dictionary_remove(&cfg, &cache, &w)
            }
            (None, ..) => bad_arg("server config"),
            (_, None, _) => bad_arg("cache path"),
            _ => bad_arg("word"),
        }
    })
}

/// The server's organization setup (D214); `cache` is the app's cache file
/// path.
#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeOrgSetupRefresh(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (arg(env, &server), arg(env, &cache)) {
            (Some(cfg), Some(cache)) => admin_api::org_setup_refresh(&cfg, &cache),
            (None, _) => bad_arg("server config"),
            (_, None) => bad_arg("cache path"),
        }
    })
}

/// The server's plugins (D224), or with `fetch` false the app's cached copy
/// at `cache`.
#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeServerPlugins(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    cache: JString,
    fetch: jboolean,
) -> jstring {
    reply(&mut env, |env| {
        match (arg(env, &server), arg(env, &cache)) {
            (Some(cfg), Some(cache)) => admin_api::server_plugins(&cfg, &cache, fetch != 0),
            (None, _) => bad_arg("server config"),
            (_, None) => bad_arg("cache path"),
        }
    })
}

/// "Set up with my organization" (D225): one [`crate::org_api::call`].
#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeOrg(
    mut env: JNIEnv,
    _c: JClass,
    request: JString,
) -> jstring {
    reply(&mut env, |env| match arg(env, &request) {
        Some(mut r) => {
            let answer = crate::org_api::call(&r);
            admin_api::wipe(&mut r);
            answer
        }
        None => bad_arg("request"),
    })
}

/// Sign in with the person's AI key (D220): this device's new Murmur key.
#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeSignIn(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    ai_key: JString,
    device_id: JString,
    device_name: JString,
) -> jstring {
    reply(&mut env, |env| {
        match (
            arg(env, &server),
            arg(env, &ai_key),
            arg(env, &device_id),
            arg(env, &device_name),
        ) {
            (Some(cfg), Some(key), Some(id), name) => {
                admin_api::sign_in(&cfg, key, id, name.unwrap_or_default())
            }
            (None, ..) => bad_arg("server config"),
            (_, None, ..) => bad_arg("AI key"),
            _ => bad_arg("device id"),
        }
    })
}

/// Read aloud with murmur-server's voice (D137), blocking: the WAV, or null
/// (no address or token saved, or any failure: the shell tries its next
/// voice). Never logs the text.
#[no_mangle]
pub extern "system" fn Java_dev_murmur_admin_NativeAdmin_nativeServerSpeech(
    mut env: JNIEnv,
    _c: JClass,
    server: JString,
    text: JString,
    voice: JString,
    lang: JString,
    speed: jni::sys::jfloat,
) -> jni::sys::jbyteArray {
    catch_unwind(AssertUnwindSafe(|| {
        let (cfg, t) = (arg(&mut env, &server)?, arg(&mut env, &text)?);
        let (v, l) = (
            arg(&mut env, &voice).unwrap_or_default(),
            arg(&mut env, &lang).unwrap_or_default(),
        );
        let wav = admin_api::server_speech(&cfg, &t, &v, &l, speed)?;
        let a = env.byte_array_from_slice(&wav);
        if a.is_err() {
            clear(&mut env);
        }
        a.ok().map(|a| a.into_raw())
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}
