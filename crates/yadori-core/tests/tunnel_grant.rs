use std::sync::{Arc, Mutex};

use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use yadori_core::{
    ApprovalRequest, ConsentRequest, CoreConfig, CoreEvent, Platform, UserNotification, YadoriCore,
    now_unix_secs,
};
use yadori_package::VerificationMode;
use yadori_proto::{GrantClaims, sign_grant_jws};
use zeroize::Zeroizing;

struct DummyPlatform {
    signing_key: SigningKey,
    consents: Mutex<Vec<ConsentRequest>>,
}

impl DummyPlatform {
    fn new(seed: u8) -> Self {
        Self {
            signing_key: SigningKey::from_bytes((&[seed; 32]).into()).unwrap(),
            consents: Mutex::new(Vec::new()),
        }
    }
}

impl Platform for DummyPlatform {
    fn device_public_key(&self) -> Vec<u8> {
        self.signing_key
            .verifying_key()
            .to_sec1_point(false)
            .as_bytes()
            .to_vec()
    }

    fn sign(&self, data: &[u8]) -> Result<Vec<u8>, String> {
        let sig: Signature = self.signing_key.sign(data);
        Ok(sig.to_bytes().to_vec())
    }

    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, String> {
        Ok(plaintext.to_vec())
    }

    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Ok(Zeroizing::new(sealed.to_vec()))
    }

    fn notify(&self, _n: UserNotification) -> Result<(), String> {
        Ok(())
    }

    fn request_approval(&self, _req: ApprovalRequest) {}

    fn request_consent(&self, req: ConsentRequest) {
        self.consents.lock().unwrap().push(req);
    }

    fn on_event(&self, _ev: CoreEvent) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_forwarded_grant_rejects_forged_expired_mismatched_and_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let platform = Arc::new(DummyPlatform::new(0x55));
    let other_sk = SigningKey::from_bytes((&[0x66u8; 32]).into()).unwrap();
    let core = YadoriCore::new(
        CoreConfig {
            data_dir: dir.path().to_path_buf(),
            verification_mode: VerificationMode::AllowUnsignedDev,
            ..Default::default()
        },
        platform.clone(),
    )
    .unwrap();
    core.start().await.unwrap();
    core.set_device_meta("dev_test1".into(), "https://relay.example.test".into())
        .unwrap();
    core.upsert_profile("prof_work", "work", "Work").unwrap();

    let grant = core
        .create_grant(
            "https://chatgpt.com/oauth/client.json",
            Some("ChatGPT".into()),
            "prof_work",
            vec!["tools:read".into()],
            3600,
        )
        .unwrap();

    let now = now_unix_secs();
    let valid_claims = GrantClaims {
        iss: "dev_test1".into(),
        gid: grant.id.clone(),
        cid: grant.client_id.clone(),
        prof: "work".into(),
        scp: grant.scopes.clone(),
        iat: now - 10,
        exp: now + 3600,
    };
    let valid_jws = sign_grant_jws(&valid_claims, |d| platform.sign(d)).unwrap();

    // Valid grant passes
    assert!(
        core.verify_forwarded_grant(&valid_jws, &grant.client_id, Some("work"), "req-ok")
            .is_ok()
    );

    // Forged signature (signed with wrong key) fails
    let forged = sign_grant_jws(&valid_claims, |d| {
        let s: Signature = other_sk.sign(d);
        Ok(s.to_bytes().to_vec())
    })
    .unwrap();
    assert!(
        core.verify_forwarded_grant(&forged, &grant.client_id, Some("work"), "req-forged")
            .is_err()
    );

    // Expired grant fails
    let expired_claims = GrantClaims {
        iat: now - 120,
        exp: now - 10,
        ..valid_claims.clone()
    };
    let expired = sign_grant_jws(&expired_claims, |d| platform.sign(d)).unwrap();
    assert!(
        core.verify_forwarded_grant(&expired, &grant.client_id, Some("work"), "req-exp")
            .is_err()
    );

    // Client ID mismatch fails
    assert!(
        core.verify_forwarded_grant(
            &valid_jws,
            "https://other.example.com/c.json",
            Some("work"),
            "req-cid"
        )
        .is_err()
    );

    // Profile mismatch fails
    assert!(
        core.verify_forwarded_grant(&valid_jws, &grant.client_id, Some("default"), "req-prof")
            .is_err()
    );

    // Unknown grant ID fails
    let unknown_claims = GrantClaims {
        gid: "g_unknown".into(),
        ..valid_claims.clone()
    };
    let unknown = sign_grant_jws(&unknown_claims, |d| platform.sign(d)).unwrap();
    assert!(
        core.verify_forwarded_grant(&unknown, &grant.client_id, Some("work"), "req-unk")
            .is_err()
    );

    // Locally revoked grant MUST fail even if relay skips revocation checks
    core.revoke_grant(&grant.id).unwrap();
    assert!(
        core.verify_forwarded_grant(&valid_jws, &grant.client_id, Some("work"), "req-revoked")
            .is_err()
    );
}
