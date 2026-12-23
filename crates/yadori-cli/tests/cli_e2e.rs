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
