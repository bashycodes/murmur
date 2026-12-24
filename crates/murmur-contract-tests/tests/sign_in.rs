//! D220: murmur-remote's sign-in (what Windows and, through murmur-ffi,
//! Android use) against a real murmur-server and a mock AI server.

use murmur_cloud::testing::{MockServer, Reply};
use murmur_contract_tests::*;
use murmur_protocol::admin::code;
use murmur_protocol::sign_in::SignIn;
use murmur_remote::admin::AdminClient;

fn request(ai_key: &str) -> SignIn {
    SignIn {
        ai_key: ai_key.into(),
        device_id: "synthetic-device-id-0001".into(),
        device_name: "Test PC".into(),
    }
}

#[test]
fn an_ai_key_becomes_this_devices_murmur_key() {
    let ai = MockServer::start(|r, _| {
        let good = r.header("authorization") == Some(&format!("Bearer {CLOUD_KEY}"));
        Reply::raw(if good { 200 } else { 401 }, "")
    });
    let mut cfg = server_cfg(mock_model("x"));
    cfg.ai_url = Some(ai.url(""));
    cfg.ai_sign_in = Some(true);
    let s = spawn_server(cfg);
    let client = |t: &str| AdminClient::new(server_config(s.addr(), t), "contract-tests");

    // A token left from before is not sent: a dead one changes nothing.
    let new = client("").sign_in(&request(CLOUD_KEY)).unwrap();
    let again = client("old-token-0123456789").sign_in(&request(CLOUD_KEY));
    let again = again.unwrap();
    assert_eq!(new.key.id, again.key.id);
    assert_eq!(client(&again.secret).whoami().unwrap().id, new.key.id);
    assert_eq!(
        client(&new.secret).whoami().unwrap_err().code,
        code::UNAUTHORIZED
    );

    let e = client("")
        .sign_in(&request("sk-LEAKCHECK-bad"))
        .unwrap_err();
    assert_eq!(e.code, code::UNAUTHORIZED);
    assert!(e.message.contains("AI key"), "{e}");
    // Refused here: nothing is sent.
    let asked = ai.count();
    let e = client("").sign_in(&request("sk LEAKCHECK")).unwrap_err();
    assert_eq!(e.code, code::BAD_REQUEST);
    assert!(!format!("{e:?}").contains("LEAKCHECK"));
    assert_eq!(ai.count(), asked);
    // The AI server gone.
    drop(ai);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let e = client("").sign_in(&request(CLOUD_KEY)).unwrap_err();
    assert_eq!(e.code, code::AI_SERVER_ERROR);
}

#[test]
fn no_sign_in_here_or_a_server_too_old_for_it() {
    let s = spawn_mock_server("x");
    let c = AdminClient::new(server_config(s.addr(), ""), "contract-tests");
    let e = c.sign_in(&request(CLOUD_KEY)).unwrap_err();
    assert_eq!(e.code, code::NOT_FOUND);
    // An older server has no such route: a 404 without a body.
    let old = MockServer::fixed(Reply::raw(404, ""));
    let c = AdminClient::new(server_config(old.addr, ""), "contract-tests");
    let e = c.sign_in(&request(CLOUD_KEY)).unwrap_err();
    assert_eq!(e.code, code::UNSUPPORTED);
    assert!(e.message.contains("AI key"), "{e}");
}
