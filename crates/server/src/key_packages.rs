//! Checks uploaded MLS key packages before storing them, so a key package
//! handed out for an account is valid, uses our ciphersuite and is bound to
//! that account's registered identity key.

use messenger_protocol::{v1::MemberIdentity, CIPHERSUITE_ID};
use openmls::prelude::{BasicCredential, KeyPackageIn, ProtocolVersion};
use openmls_traits::types::Ciphersuite;
use prost::Message;
use rusqlite::Connection;
use tls_codec::DeserializeBytes;

use crate::{
    db::{self, Account},
    AppState,
};

#[derive(Debug, thiserror::Error)]
pub enum KeyPackageError {
    #[error("not a TLS-encoded key package")]
    Encoding,
    #[error("signature or structure check failed: {0}")]
    Invalid(String),
    #[error("ciphersuite must be 0x{CIPHERSUITE_ID:04X} (X-Wing)")]
    Ciphersuite,
    #[error("leaf signature key is not the account's identity key")]
    WrongKey,
    #[error("credential does not name this account")]
    WrongIdentity,
    #[error("last-resort flag does not match the upload slot")]
    LastResortMismatch,
}

/// Checks a key package `account`'s device with `device_key` uploaded.
pub fn validate(
    crypto: &openmls_libcrux_crypto::CryptoProvider,
    account: &Account,
    device_key: &[u8],
    data: &[u8],
    expect_last_resort: bool,
) -> Result<(), KeyPackageError> {
    let (key_package_in, rest) = KeyPackageIn::tls_deserialize_bytes(data).map_err(|_| KeyPackageError::Encoding)?;
    if !rest.is_empty() {
        return Err(KeyPackageError::Encoding);
    }
    let key_package =
        key_package_in.validate(crypto, ProtocolVersion::Mls10).map_err(|e| KeyPackageError::Invalid(e.to_string()))?;
    if key_package.ciphersuite() != Ciphersuite::MLS_256_XWING_CHACHA20POLY1305_SHA256_Ed25519 {
        return Err(KeyPackageError::Ciphersuite);
    }
    let leaf = key_package.leaf_node();
    if leaf.signature_key().as_slice() != device_key {
        return Err(KeyPackageError::WrongKey);
    }
    let credential =
        BasicCredential::try_from(leaf.credential().clone()).map_err(|_| KeyPackageError::WrongIdentity)?;
    let identity = MemberIdentity::decode(credential.identity()).map_err(|_| KeyPackageError::WrongIdentity)?;
    if identity.account_id != account.account_id || identity.username != account.username {
        return Err(KeyPackageError::WrongIdentity);
    }
    if key_package.last_resort() != expect_last_resort {
        return Err(KeyPackageError::LastResortMismatch);
    }
    Ok(())
}

/// Takes a key package to add the device with (used up, unless it's the
/// last-resort one).
pub fn claim(conn: &mut Connection, state: &AppState, device_id: &[u8]) -> rusqlite::Result<Option<Vec<u8>>> {
    let one_time = state.limits.one_time_key_package(device_id);
    // They were checked when they came in; what's left to go wrong is that
    // they have expired since.
    db::claim_key_package(conn, device_id, one_time, |data| {
        KeyPackageIn::tls_deserialize_exact_bytes(data)
            .is_ok_and(|key_package| key_package.validate(&state.crypto, ProtocolVersion::Mls10).is_ok())
    })
}
