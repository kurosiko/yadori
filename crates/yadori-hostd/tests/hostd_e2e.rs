use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use serde_json::{Value, json};
use yadori_package::{MANIFEST_FILE, SigningKeyPair, pack_package};

static HELLO_WASM: OnceLock<Vec<u8>> = OnceLock::new();

fn build_hello_wasm() -> Vec<u8> {
    HELLO_WASM
        .get_or_init(|| {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .to_path_buf();
            let target_dir = root.join("target").join("wasm-plugins");
            let status = Command::new("cargo")
                .current_dir(&root)
                .args([
                    "build",
                    "--release",
                    "--target",
                    "wasm32-wasip2",
                    "--target-dir",
                ])
                .arg(&target_dir)
                .args(["-p", "hello"])
                .status()
                .unwrap();
            assert!(status.success());
            std::fs::read(
                target_dir
                    .join("wasm32-wasip2")
                    .join("release")
                    .join("hello.wasm"),
            )
            .unwrap()
        })
        .clone()
}

fn make_signed_hello_pkg(dir: &std::path::Path) -> PathBuf {
    let kp = SigningKeyPair::generate();
    let manifest = include_str!("../../../plugins/hello/manifest.json");
    let files = BTreeMap::from([
        (MANIFEST_FILE.into(), manifest.as_bytes().to_vec()),
        ("plugin.wasm".into(), build_hello_wasm()),
    ]);
    let pkg = pack_package(&files, Some(&kp)).unwrap();
    let path = dir.join("hello.yadori");
    std::fs::write(&path, pkg).unwrap();
    path
}

#[test]
fn hostd_stdio_serves_pure_jsonrpc_and_calls_hello() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = make_signed_hello_pkg(dir.path());
    let data_dir = dir.path().join("hostdata");

    let mut child = Command::new(env!("CARGO_BIN_EXE_yadori-hostd"))
        .args(["--data-dir"])
        .arg(&data_dir)
        .args(["--stdio", "--plugin"])
        .arg(&pkg_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    let send_and_read = |stdin: &mut std::process::ChildStdin,
                         reader: &mut BufReader<std::process::ChildStdout>,
                         msg: Value|
     -> Value {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).expect("stdout must contain pure JSON-RPC")
    };

    let init = send_and_read(
        &mut stdin,
        &mut reader,
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");

    writeln!(
        stdin,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    stdin.flush().unwrap();

    let list = send_and_read(
        &mut stdin,
        &mut reader,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    );
    assert_eq!(list["result"]["tools"][0]["name"], "hello__greet");

    let call = send_and_read(
        &mut stdin,
        &mut reader,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"hello__greet","arguments":{"name":"stdio"}}}),
    );
    assert_eq!(call["result"]["content"][0]["text"], "hello, stdio!");

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
}

#[tokio::test]
async fn hostd_http_requires_auth_and_calls_hello() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = make_signed_hello_pkg(dir.path());
    let data_dir = dir.path().join("hostdata");

    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);

    let mut child = Command::new(env!("CARGO_BIN_EXE_yadori-hostd"))
        .args(["--data-dir"])
        .arg(&data_dir)
        .args([
            "--http",
            &addr.to_string(),
            "--token",
            "secret123",
            "--plugin",
        ])
        .arg(&pkg_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let client = reqwest::Client::new();
    let url = format!("http://{addr}/mcp");

    // Wait for server to bind (first debug-mode Cranelift compile of hello.wasm takes ~2-3s)
    let mut ready = false;
    for _ in 0..200 {
        if let Some(status) = child.try_wait().unwrap() {
            let mut err = String::new();
            if let Some(mut s) = child.stderr.take() {
                use std::io::Read as _;
                let _ = s.read_to_string(&mut err);
            }
            panic!("hostd exited early ({status}): {err}");
        }
        if let Ok(r) = client.post(&url).body("{}").send().await {
            assert_eq!(r.status(), 401);
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ready, "hostd HTTP server did not start in time");

    let init = client
        .post(&url)
        .bearer_auth("secret123")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}))
        .send()
        .await
        .unwrap();
    assert_eq!(init.status(), 200);
    let sid = init
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();

    let call = client
        .post(&url)
        .bearer_auth("secret123")
        .header("mcp-session-id", &sid)
        .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"hello__greet","arguments":{"name":"http"}}}))
        .send()
        .await
        .unwrap();
    let body: Value = call.json().await.unwrap();
    assert_eq!(body["result"]["content"][0]["text"], "hello, http!");

    let _ = child.kill();
    let _ = child.wait();
}
