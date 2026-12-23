use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Signer as _;
use p256::ecdsa::{Signature, SigningKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use yadori_proto::{
    DeviceJwtClaims, EcPublicJwk, Frame, MAX_FRAME_BYTES, PING_FRAME_TEXT, PONG_FRAME_TEXT,
    ProtoError, ec_jwk_to_sec1, encode_frame, generate_ts_types, normalize_es256_signature,
    parse_frame, sec1_to_ec_jwk, sign_device_jwt, sign_grant_jws, verify_device_jwt,
    verify_grant_jws,
};

#[derive(Deserialize)]
struct ValidFixture {
    name: String,
    #[serde(default)]
    ignore_extra_keys: bool,
    json: Value,
}

#[derive(Deserialize)]
struct InvalidFixture {
    name: String,
    raw: String,
}

#[derive(Serialize, Deserialize)]
struct PrivateEcJwk {
    kty: String,
    crv: String,
    x: String,
    y: String,
    d: String,
}

#[derive(Serialize, Deserialize)]
struct JwsFixture {
    public_jwk: EcPublicJwk,
    private_jwk: PrivateEcJwk,
    public_sec1_hex: String,
    now: i64,
    expected_aud: String,
    expected_iss: String,
    grant_claims: yadori_proto::GrantClaims,
    rust_signed_grant_jws: String,
    device_jwt_claims: DeviceJwtClaims,
    rust_signed_device_jwt: String,
    #[serde(default)]
    ts_signed_grant_jws: Option<String>,
}

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn test_signing_key() -> SigningKey {
    // Fixed deterministic test-only scalar (NOT for production use).
    let raw: [u8; 32] = [
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
        0x01, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x80, 0x90, 0xa0, 0xb0, 0xc0, 0xd0, 0xe0,
        0xf0, 0x07,
    ];
    SigningKey::from_bytes((&raw).into()).unwrap()
}

#[test]
fn ping_pong_exact_auto_response_text() {
    assert_eq!(encode_frame(&Frame::ping(None)).unwrap(), PING_FRAME_TEXT);
    assert_eq!(encode_frame(&Frame::pong(None)).unwrap(), PONG_FRAME_TEXT);
}

#[test]
fn valid_frame_fixtures_roundtrip() {
    let raw = std::fs::read_to_string(manifest_dir().join("fixtures/frames.json")).unwrap();
    let fixtures: Vec<ValidFixture> = serde_json::from_str(&raw).unwrap();
    assert!(fixtures.len() >= 14);
    for fx in fixtures {
        let json_str = serde_json::to_string(&fx.json).unwrap();
        let parsed = parse_frame(&json_str)
            .unwrap_or_else(|e| panic!("fixture '{}' failed to parse: {e}", fx.name));
        let reencoded = encode_frame(&parsed).unwrap();
        let reparsed: Value = serde_json::from_str(&reencoded).unwrap();
        if fx.ignore_extra_keys {
            assert_eq!(reparsed["v"], fx.json["v"], "fixture '{}'", fx.name);
            assert_eq!(reparsed["t"], fx.json["t"], "fixture '{}'", fx.name);
            assert!(
                reparsed.get("future_field").is_none(),
                "fixture '{}' should ignore unknown field",
                fx.name
            );
        } else {
            assert_eq!(reparsed, fx.json, "fixture '{}' mismatch", fx.name);
        }
    }
}

#[test]
fn invalid_frame_fixtures_and_oversize_rejected() {
    let raw = std::fs::read_to_string(manifest_dir().join("fixtures/invalid_frames.json")).unwrap();
    let fixtures: Vec<InvalidFixture> = serde_json::from_str(&raw).unwrap();
    for fx in fixtures {
        let res = parse_frame(&fx.raw);
        assert!(
            res.is_err(),
            "invalid fixture '{}' unexpectedly parsed: {:?}",
            fx.name,
            res
        );
    }
    let big = format!(
        r#"{{"v":1,"t":"cancel","id":"x","reason":"{}"}}"#,
        "a".repeat(MAX_FRAME_BYTES)
    );
    assert!(matches!(
        parse_frame(&big),
        Err(ProtoError::FrameTooLarge { .. })
    ));
    let too_big_frame = Frame::new(yadori_proto::FrameBody::Cancel {
        id: "x".into(),
        reason: "b".repeat(MAX_FRAME_BYTES),
    });
    assert!(matches!(
        encode_frame(&too_big_frame),
        Err(ProtoError::FrameTooLarge { .. })
    ));
}

#[test]
fn der_and_raw_es256_signatures_normalize_identically() {
    let sk = test_signing_key();
    let sig: Signature = sk.sign(b"yadori-test-msg");
    let raw = sig.to_bytes();
    let der = sig.to_der();
    assert_eq!(normalize_es256_signature(&raw).unwrap(), raw.as_slice());
    assert_eq!(
        normalize_es256_signature(der.as_bytes()).unwrap(),
        raw.as_slice()
    );
}

#[test]
fn jwk_roundtrip_and_invalid_rejected() {
    let sk = test_signing_key();
    let sec1 = sk.verifying_key().to_sec1_point(false).as_bytes().to_vec();
    let jwk = sec1_to_ec_jwk(&sec1).unwrap();
    assert_eq!(jwk.kty, "EC");
    assert_eq!(jwk.crv, "P-256");
    let back = ec_jwk_to_sec1(&jwk).unwrap();
    assert_eq!(back, sec1);

    let bad = EcPublicJwk {
        kty: "OKP".into(),
        crv: "Ed25519".into(),
        x: jwk.x,
        y: jwk.y,
    };
    assert!(ec_jwk_to_sec1(&bad).is_err());
}

#[test]
fn jws_fixture_and_security_checks() {
    let sk = test_signing_key();
    let sec1 = sk.verifying_key().to_sec1_point(false).as_bytes().to_vec();
    let jwk = sec1_to_ec_jwk(&sec1).unwrap();
    let d_bytes = sk.to_bytes();
    let private_jwk = PrivateEcJwk {
        kty: "EC".into(),
        crv: "P-256".into(),
        x: jwk.x.clone(),
        y: jwk.y.clone(),
        d: URL_SAFE_NO_PAD.encode(d_bytes),
    };

    let fixture_path = manifest_dir().join("fixtures/jws.json");
    let update = std::env::var("UPDATE_FIXTURES").as_deref() == Ok("1");
    if update {
        let now = 1_798_000_000;
        let expected_aud = "https://relay.example.test".to_string();
        let expected_iss = "dev_contract01".to_string();
        let grant_claims = yadori_proto::GrantClaims {
            iss: expected_iss.clone(),
            gid: "g_01JCONTRACT00000000000000".into(),
            cid: "https://chatgpt.com/oauth/client.json".into(),
            prof: "university".into(),
            scp: vec!["tools:read".into(), "tools:write".into()],
            iat: now - 10,
            exp: now + 86_400,
        };
        let device_jwt_claims = DeviceJwtClaims {
            sub: expected_iss.clone(),
            aud: expected_aud.clone(),
            iat: now - 5,
            exp: now + 55,
            jti: "jti_contract01".into(),
        };
        // Also verify DER signer callback path works cleanly
        let rust_signed_grant_jws = sign_grant_jws(&grant_claims, |msg| {
            let s: Signature = sk.sign(msg);
            Ok(s.to_der().as_bytes().to_vec())
        })
        .unwrap();
        let rust_signed_device_jwt = sign_device_jwt(&device_jwt_claims, |msg| {
            let s: Signature = sk.sign(msg);
            Ok(s.to_bytes().to_vec())
        })
        .unwrap();
        let fx = JwsFixture {
            public_jwk: jwk,
            private_jwk,
            public_sec1_hex: hex::encode(&sec1),
            now,
            expected_aud,
            expected_iss,
            grant_claims,
            rust_signed_grant_jws,
            device_jwt_claims,
            rust_signed_device_jwt,
            ts_signed_grant_jws: None,
        };
        std::fs::write(
            &fixture_path,
            serde_json::to_string_pretty(&fx).unwrap() + "\n",
        )
        .unwrap();
    }

    let fx: JwsFixture =
        serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap()).unwrap();
    let fx_sec1 = ec_jwk_to_sec1(&fx.public_jwk).unwrap();
    assert_eq!(hex::encode(&fx_sec1), fx.public_sec1_hex);

    let verified_grant = verify_grant_jws(
        &fx.rust_signed_grant_jws,
        &fx_sec1,
        &fx.expected_iss,
        fx.now,
    )
    .unwrap();
    assert_eq!(verified_grant, fx.grant_claims);

    let verified_dev = verify_device_jwt(
        &fx.rust_signed_device_jwt,
        &fx_sec1,
        &fx.expected_aud,
        fx.now,
    )
    .unwrap();
    assert_eq!(verified_dev, fx.device_jwt_claims);

    // Bidirectional TS -> Rust verification (populated in Wave 2)
    if let Some(ref ts_jws) = fx.ts_signed_grant_jws {
        let verified_ts = verify_grant_jws(ts_jws, &fx_sec1, &fx.expected_iss, fx.now).unwrap();
        assert_eq!(verified_ts, fx.grant_claims);
    }

    // Wrong issuer / audience
    assert!(verify_grant_jws(&fx.rust_signed_grant_jws, &fx_sec1, "dev_other", fx.now).is_err());
    assert!(
        verify_device_jwt(
            &fx.rust_signed_device_jwt,
            &fx_sec1,
            "https://other.test",
            fx.now
        )
        .is_err()
    );

    // Expired
    assert!(matches!(
        verify_grant_jws(
            &fx.rust_signed_grant_jws,
            &fx_sec1,
            &fx.expected_iss,
            fx.grant_claims.exp
        ),
        Err(ProtoError::Expired)
    ));
    assert!(matches!(
        verify_device_jwt(
            &fx.rust_signed_device_jwt,
            &fx_sec1,
            &fx.expected_aud,
            fx.device_jwt_claims.exp
        ),
        Err(ProtoError::Expired)
    ));

    // Tampered payload
    let mut parts: Vec<&str> = fx.rust_signed_grant_jws.split('.').collect();
    let tampered_payload = URL_SAFE_NO_PAD.encode(b"{}");
    parts[1] = &tampered_payload;
    assert!(verify_grant_jws(&parts.join("."), &fx_sec1, &fx.expected_iss, fx.now).is_err());

    // alg: none attack
    let none_hdr = URL_SAFE_NO_PAD.encode(br#"{"alg":"none"}"#);
    let none_jws = format!(
        "{none_hdr}.{}.",
        fx.rust_signed_grant_jws.split('.').nth(1).unwrap()
    );
    assert!(verify_grant_jws(&none_jws, &fx_sec1, &fx.expected_iss, fx.now).is_err());

    // Wrong key
    let other_sk = SigningKey::from_bytes((&[0x42u8; 32]).into()).unwrap();
    let other_sec1 = other_sk
        .verifying_key()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec();
    assert!(
        verify_grant_jws(
            &fx.rust_signed_grant_jws,
            &other_sec1,
            &fx.expected_iss,
            fx.now
        )
        .is_err()
    );
}

#[test]
fn generated_ts_types_match_repo_file() {
    let ts_path = manifest_dir().join("../../relay/src/proto/generated.ts");
    let expected = generate_ts_types();
    if std::env::var("UPDATE_FIXTURES").as_deref() == Ok("1") {
        std::fs::create_dir_all(ts_path.parent().unwrap()).unwrap();
        std::fs::write(&ts_path, &expected).unwrap();
    }
    let actual = std::fs::read_to_string(&ts_path).expect(
        "relay/src/proto/generated.ts missing; run UPDATE_FIXTURES=1 cargo test -p yadori-proto",
    );
    assert_eq!(
        actual, expected,
        "relay/src/proto/generated.ts is out of date"
    );
}
