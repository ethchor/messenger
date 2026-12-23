//! Key packages over HTTP, with real ones: they expire, and an expired one
//! would make whoever got it fail to start a chat or a call.

mod common;

use std::time::Duration;

use common::{key, start, Server};
use ed25519_dalek::SigningKey;
use messenger_protocol::{
    api::{DeviceKeyPackages, DeviceList, KeyPackageResponse, UploadKeyPackagesRequest},
    b64,
    v1::MemberIdentity,
};
use openmls::prelude::{
    BasicCredential, Capabilities, Ciphersuite, CredentialType, CredentialWithKey, ExtensionType, KeyPackage, Lifetime,
};
use openmls_basic_credential::SignatureKeyPair;
use openmls_traits::types::SignatureScheme;
use prost::Message;
use reqwest::{Method, StatusCode};
use tls_codec::Serialize;

const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_256_XWING_CHACHA20POLY1305_SHA256_Ed25519;

/// A key package of `username`'s first device, good for `lasts`.
fn key_package(account: &[u8], username: &str, key: &SigningKey, lasts: Duration, last_resort: bool) -> Vec<u8> {
    let public = key.verifying_key().to_bytes().to_vec();
    let signer = SignatureKeyPair::from_raw(SignatureScheme::ED25519, key.to_bytes().to_vec(), public.clone());
    let identity = MemberIdentity { account_id: account.into(), username: username.into(), ..Default::default() };
    let credential = CredentialWithKey {
        credential: BasicCredential::new(identity.encode_to_vec()).into(),
        signature_key: public.into(),
    };
    let mut builder = KeyPackage::builder()
        .leaf_node_capabilities(Capabilities::new(
            None,
            Some(&[CIPHERSUITE]),
            Some(&[ExtensionType::LastResort]),
            None,
            Some(&[CredentialType::Basic]),
        ))
        .key_package_lifetime(Lifetime::new(lasts.as_secs()));
    if last_resort {
        builder = builder.mark_as_last_resort();
    }
    let provider = openmls_libcrux_crypto::Provider::default();
    let made = builder.build(CIPHERSUITE, &provider, &signer, credential).unwrap();
    made.key_package().tls_serialize_detached().unwrap()
}

/// What each of the three ways to claim alice's key package gives.
async fn claim_every_way(server: &Server) -> Vec<Option<Vec<u8>>> {
    let list = server.http.get(format!("{}/v1/directory/alice/devices", server.url)).send().await.unwrap();
    let device = b64::encode(&list.json::<DeviceList>().await.unwrap().devices[0].device_id);
    let mut got = Vec::new();
    for path in ["key-package".to_string(), "device-key-packages".into(), format!("devices/{device}/key-package")] {
        let url = format!("{}/v1/directory/alice/{path}", server.url);
        let response = server.http.post(url).send().await.unwrap();
        if response.status() == StatusCode::NOT_FOUND {
            assert!(response.text().await.unwrap().contains("no_key_packages"));
            got.push(None);
        } else if path == "device-key-packages" {
            let mut devices = response.json::<DeviceKeyPackages>().await.unwrap().devices;
            assert_eq!(devices.len(), 1);
            got.push(devices.pop().map(|d| d.key_package));
        } else {
            got.push(Some(response.json::<KeyPackageResponse>().await.unwrap().key_package));
        }
    }
    got
}

#[tokio::test]
async fn an_expired_key_package_is_never_handed_out() {
    let server = start().await;
    let key = key();
    let account = server.register("alice", &key).await;
    let upload = async |key_packages: Vec<Vec<u8>>, last_resort: Option<Vec<u8>>| {
        let body = serde_json::to_string(&UploadKeyPackagesRequest { key_packages, last_resort }).unwrap();
        let response = server.signed(Method::POST, "/v1/key-packages", &account, &key, None, Some(body)).await;
        assert_eq!(response.status(), StatusCode::OK, "{}", response.text().await.unwrap());
    };
    let make = |lasts, last_resort| key_package(&account, "alice", &key, lasts, last_resort);
    let (soon, long) = (Duration::from_secs(2), Duration::from_secs(3600));

    // Her one-time ones expire; her last-resort one is still good.
    let last_resort = make(long, true);
    upload((0..3).map(|_| make(soon, false)).collect(), Some(last_resort.clone())).await;
    tokio::time::sleep(soon).await;
    assert_eq!(claim_every_way(&server).await, vec![Some(last_resort.clone()); 3]);

    // New ones go out before it.
    let fresh = make(long, false);
    upload(vec![fresh.clone()], None).await;
    assert_eq!(claim_every_way(&server).await, vec![Some(fresh), Some(last_resort.clone()), Some(last_resort)]);

    // Once that one has expired too, there's nothing to give, and it says so.
    upload(Vec::new(), Some(make(soon, true))).await;
    tokio::time::sleep(soon).await;
    assert_eq!(claim_every_way(&server).await, vec![None; 3]);
}
