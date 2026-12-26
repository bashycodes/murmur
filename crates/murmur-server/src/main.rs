//! `murmur-server [--config PATH] [--token-file PATH]` (`--insecure-bind-any`: accepted, no-op, D111)
//! `murmur-server gen-token --out PATH`
//! `murmur-server check-config [--config PATH]`
//! `murmur-server keys add <name> [--admin] | list | revoke <name|id> [--force]` (D38)
//! `murmur-server keys revoke --sign-in-keys [--yes]` (D220)
//! `murmur-server keys import <file|-> [--ai] [--prune [--yes]]` (D236)
//! `murmur-server library list` (D40)

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use murmur_server::{config, Config, Pool};

const DEFAULT_CONFIG: &str = "/etc/murmur-server/config.toml";
const SYSTEM_STATE_DIR: &str = "/var/lib/murmur-server";

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  murmur-server [--config PATH] [--token-file PATH]\n  murmur-server gen-token --out PATH\n  murmur-server check-config [--config PATH] [--token-file PATH]\n  murmur-server keys add <name> [--admin] [--config PATH] [--state-dir DIR]\n  murmur-server keys list [--config PATH] [--state-dir DIR]\n  murmur-server keys revoke <name|id> [--force] [--config PATH] [--state-dir DIR]\n  murmur-server keys revoke --sign-in-keys [--yes] [--config PATH] [--state-dir DIR]\n  murmur-server keys import <file|-> [--ai] [--prune [--yes]] [--config PATH] [--state-dir DIR]\n  murmur-server library list [--config PATH] [--state-dir DIR]"
    );
    ExitCode::from(2)
}

struct Args {
    cmd: String,
    config: PathBuf,
    token_file: Option<PathBuf>,
    out: Option<PathBuf>,
    state_dir: Option<PathBuf>,
    admin: bool,
    /// `keys revoke --force`: allow revoking the last admin key.
    force: bool,
    /// `keys revoke --sign-in-keys`: every key made by AI key sign-in.
    sign_in_keys: bool,
    /// `--yes`: don't ask first.
    yes: bool,
    /// `keys import --ai`: they are keys for the AI server, too.
    ai: bool,
    /// `keys import --prune`: revoke the imported keys that aren't listed.
    prune: bool,
    /// `keys` / `library` arguments (`add NAME`, `list`, `revoke NAME|ID`).
    rest: Vec<String>,
}

fn parse() -> Option<Args> {
    let mut a = Args {
        cmd: "serve".into(),
        config: DEFAULT_CONFIG.into(),
        token_file: None,
        out: None,
        state_dir: None,
        admin: false,
        force: false,
        sign_in_keys: false,
        yes: false,
        ai: false,
        prune: false,
        rest: Vec::new(),
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--config" => a.config = it.next()?.into(),
            "--token-file" => a.token_file = Some(it.next()?.into()),
            "--out" => a.out = Some(it.next()?.into()),
            // No-op (plain ws:// on any bind is the default, D111); accepted so
            // existing command lines keep working.
            "--insecure-bind-any" => {}
            "--state-dir" => a.state_dir = Some(it.next()?.into()),
            "--admin" => a.admin = true,
            "--force" => a.force = true,
            "--sign-in-keys" => a.sign_in_keys = true,
            "--yes" => a.yes = true,
            "--ai" => a.ai = true,
            "--prune" => a.prune = true,
            "gen-token" | "check-config" | "serve" | "keys" | "library" if a.cmd == "serve" => {
                a.cmd = x
            }
            _ if matches!(a.cmd.as_str(), "keys" | "library") && !x.starts_with("--") => {
                a.rest.push(x)
            }
            _ => return None,
        }
    }
    Some(a)
}

fn load_unchecked(a: &Args) -> Result<Config, String> {
    let mut c = Config::load(&a.config)?;
    if a.token_file.is_some() {
        c.token_file = a.token_file.clone();
    }
    if a.state_dir.is_some() {
        c.state_dir = a.state_dir.clone();
    }
    // A system install (config under /etc) keeps its state in the unit's
    // StateDirectory; the CLI, run by root outside the unit, has no
    // $STATE_DIRECTORY, so default to the same place (D38).
    if c.state_dir.is_none()
        && std::env::var_os("STATE_DIRECTORY").is_none()
        && a.config.starts_with("/etc")
    {
        c.state_dir = Some(SYSTEM_STATE_DIR.into());
    }
    c.apply_whisper_lib_env(std::env::var("MURMUR_WHISPER_LIB").ok());
    c.apply_ai_url_env(std::env::var("MURMUR_AI_URL").ok());
    c.apply_org_setup_env(std::env::var("MURMUR_ORG_SETUP").ok());
    c.apply_plugins_env(std::env::var("MURMUR_PLUGINS").ok());
    c.apply_updates_env(std::env::var("MURMUR_UPDATES").ok());
    c.apply_ai_sign_in_env(
        std::env::var("MURMUR_AI_SIGN_IN").ok(),
        std::env::var("MURMUR_AI_SIGN_IN_PLAIN_HTTP").ok(),
    );
    Ok(c)
}

fn load(a: &Args) -> Result<Config, String> {
    let c = load_unchecked(a)?;
    c.validate()?;
    Ok(c)
}

fn main() -> ExitCode {
    let Some(a) = parse() else { return usage() };
    match a.cmd.as_str() {
        "gen-token" => {
            let Some(out) = &a.out else { return usage() };
            match config::write_token(out) {
                Ok(_) => {
                    eprintln!("wrote a new token to {} (mode 0600)", out.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("gen-token: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "check-config" => match load(&a) {
            Ok(c) => {
                println!(
                    "config ok: bind={:?} workers={} asr={:?}",
                    c.bind, c.workers, c.model.asr_backend
                );
                for (lang, m) in &c.model.languages {
                    println!("language {lang}: asr={:?} {}", m.asr_backend, m.asr_path);
                }
                if let Some(d) = c.keys_dir().filter(|_| c.auth == config::AuthMode::Token) {
                    println!("keys: {}", d.join(murmur_server::keys::KEYS_FILE).display());
                }
                // Never a failure: the server starts without a good setup file.
                if let Some(p) = &c.org_setup {
                    use murmur_server::{library::Library, org_setup};
                    let state = match org_setup::read(p) {
                        Ok(Some(s)) => {
                            let lib = Library::from_config(&c);
                            match org_setup::warning(&s, lib.as_ref().map(|l| l.dir())) {
                                Some(w) => format!("ok, warning: {w}"),
                                None => "ok".into(),
                            }
                        }
                        Ok(None) => "no such file".into(),
                        Err(e) => format!("error: {e}"),
                    };
                    println!("organization setup {}: {state}", p.display());
                }
                if let Some(p) = &c.plugins {
                    use murmur_protocol::plugins::items;
                    let state = match murmur_server::plugins::read(p) {
                        Ok(Some(doc)) => format!("ok, {} plugins", items(&doc).len()),
                        Ok(None) => "no such file".into(),
                        Err(e) => format!("error: {e}"),
                    };
                    println!("plugins {}: {state}", p.display());
                }
                if let Some(d) = &c.updates {
                    use murmur_protocol::updates::UPDATE_FILE;
                    let found = murmur_server::updates::read(&d.join(UPDATE_FILE));
                    let state = match found.and_then(|u| u.map(|u| u.form()).transpose()) {
                        Ok(Some(m)) => {
                            let has: Vec<_> = m.files.iter().map(|f| &*f.platform).collect();
                            let (v, has) = (m.version, has.join(", "));
                            format!("ok, {v} for {has} (signature not checked)")
                        }
                        Ok(None) => format!("no {UPDATE_FILE}"),
                        Err(e) => format!("error: {e}"),
                    };
                    println!("app update {}: {state}", d.display());
                }
                println!("AI key sign-in: {}", murmur_server::sign_in::state(&c));
                if c.debug.capture {
                    println!(
                        "debug capture: on, {} (newest {} files, {} h)",
                        c.debug
                            .resolve_dir(c.keys_dir())
                            .expect("validated")
                            .display(),
                        c.debug.max_files,
                        c.debug.max_age_h
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("config error: {e}");
                ExitCode::FAILURE
            }
        },
        "keys" => keys(&a),
        "library" => library(&a),
        _ => serve(&a),
    }
}

/// `murmur-server keys …` (D38). Works on the same files as the running
/// server, which picks the change up on the next connection, and when the
/// open ones next ask ([`murmur_server::keys::RECHECK`]).
fn keys(a: &Args) -> ExitCode {
    let run = || -> Result<(), String> {
        let c = load_unchecked(a)?;
        if c.auth == config::AuthMode::None {
            return Err("auth = \"none\": this server does not use keys".into());
        }
        let dir = c
            .keys_dir()
            .ok_or("no state directory for the keys file (pass --state-dir)")?;
        // Imports token_file as `owner` first, exactly as the server would.
        let store = murmur_server::keys::KeyStore::open(&dir, c.resolve_token()?.as_deref())?;
        match a.rest.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            ["add", name] => {
                let (k, secret) = store.add(name, a.admin)?;
                eprintln!(
                    "added key {:?} (id {}{}). Its secret, shown only now; paste it into the app as the token:",
                    k.name,
                    k.id,
                    if k.admin { ", admin" } else { "" }
                );
                println!("{secret}");
            }
            ["list"] => print!("{}", murmur_server::keys::table(&store.list())),
            ["revoke"] if a.sign_in_keys => revoke_signed_in(&store, a.yes)?,
            ["revoke", who] if !a.sign_in_keys => {
                let k = store.revoke(who, a.force).map_err(|e| match e {
                    murmur_server::keys::KeyError::LastAdmin(m) => {
                        format!("{m} (or pass --force)")
                    }
                    e => e.to_string(),
                })?;
                eprintln!(
                    "revoked key {:?} (id {}): new connections with it get 401; open ones close within a few seconds, or once a running dictation is done",
                    k.name, k.id
                );
            }
            ["import", list] if !a.admin => import(&store, list, a)?,
            _ => {
                return Err(
                    "expected `keys add <name> [--admin]`, `keys list`, `keys revoke <name|id>`, `keys revoke --sign-in-keys` or `keys import <file or ->`"
                        .into(),
                )
            }
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("keys: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `keys revoke --sign-in-keys` (D220).
fn revoke_signed_in(store: &murmur_server::keys::KeyStore, yes: bool) -> Result<(), String> {
    let n = store
        .list()
        .iter()
        .filter(|k| k.key.active_sign_in())
        .count();
    // Named, because with sudo or another --config it may not be the server's.
    let file = store.keys_path().unwrap_or_default();
    let file = file.display();
    if n == 0 {
        eprintln!("nothing to revoke: no active sign-in keys in {file}");
        return Ok(());
    }
    eprintln!("active sign-in keys: {n} (in {file}). Admin keys and keys added by name stay");
    if !yes {
        ask_to_revoke("nothing revoked")?;
    }
    // Counted again: people may have signed in since.
    let n = store.revoke_signed_in()?;
    eprintln!("revoked sign-in keys: {n} (in {file}). New connections with them get 401; open ones close within a few seconds, or once a running dictation is done. Someone whose AI key still works can sign in again: remove that key before you revoke");
    Ok(())
}

/// Ask on the terminal. Without a yes the error starts with `no`.
fn ask_to_revoke(no: &str) -> Result<(), String> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return Err(format!(
            "{no}: no terminal to ask on, pass --yes to revoke them"
        ));
    }
    eprint!("Revoke them all? [y/N] ");
    let mut answer = String::new();
    stdin.read_line(&mut answer).map_err(|e| e.to_string())?;
    match answer.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => Err(no.into()),
    }
}

/// `keys import` (D236).
fn import(store: &murmur_server::keys::KeyStore, list: &str, a: &Args) -> Result<(), String> {
    let no = "nothing changed";
    let read = match list {
        "-" => {
            let mut b = Vec::new();
            std::io::stdin().read_to_end(&mut b).map(|_| b)
        }
        file => std::fs::read(file),
    };
    // Doesn't repeat the file's name: it may be a key, typed in its place.
    let read = read.map_err(|e| format!("{no}: can't read the list: {e}"))?;
    let list = murmur_server::keys::read_list(&String::from_utf8_lossy(&read))
        .map_err(|e| format!("{no}: {e}"))?;
    let file = store.keys_path().unwrap_or_default();
    let file = file.display();
    if a.prune {
        if list.is_empty() {
            return Err(format!(
                "{no}: the list is empty, and --prune would revoke every imported key"
            ));
        }
        let n = store.unlisted(&list);
        if n > 0 {
            eprintln!("imported keys that are no longer in the list: {n} (in {file})");
            if !a.yes {
                ask_to_revoke(no)?;
            }
        }
    }
    let n = store.import(&list, a.ai, a.prune)?;
    eprintln!(
        "{} added, {} already there, {} revoked, {} still revoked (in {file})",
        n.added, n.already_there, n.revoked, n.still_revoked
    );
    Ok(())
}

/// `murmur-server library list` (D40): scans the library like the server does
/// (sharing its hash cache) and prints what is served and what is skipped.
fn library(a: &Args) -> ExitCode {
    let run = || -> Result<(), String> {
        if a.rest != ["list"] {
            return Err("expected `library list`".into());
        }
        let c = load_unchecked(a)?;
        let lib = murmur_server::library::Library::from_config(&c)
            .ok_or("no library folder: set [library] dir or state_dir (or pass --state-dir)")?;
        let idx = lib.rescan();
        print!("{}", murmur_server::library::table(lib.dir(), &idx));
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("library: {e}");
            ExitCode::FAILURE
        }
    }
}

fn serve(a: &Args) -> ExitCode {
    let cfg = match load(a) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            return ExitCode::FAILURE;
        }
    };
    murmur_server::logging::init(&cfg.log.level);

    // Models load before any listener binds.
    let t0 = Instant::now();
    let pool = match Pool::load(&cfg.model, cfg.workers, cfg.max_queue) {
        Ok(p) => Arc::new(p),
        Err(e) => {
            tracing::error!(kind = e.kind(), "model load failed: {e}");
            return ExitCode::FAILURE;
        }
    };
    let load_ms = t0.elapsed().as_millis();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("tokio runtime");
    rt.block_on(async move {
        let mut listeners = Vec::new();
        for addr in cfg.bind_addrs().expect("validated") {
            match tokio::net::TcpListener::bind(addr).await {
                Ok(l) => listeners.push(l),
                Err(e) => {
                    tracing::error!("bind {addr}: {e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        let workers = pool.workers();
        let asr = pool.asr_backend.clone();
        let languages: Vec<String> = pool
            .languages
            .iter()
            .map(|(k, (b, _))| format!("{k}={b}"))
            .collect();
        let h = match murmur_server::serve_with_pool(cfg, pool, listeners).await {
            Ok(h) => h,
            Err(e) => {
                tracing::error!("{e}");
                return ExitCode::FAILURE;
            }
        };
        let addrs: Vec<String> = h.addrs.iter().map(|a| a.to_string()).collect();
        tracing::info!(
            version = murmur_build_info::FULL,
            workers,
            asr = %asr,
            languages = %languages.join(","),
            load_ms,
            listening = %addrs.join(","),
            "ready"
        );
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
        tracing::info!("shutting down");
        h.kill();
        ExitCode::SUCCESS
    })
}
