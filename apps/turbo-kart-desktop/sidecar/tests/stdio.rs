//! E7.WINDOWS.1: the real `kart-net-sidecar` binary on the stdio channel
//! (`--endpoint stdio`), which `SidecarHost` uses on Windows: key line then
//! frames on stdin, frames on stdout, log lines on stderr. Runs on every
//! platform. No conductor here, so a provision is refused (startup failure).

use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use turbo_kart_sidecar::protocol::{read_frame, write_frame};

const BIN: &str = env!("CARGO_BIN_EXE_kart-net-sidecar");

/// Spawned like main does: fixed arguments, the key on stdin, and only the
/// variables libuv always passes on Windows (Winsock needs SYSTEMROOT).
/// `first` goes out in one write with the key line, so the two can share a read.
async fn spawn(endpoint: &str, key: &str, first: &[u8]) -> (Child, ChildStdin, ChildStdout) {
    let mut cmd = Command::new(BIN);
    cmd.args(["--endpoint", endpoint]).env_clear().kill_on_drop(true);
    for v in ["SYSTEMROOT", "WINDIR", "TEMP"] {
        if let Ok(value) = std::env::var(v) {
            cmd.env(v, value);
        }
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let (mut i, o) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let mut b = format!("{key}\n").into_bytes();
    b.extend_from_slice(first);
    i.write_all(&b).await.unwrap();
    i.flush().await.unwrap();
    (child, i, o)
}

async fn wait(child: &mut Child) -> Option<i32> {
    tokio::time::timeout(Duration::from_secs(10), child.wait()).await.expect("exits in time").unwrap().code()
}

async fn recv(s: &mut ChildStdout) -> Value {
    let b = tokio::time::timeout(Duration::from_secs(10), read_frame(s)).await.unwrap().unwrap();
    serde_json::from_slice(&b).unwrap()
}

async fn frame(v: Value) -> Vec<u8> {
    let mut b = Vec::new();
    write_frame(&mut b, &serde_json::to_vec(&v).unwrap()).await.unwrap();
    b
}

#[tokio::test]
async fn a_the_binary_proves_the_session_key_on_stdout_and_exits_on_shutdown_or_eof() {
    let key = "0f".repeat(32);
    let (mut child, mut i, mut o) = spawn("stdio", &key, b"").await;
    let hello = recv(&mut o).await;
    assert_eq!((hello["type"].as_str(), hello["protocol"].as_u64()), (Some("hello"), Some(1)));
    assert_eq!(hello["session_key"], key);
    let signing = hello["signing_key"].as_str().unwrap().to_string();
    assert!(signing.starts_with("uhCAk") && signing.len() == 53, "{signing}");
    i.write_all(&frame(json!({ "type": "shutdown" })).await).await.unwrap();
    i.flush().await.unwrap();
    assert_eq!(wait(&mut child).await, Some(0));

    // Main goes away (stdin closed): the sidecar must not outlive it.
    let (mut child, i, mut o) = spawn("stdio", &key, b"").await;
    assert_ne!(recv(&mut o).await["signing_key"], signing.as_str());
    drop(i);
    assert_eq!(wait(&mut child).await, Some(0));
}

#[tokio::test]
async fn a_frame_sharing_a_read_with_the_key_line_is_not_lost() {
    let (mut child, _i, mut o) = spawn("stdio", &"0f".repeat(32), &frame(json!({ "type": "shutdown" })).await).await;
    assert_eq!(recv(&mut o).await["type"], "hello");
    assert_eq!(wait(&mut child).await, Some(0));
}

#[tokio::test]
async fn a_refused_provision_is_a_fatal_startup_failure_without_secrets_on_stderr() {
    // Nothing listens on port 1: the app websocket cannot open.
    let p = frame(json!({
        "type": "provision", "protocol": 1, "origin": "turbo-kart-sidecar",
        "platform": { "app_port": 1, "token": [1] },
        "kart": { "app_port": 1, "token": [2], "cap_secret": vec![7u8; 64] },
    }))
    .await;
    let (child, mut i, mut o) = spawn("stdio", &"11".repeat(32), b"").await;
    let _hello = recv(&mut o).await;
    i.write_all(&p).await.unwrap();
    i.flush().await.unwrap();
    let r = recv(&mut o).await;
    assert_eq!((r["type"].as_str(), r["error"]["code"].as_str()), (Some("fatal"), Some("control_plane")));
    let out = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output()).await.unwrap().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("[7, 7") && !err.contains("cap_secret") && !err.contains(&"11".repeat(32)), "{err}");
}

/// Windows has no named endpoint at all: a pipe name or path is refused.
#[cfg(windows)]
#[tokio::test]
async fn named_endpoints_are_refused_on_windows() {
    for endpoint in [r"\\.\pipe\turbo-kart-0123456789abcdef0123456789abcdef", r"C:\temp\kart-net.sock"] {
        let (mut c, _i, _o) = spawn(endpoint, &"22".repeat(32), b"").await;
        assert_eq!(wait(&mut c).await, Some(1), "{endpoint}");
    }
}
