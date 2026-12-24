use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

use serde_json::Value;

static HELLO_WASM: OnceLock<PathBuf> = OnceLock::new();

fn build_hello_wasm() -> &'static PathBuf {
    HELLO_WASM.get_or_init(|| {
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
        target_dir
            .join("wasm32-wasip2")
            .join("release")
            .join("hello.wasm")
    })
}

#[test]
fn cli_keygen_new_pack_inspect_and_run() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_yadori");
    let key_path = dir.path().join("dev.key");
    let scaffold_dir = dir.path().join("my_plugin");
    let pkg_path = dir.path().join("hello.yadori");

    let out = Command::new(bin)
        .args(["keygen"])
        .arg(&key_path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let key_stdout = String::from_utf8_lossy(&out.stdout);
    assert!(key_stdout.contains("fingerprint_sha256:"));

    let out = Command::new(bin)
        .args(["plugin", "new", "my_plugin", "--dir"])
        .arg(&scaffold_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(scaffold_dir.join("manifest.json").exists());
    assert!(scaffold_dir.join("src/lib.rs").exists());

    let hello_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("plugins/hello");
    let out = Command::new(bin)
        .args(["plugin", "pack"])
        .arg(&hello_dir)
        .args(["--wasm"])
        .arg(build_hello_wasm())
        .args(["--out"])
        .arg(&pkg_path)
        .args(["--key"])
        .arg(&key_path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(bin)
        .args(["plugin", "inspect"])
        .arg(&pkg_path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let inspected: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(inspected["id"], "hello");
    assert!(inspected["publisher_fingerprint"].is_string());
    let imports = inspected["imports"].as_array().expect("imports array");
    let exports = inspected["exports"].as_array().expect("exports array");
    assert!(!imports.is_empty(), "expected non-empty imports");
    assert!(
        exports
            .iter()
            .any(|v| v.as_str() == Some("yadori:plugin/tools@0.1.0")),
        "expected tools export in {exports:?}"
    );

    let out = Command::new(bin)
        .args(["plugin", "run"])
        .arg(&pkg_path)
        .args(["--tool", "greet", "--args", r#"{"name":"CLI"}"#])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("hello, CLI!"), "got: {stdout}");
}

#[test]
fn cli_sign_unsigned_package_and_debug_replay_core() {
    let dir = tempfile::tempdir().unwrap();
    let bin = env!("CARGO_BIN_EXE_yadori");
    let key_path = dir.path().join("dev.key");
    let unsigned_pkg = dir.path().join("hello-unsigned.yadori");
    let signed_pkg = dir.path().join("hello-signed.yadori");
    let hello_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("plugins/hello");

    let keygen = Command::new(bin)
        .args(["keygen"])
        .arg(&key_path)
        .output()
        .unwrap();
    assert!(keygen.status.success());
    let fp = String::from_utf8_lossy(&keygen.stdout)
        .lines()
        .find_map(|l| l.strip_prefix("fingerprint_sha256: "))
        .unwrap()
        .trim()
        .to_string();

    // Pack unsigned
    let pack = Command::new(bin)
        .args(["plugin", "pack"])
        .arg(&hello_dir)
        .args(["--wasm"])
        .arg(build_hello_wasm())
        .args(["--out"])
        .arg(&unsigned_pkg)
        .output()
        .unwrap();
    assert!(pack.status.success());

    // Strict inspect rejects unsigned
    let strict_unsigned = Command::new(bin)
        .args(["plugin", "inspect"])
        .arg(&unsigned_pkg)
        .output()
        .unwrap();
    assert!(!strict_unsigned.status.success());

    // Sign into signed_pkg
    let sign = Command::new(bin)
        .args(["plugin", "sign"])
        .arg(&unsigned_pkg)
        .args(["--key"])
        .arg(&key_path)
        .args(["--out"])
        .arg(&signed_pkg)
        .output()
        .unwrap();
    assert!(
        sign.status.success(),
        "{}",
        String::from_utf8_lossy(&sign.stderr)
    );
    let inspected: Value = serde_json::from_slice(
        &Command::new(bin)
            .args(["plugin", "inspect"])
            .arg(&signed_pkg)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(
        inspected["publisher_fingerprint"].as_str(),
        Some(fp.as_str())
    );

    // debug replay --target core with real body
    let frames_path = dir.path().join("frames.jsonl");
    let frame_line = serde_json::json!({
        "ts": 1766400000,
        "dir": "in",
        "v": 1,
        "t": "req",
        "id": "r-replay-1",
        "frame": {
            "v": 1,
            "t": "req",
            "id": "r-replay-1",
            "body": {
                "jsonrpc": "2.0",
                "id": 1,
                "method": "tools/call",
                "params": {
                    "name": "hello__greet",
                    "arguments": { "name": "Replay" }
                }
            }
        }
    });
    std::fs::write(&frames_path, format!("{frame_line}\n")).unwrap();

    let replay = Command::new(bin)
        .args(["debug", "replay"])
        .arg(&frames_path)
        .args(["--target", "core", "--plugin"])
        .arg(&signed_pkg)
        .output()
        .unwrap();
    assert!(
        replay.status.success(),
        "{}",
        String::from_utf8_lossy(&replay.stderr)
    );
    let replay_stdout = String::from_utf8_lossy(&replay.stdout);
    assert!(
        replay_stdout.contains("hello, Replay!"),
        "got: {replay_stdout}"
    );

    // debug replay gracefully skips redacted (hashed) bodies
    let redacted_path = dir.path().join("redacted.jsonl");
    let redacted_line = serde_json::json!({
        "ts": 1766400001,
        "dir": "in",
        "v": 1,
        "t": "req",
        "id": "r-redacted",
        "frame": {
            "v": 1,
            "t": "req",
            "id": "r-redacted",
            "body": { "sha256": "deadbeef", "bytes": 42 }
        }
    });
    std::fs::write(&redacted_path, format!("{redacted_line}\n")).unwrap();

    let redacted = Command::new(bin)
        .args(["debug", "replay"])
        .arg(&redacted_path)
        .args(["--target", "core"])
        .output()
        .unwrap();
    assert!(redacted.status.success());
    let redacted_stderr = String::from_utf8_lossy(&redacted.stderr);
    assert!(
        redacted_stderr.contains("--record-bodies"),
        "expected guidance in stderr, got: {redacted_stderr}"
    );
}
