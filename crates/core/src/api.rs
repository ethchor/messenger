//! Blocking HTTP client for the mailbox server.

use std::{
    path::Path,
    sync::{PoisonError, RwLock},
    time::Duration,
};

use messenger_protocol::{
    api::{
        error_code, header, BackupResponse, CallJoined, CallStatus, ConflictResponse, DeviceKeyPackages, DeviceList,
        DirectoryEntry, Empty, ErrorBody, FetchRequest, FetchResponse, InviteResponse, KeyPackageCount,
        KeyPackageResponse, LinkBundle, NewBlobRequest, NewBlobResponse, NewCallResponse, NewRecoveryKeyRequest,
        PostMessage, PostResponse, PushInfo, PushRegistered, PushRegistration, PutBackupRequest, RecoverRequest,
        RegisterDeviceRequest, RegisterRequest, RegisterResponse, ServerInfo, StoredBackup, UploadKeyPackagesRequest,
    },
    auth::request_payload,
    b64,
};
use serde::{de::DeserializeOwned, Serialize};

use crate::{Error, Result};

/// Largest response body accepted (a full fetch page plus base64 overhead).
const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;
const FETCH: &str = "/v1/fetch";
/// Long enough for a long-poll (the server holds it up to 30 s) plus slow
/// networks.
const LONG_POLL: Duration = Duration::from_secs(75);

pub enum PostResult {
    Accepted(u64),
    /// The mailbox has a commit we haven't processed (409): the latest one's
    /// number.
    Conflict(Option<u64>),
}

/// Signs requests with the device key.
pub struct RequestSigner<'a> {
    pub account_id: &'a [u8],
    /// The device signing, named in a header; empty when the account key
    /// signs (the first device, or a new device registering itself).
    pub device_id: &'a [u8],
    pub sign: &'a dyn Fn(&[u8]) -> Result<Vec<u8>>,
}

pub struct Api {
    /// Replaced when the device changes networks, and after a request that
    /// didn't get through. The number says which one it is.
    agent: RwLock<(u64, ureq::Agent)>,
    /// For files: the same, but with time for big uploads and downloads.
    files: ureq::Agent,
    base: String,
}

fn new_agent() -> ureq::Agent {
    // Timeouts per step rather than one for the whole call: with a timeout
    // covering name lookup, ureq does every lookup on a thread of its own,
    // which the apps' higher-priority threads then wait on (Xcode flags it as
    // a hang risk). The system resolver has its own timeouts.
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_send_request(Some(Duration::from_secs(30)))
        .timeout_send_body(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        // People do things more than 15 s apart (ureq's own limit), and
        // connecting anew takes about as long as the request itself.
        .max_idle_age(Duration::from_secs(60))
        // A sync, a message and what a call needs, all at once.
        .max_idle_connections_per_host(6)
        .proxy(None)
        .user_agent(concat!("messenger-core/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

impl Api {
    pub fn new(base_url: &str) -> Self {
        let files = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_send_request(Some(Duration::from_secs(30)))
            .timeout_send_body(Some(Duration::from_secs(30 * 60)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(30 * 60)))
            .proxy(None)
            .user_agent(concat!("messenger-core/", env!("CARGO_PKG_VERSION")))
            .build();
        let base = base_url.trim_end_matches('/').to_string();
        Self { agent: RwLock::new((0, new_agent())), files: files.into(), base }
    }

    /// Starts over with new connections. Those kept open were over the
    /// network the device was on before, and would only time out.
    pub fn forget_connections(&self) {
        let mut agent = self.agent.write().unwrap_or_else(PoisonError::into_inner);
        *agent = (agent.0 + 1, new_agent());
    }

    /// The same after a request over agent `n` that didn't get through: while
    /// a phone sleeps all its connections die, and each would fail a request
    /// of its own. Not if there's another agent by now.
    fn forget_agent(&self, n: u64) {
        let mut agent = self.agent.write().unwrap_or_else(PoisonError::into_inner);
        if agent.0 == n {
            *agent = (n + 1, new_agent());
        }
    }

    fn agent(&self) -> (u64, ureq::Agent) {
        self.agent.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// Sends a request and returns the status and raw body.
    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        headers: &[(&str, String)],
    ) -> Result<(u16, Vec<u8>)> {
        let url = format!("{}{}", self.base, path);
        // Nothing else is worth waiting that long for: it's sooner sent again.
        let patience = Some(if path == FETCH { LONG_POLL } else { Duration::from_secs(30) });
        let (n, agent) = self.agent();
        let lost = |e: ureq::Error| {
            self.forget_agent(n);
            Error::Network(e.to_string())
        };
        let result = match method {
            "GET" => {
                let mut req = agent.get(&url).config().timeout_recv_response(patience).build();
                for (k, v) in headers {
                    req = req.header(*k, v);
                }
                req.call()
            }
            "DELETE" => {
                let mut req = agent.delete(&url).config().timeout_recv_response(patience).build();
                for (k, v) in headers {
                    req = req.header(*k, v);
                }
                req.call()
            }
            "PUT" => {
                let mut req = agent.put(&url).config().timeout_recv_response(patience).build();
                req = req.header("content-type", "application/json");
                for (k, v) in headers {
                    req = req.header(*k, v);
                }
                req.send(body.unwrap_or_default())
            }
            _ => {
                let mut req = agent.post(&url).config().timeout_recv_response(patience).build();
                req = req.header("content-type", "application/json");
                for (k, v) in headers {
                    req = req.header(*k, v);
                }
                req.send(body.unwrap_or_default())
            }
        };
        let mut response = result.map_err(lost)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().with_config().limit(MAX_RESPONSE_BYTES).read_to_vec().map_err(lost)?;
        Ok((status, bytes))
    }

    fn json<T: DeserializeOwned>(&self, method: &str, path: &str, body: Option<&impl Serialize>) -> Result<T> {
        let body = body.map(serde_json::to_vec).transpose()?;
        let (status, bytes) = self.request(method, path, body, &[])?;
        decode(status, &bytes)
    }

    fn signed<T: DeserializeOwned>(
        &self,
        method: &str,
        path: &str,
        body: Option<&impl Serialize>,
        signer: &RequestSigner<'_>,
    ) -> Result<T> {
        let body = body.map(serde_json::to_vec).transpose()?.unwrap_or_default();
        let timestamp_ms = crate::store::now_ms() as u64;
        let nonce = crate::keys::random_bytes::<16>()?;
        let payload = request_payload(method, path, signer.account_id, timestamp_ms, &nonce, &body);
        let signature = (signer.sign)(&payload)?;
        let mut headers = vec![
            (header::ACCOUNT, b64::encode(signer.account_id)),
            (header::TIMESTAMP, timestamp_ms.to_string()),
            (header::NONCE, b64::encode(nonce)),
            (header::SIGNATURE, b64::encode(signature)),
        ];
        if !signer.device_id.is_empty() {
            headers.push((header::DEVICE, b64::encode(signer.device_id)));
        }
        let (status, bytes) = self.request(method, path, Some(body), &headers)?;
        decode(status, &bytes)
    }

    pub fn register(&self, req: &RegisterRequest) -> Result<RegisterResponse> {
        self.json("POST", "/v1/accounts", Some(req)).map_err(|e| match e {
            Error::Server { code, .. } if code == error_code::USERNAME_TAKEN => Error::UsernameTaken,
            Error::Server { code, .. } if code == error_code::INVITE_REQUIRED => Error::InviteRequired,
            Error::Server { code, .. } if code == error_code::INVITE_INVALID => Error::InviteInvalid,
            e => e,
        })
    }

    pub fn server_info(&self) -> Result<ServerInfo> {
        match self.json::<ServerInfo>("GET", "/v1/server", None::<&()>) {
            // A server from before invitations lets anyone sign up.
            Err(Error::Server { status: 404, .. }) => Ok(ServerInfo::default()),
            result => result,
        }
    }

    pub fn new_invite(&self, signer: &RequestSigner<'_>) -> Result<InviteResponse> {
        self.signed("POST", "/v1/invites", None::<&()>, signer).map_err(|e| match e {
            Error::Server { code, message, .. } if code == error_code::QUOTA => Error::InvalidInput(message),
            e => e,
        })
    }

    pub fn recover(&self, req: &RecoverRequest) -> Result<RegisterResponse> {
        self.json("POST", "/v1/accounts/recover", Some(req)).map_err(|e| match e {
            Error::Server { status: 401, .. } => Error::BadRecoveryKey,
            e => e,
        })
    }

    pub fn directory(&self, username: &str) -> Result<DirectoryEntry> {
        self.json::<DirectoryEntry>("GET", &format!("/v1/directory/{username}"), None::<&()>).map_err(|e| match e {
            Error::Server { status: 404, .. } => Error::UserNotFound(username.to_string()),
            e => e,
        })
    }

    /// A key package for each of `username`'s devices.
    pub fn claim_device_key_packages(&self, username: &str) -> Result<DeviceKeyPackages> {
        self.json("POST", &format!("/v1/directory/{username}/device-key-packages"), None::<&()>).map_err(|e| match e {
            Error::Server { code, .. } if code == error_code::NO_KEY_PACKAGES => {
                Error::NoKeyPackages(username.to_string())
            }
            Error::Server { status: 404, code, .. } if code == error_code::NOT_FOUND => {
                Error::UserNotFound(username.to_string())
            }
            e => e,
        })
    }

    /// A key package for one of `username`'s devices.
    pub fn claim_device_key_package(&self, username: &str, device_id: &[u8]) -> Result<Vec<u8>> {
        let path = format!("/v1/directory/{username}/devices/{}/key-package", b64::encode(device_id));
        self.json::<KeyPackageResponse>("POST", &path, None::<&()>).map(|r| r.key_package).map_err(|e| match e {
            Error::Server { code, .. } if code == error_code::NO_KEY_PACKAGES => {
                Error::NoKeyPackages(username.to_string())
            }
            e => e,
        })
    }

    /// `username`'s devices, with the account key's certificates for them.
    pub fn directory_devices(&self, username: &str) -> Result<DeviceList> {
        self.json("GET", &format!("/v1/directory/{username}/devices"), None::<&()>)
    }

    pub fn devices(&self, signer: &RequestSigner<'_>) -> Result<DeviceList> {
        self.signed("GET", "/v1/devices", None::<&()>, signer)
    }

    /// Registers a linked device; signed by the account key.
    pub fn register_device(&self, req: &RegisterDeviceRequest, signer: &RequestSigner<'_>) -> Result<DeviceList> {
        self.signed("POST", "/v1/devices", Some(req), signer)
    }

    pub fn remove_device(&self, device_id: &[u8], signer: &RequestSigner<'_>) -> Result<DeviceList> {
        self.signed("DELETE", &format!("/v1/devices/{}", b64::encode(device_id)), None::<&()>, signer)
    }

    pub fn put_link(&self, link_id: &[u8], bundle: &LinkBundle, signer: &RequestSigner<'_>) -> Result<Empty> {
        self.signed("PUT", &format!("/v1/links/{}", b64::encode(link_id)), Some(bundle), signer)
    }

    /// The bundle left for this link, once; `None` until it's there.
    pub fn take_link(&self, link_id: &[u8]) -> Result<Option<LinkBundle>> {
        match self.json::<LinkBundle>("GET", &format!("/v1/links/{}", b64::encode(link_id)), None::<&()>) {
            Ok(bundle) => Ok(Some(bundle)),
            Err(Error::Server { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn claim_key_package(&self, username: &str) -> Result<Vec<u8>> {
        self.json::<KeyPackageResponse>("POST", &format!("/v1/directory/{username}/key-package"), None::<&()>)
            .map(|r| r.key_package)
            .map_err(|e| match e {
                Error::Server { code, .. } if code == error_code::NO_KEY_PACKAGES => {
                    Error::NoKeyPackages(username.to_string())
                }
                Error::Server { status: 404, .. } => Error::UserNotFound(username.to_string()),
                e => e,
            })
    }

    pub fn upload_key_packages(
        &self,
        req: &UploadKeyPackagesRequest,
        signer: &RequestSigner<'_>,
    ) -> Result<KeyPackageCount> {
        self.signed("POST", "/v1/key-packages", Some(req), signer)
    }

    pub fn key_package_count(&self, signer: &RequestSigner<'_>) -> Result<KeyPackageCount> {
        self.signed("GET", "/v1/key-packages/count", None::<&()>, signer)
    }

    pub fn delete_key_packages(&self, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<KeyPackageCount>("DELETE", "/v1/key-packages", None::<&()>, signer).map(|_| ())
    }

    pub fn delete_account(&self, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<Empty>("DELETE", "/v1/accounts/me", None::<&()>, signer).map(|_| ())
    }

    pub fn new_recovery_key(&self, req: &NewRecoveryKeyRequest, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<Empty>("POST", "/v1/accounts/me/recovery-key", Some(req), signer).map(|_| ())
    }

    /// Makes an uploaded file the account's chat backup.
    pub fn put_backup(&self, req: &PutBackupRequest, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<Empty>("PUT", "/v1/backup", Some(req), signer).map(|_| ())
    }

    /// The account's chat backup, if the server has one. An older server
    /// keeps none.
    pub fn backup(&self, signer: &RequestSigner<'_>) -> Result<Option<StoredBackup>> {
        match self.signed::<BackupResponse>("GET", "/v1/backup", None::<&()>, signer) {
            Ok(response) => Ok(response.backup),
            Err(Error::Server { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn delete_backup(&self, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<Empty>("DELETE", "/v1/backup", None::<&()>, signer).map(|_| ())
    }

    pub fn push_info(&self) -> Result<PushInfo> {
        self.json("GET", "/v1/push", None::<&()>)
    }

    pub fn register_push(&self, req: &PushRegistration, signer: &RequestSigner<'_>) -> Result<PushRegistered> {
        self.signed("PUT", "/v1/push", Some(req), signer)
    }

    pub fn delete_push(&self, signer: &RequestSigner<'_>) -> Result<()> {
        self.signed::<Empty>("DELETE", "/v1/push", None::<&()>, signer).map(|_| ())
    }

    pub fn post(&self, mailbox: &[u8], msg: &PostMessage) -> Result<PostResult> {
        let path = format!("/v1/mailboxes/{}/messages", b64::encode(mailbox));
        let (status, bytes) = self.request("POST", &path, Some(serde_json::to_vec(msg)?), &[])?;
        if status == 409 {
            let conflict: ConflictResponse = serde_json::from_slice(&bytes).map_err(|e| Error::Server {
                status,
                code: "bad_response".into(),
                message: e.to_string(),
            })?;
            log::debug!("post refused; latest commit is {:?}", conflict.latest_commit_seq);
            return Ok(PostResult::Conflict(conflict.latest_commit_seq));
        }
        decode::<PostResponse>(status, &bytes).map(|r| PostResult::Accepted(r.seq))
    }

    pub fn fetch(&self, req: &FetchRequest) -> Result<FetchResponse> {
        self.json("POST", FETCH, Some(req))
    }

    /// Opens a room for a call.
    pub fn new_call(&self, signer: &RequestSigner<'_>) -> Result<NewCallResponse> {
        self.signed("POST", "/v1/calls", None::<&()>, signer)
    }

    /// What to connect to a call's room with; `None` once the room has closed.
    pub fn join_call(&self, room: &[u8], ticket: &[u8]) -> Result<Option<CallJoined>> {
        let path = format!("/v1/calls/{}/join", b64::encode(room));
        let (status, bytes) =
            self.request("POST", &path, Some(Vec::new()), &[(header::CALL_TICKET, b64::encode(ticket))])?;
        match decode(status, &bytes) {
            Ok(joined) => Ok(Some(joined)),
            Err(Error::Server { status: 404, .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn call_status(&self, room: &[u8], ticket: &[u8]) -> Result<CallStatus> {
        let path = format!("/v1/calls/{}", b64::encode(room));
        let (status, bytes) = self.request("GET", &path, None, &[(header::CALL_TICKET, b64::encode(ticket))])?;
        decode(status, &bytes)
    }

    /// Room for one encrypted file of exactly `req.size` bytes.
    pub fn new_blob(&self, req: &NewBlobRequest, signer: &RequestSigner<'_>) -> Result<NewBlobResponse> {
        self.signed("POST", "/v1/blobs", Some(req), signer)
    }

    /// Uploads the `size`-byte encrypted file at `path` where `blob` says:
    /// straight to the bucket's link, then telling the server; or to the
    /// server itself.
    pub fn put_blob(&self, blob: &NewBlobResponse, path: &Path, size: u64) -> Result<()> {
        let id = b64::encode(&blob.id);
        let mut file = std::fs::File::open(path).map_err(|e| Error::Storage(format!("opening the upload: {e}")))?;
        let Some(target) = &blob.upload else {
            let url = format!("{}/v1/blobs/{id}", self.base);
            let (status, bytes) = self.put_file(&url, &[], &mut file, size)?;
            return decode::<Empty>(status, &bytes).map(|_| ());
        };
        let (status, bytes) = self.put_file(&target.url, &target.headers, &mut file, size)?;
        if !(200..300).contains(&status) {
            // Buckets answer in XML; keep it short.
            return Err(Error::Server {
                status,
                code: "storage".into(),
                message: String::from_utf8_lossy(&bytes).chars().take(200).collect(),
            });
        }
        let mut response = self
            .agent()
            .1
            .post(&format!("{}/v1/blobs/{id}/done", self.base))
            .send_empty()
            .map_err(|e| Error::Network(e.to_string()))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_vec()
            .map_err(|e| Error::Network(e.to_string()))?;
        decode::<Empty>(status, &bytes).map(|_| ())
    }

    fn put_file(
        &self,
        url: &str,
        headers: &[(String, String)],
        file: &mut std::fs::File,
        size: u64,
    ) -> Result<(u16, Vec<u8>)> {
        let mut request = self
            .files
            .put(url)
            .header("content-type", "application/octet-stream")
            .header("content-length", size.to_string());
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let mut response =
            request.send(ureq::SendBody::from_reader(file)).map_err(|e| Error::Network(e.to_string()))?;
        let status = response.status().as_u16();
        let bytes = response
            .body_mut()
            .with_config()
            .limit(64 * 1024)
            .read_to_vec()
            .map_err(|e| Error::Network(e.to_string()))?;
        Ok((status, bytes))
    }

    /// Downloads the encrypted file `id` into `path`, refusing more than `max`
    /// bytes. When the server keeps files in a bucket it redirects to a
    /// short-lived link there, which ureq follows.
    pub fn get_blob(&self, id: &[u8], path: &Path, max: u64) -> Result<()> {
        let url = format!("{}/v1/blobs/{}", self.base, b64::encode(id));
        let mut response = self.files.get(&url).call().map_err(|e| Error::Network(e.to_string()))?;
        let status = response.status().as_u16();
        if status != 200 {
            let bytes = response.body_mut().with_config().limit(64 * 1024).read_to_vec().unwrap_or_default();
            return decode::<Empty>(status, &bytes).map(|_| ());
        }
        let mut file = std::fs::File::create(path).map_err(|e| Error::Storage(format!("saving the download: {e}")))?;
        // One byte over, so the reader can see the end of a file of exactly `max`.
        let mut body = response.body_mut().with_config().limit(max.saturating_add(1)).reader();
        let copied = std::io::copy(&mut body, &mut file).map_err(|e| Error::Network(e.to_string()))?;
        if copied > max {
            return Err(Error::Server {
                status,
                code: "too_large".into(),
                message: "the file is bigger than it should be".into(),
            });
        }
        Ok(())
    }
}

fn decode<T: DeserializeOwned>(status: u16, bytes: &[u8]) -> Result<T> {
    if (200..300).contains(&status) {
        return serde_json::from_slice(bytes).map_err(|e| Error::Server {
            status,
            code: "bad_response".into(),
            message: e.to_string(),
        });
    }
    let body = serde_json::from_slice::<ErrorBody>(bytes);
    // Not the server's own words but those of what stands before it (a tunnel,
    // a proxy), which can't reach it just now: as good as no connection.
    if body.is_err() && matches!(status, 502..=504 | 520..=530) {
        return Err(Error::Network(format!("the server can't be reached ({status})")));
    }
    let body = body.unwrap_or_else(|_| ErrorBody {
        error: "http".into(),
        message: String::from_utf8_lossy(bytes).chars().take(200).collect(),
    });
    if body.error == error_code::RATE_LIMITED {
        return Err(Error::RateLimited);
    }
    Err(Error::Server { status, code: body.error, message: body.message })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::{Arc, Barrier},
    };

    use super::*;

    fn read_request(stream: &mut TcpStream) -> bool {
        let mut seen = Vec::new();
        let mut byte = [0; 1];
        while !seen.ends_with(b"\r\n\r\n") {
            match stream.read(&mut byte) {
                Ok(1) => seen.push(byte[0]),
                _ => return false,
            }
        }
        true
    }

    fn answer(stream: &mut TcpStream) {
        let body = r#"{"invite_only":true}"#;
        let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
    }

    /// A phone that slept comes back with several connections kept open, and
    /// all of them are dead. Only one request may fail of it.
    #[test]
    fn a_dead_connection_takes_the_others_with_it() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            // Both requests are there before either is answered, so there are two connections.
            let both = Arc::new(Barrier::new(2));
            for (n, stream) in listener.incoming().enumerate() {
                let (mut stream, both) = (stream.unwrap(), both.clone());
                std::thread::spawn(move || {
                    if n < 2 {
                        read_request(&mut stream);
                        both.wait();
                        answer(&mut stream);
                        // The next one on it is lost.
                        read_request(&mut stream);
                    } else {
                        while read_request(&mut stream) {
                            answer(&mut stream);
                        }
                    }
                });
            }
        });
        let api = Api::new(&url);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| api.server_info().unwrap());
            }
        });
        assert!(matches!(api.server_info(), Err(Error::Network(_))));
        assert!(api.server_info().unwrap().invite_only);
    }

    /// What stands before the server answers for it while it restarts.
    #[test]
    fn a_server_that_cant_be_reached_is_no_connection() {
        let page = b"<html>502 Bad Gateway</html>";
        for status in [502, 503, 504, 520, 522, 530] {
            assert!(matches!(decode::<Empty>(status, page), Err(Error::Network(_))), "{status}");
        }
        assert!(matches!(decode::<Empty>(500, page), Err(Error::Server { .. })));
        let ours = br#"{"error":"calls_unavailable","message":"no"}"#;
        assert!(matches!(decode::<Empty>(503, ours), Err(Error::Server { .. })));
    }
}
