use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;

use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use yadori_proto::Frame;

use crate::{CoreError, now_unix_secs};

pub struct FrameRecorder {
    file: Mutex<File>,
    record_bodies: bool,
}

impl FrameRecorder {
    pub fn open(path: &Path, record_bodies: bool) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file: Mutex::new(file),
            record_bodies,
        })
    }

    pub fn record(&self, dir: &str, frame: &Frame) {
        let Ok(mut value) = serde_json::to_value(frame) else {
            return;
        };
        if !self.record_bodies {
            redact_frame_bodies(&mut value);
        }
        let line = json!({
            "ts": now_unix_secs(),
            "dir": dir,
            "v": frame.v,
            "t": frame.frame_type(),
            "id": frame.request_id(),
            "frame": value,
        });
        if let Ok(encoded) = serde_json::to_string(&line) {
            let mut guard = self.file.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(guard, "{encoded}");
            let _ = guard.flush();
        }
    }
}

fn redact_frame_bodies(value: &mut Value) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    if let Some(body) = obj.get_mut("body") {
        let bytes = serde_json::to_vec(body).unwrap_or_default();
        let digest = hex::encode(Sha256::digest(&bytes));
        *body = json!({ "sha256": digest, "bytes": bytes.len() });
    }
    if obj.contains_key("grant") {
        obj.insert("grant".into(), Value::String("[redacted]".into()));
    }
}
