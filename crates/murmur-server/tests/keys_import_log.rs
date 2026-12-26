//! No imported key and no hash gets into the server's log (D236). A test binary
//! of its own: it reads everything the process logs.

mod common;

use common::*;
use murmur_server::keys::{read_list, sha256_hex};

#[tokio::test(flavor = "multi_thread")]
async fn no_key_and_no_hash_in_the_log() {
    let d = tempfile::tempdir().unwrap();
    let log = d.path().join("log");
    let file = std::fs::File::create(&log).unwrap();
    tracing_subscriber::fmt()
        .with_ansi(false)
        // Not the test's own client, which logs its headers.
        .with_env_filter("info,murmur_server=trace")
        .with_writer(std::sync::Mutex::new(file))
        .init();
    let (plain, by_hash) = ("sk-LEAKCHECK-ann-000001", "sk-LEAKCHECK-ben-000002");
    let list = format!("ann,{plain}\nben,sha256:{}\n", sha256_hex(by_hash));
    let list = read_list(&list).unwrap();
    let s = start(file_cfg(d.path())).await;
    // As the CLI does it, and in the server's own process.
    cli(d.path()).import(&list, true, false).unwrap();
    let mut open = Vec::new();
    for key in [plain, by_hash] {
        let mut ws = connect(s.addr(), Some(key)).await.unwrap();
        hello(&mut ws).await;
        dictate(&mut ws, 1, 300).await;
        assert_eq!(http_get(s.addr(), "/v1/whoami", Some(key)).await.0, 200);
        open.push(ws);
    }
    let store = s.keys().unwrap();
    assert_eq!(store.import(&list[..1], true, true).unwrap().revoked, 1);
    closed_as_revoked(&mut open[1]).await;
    assert!(connect(s.addr(), Some(by_hash)).await.is_err());
    s.kill();

    let log = std::fs::read_to_string(&log).unwrap();
    assert!(
        log.contains("connected") && log.contains("rejected"),
        "{log}"
    );
    for key in [plain, by_hash] {
        assert!(
            !log.contains(key) && !log.contains(&sha256_hex(key)),
            "{log}"
        );
    }
}
