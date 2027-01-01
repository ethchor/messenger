use std::{net::SocketAddr, path::PathBuf};

use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;

/// Mailbox server for the messenger. Stores only ciphertext, public keys and
/// random mailbox ids.
#[derive(Debug, Parser)]
#[command(version)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Address to listen on.
    #[arg(long, env = "MESSENGER_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// SQLite database file. Created if missing.
    #[arg(long, global = true, env = "MESSENGER_DB", default_value = "messenger-server.db")]
    db: PathBuf,
    /// Days to keep undelivered messages and uploaded files.
    #[arg(long, env = "MESSENGER_RETENTION_DAYS", default_value_t = 30)]
    retention_days: u32,
    /// Folder for uploaded files (encrypted photos, videos, voice notes and
    /// documents). Default: "blobs" next to the database.
    #[arg(long, env = "MESSENGER_BLOBS")]
    blobs: Option<PathBuf>,
    /// Keep files in an S3-compatible bucket (Cloudflare R2, Backblaze B2,
    /// MinIO, AWS S3) instead of the folder: the service's address without
    /// the bucket, e.g. https://<account id>.r2.cloudflarestorage.com.
    /// Phones then upload and download straight to and from the bucket.
    #[arg(long, env = "MESSENGER_S3_ENDPOINT", requires_all = ["s3_bucket", "s3_access_key", "s3_secret_key"])]
    s3_endpoint: Option<String>,
    /// The bucket's name.
    #[arg(long, env = "MESSENGER_S3_BUCKET")]
    s3_bucket: Option<String>,
    /// The bucket's region: "auto" for R2.
    #[arg(long, env = "MESSENGER_S3_REGION", default_value = "auto")]
    s3_region: String,
    /// Access key id of a token that may read, write and delete in the bucket.
    #[arg(long, env = "MESSENGER_S3_ACCESS_KEY")]
    s3_access_key: Option<String>,
    /// That token's secret.
    #[arg(long, env = "MESSENGER_S3_SECRET_KEY", hide_env_values = true)]
    s3_secret_key: Option<String>,
    /// Largest file people may send, in MB (at most 100).
    #[arg(long, env = "MESSENGER_MAX_FILE_MB", default_value_t = 100)]
    max_file_mb: u64,
    /// Most each account may upload in a day, in MB.
    #[arg(long, env = "MESSENGER_DAILY_UPLOAD_MB", default_value_t = 2048)]
    daily_upload_mb: u64,
    /// Contact for push services (Web Push / UnifiedPush): a mailto: or https: URL.
    #[arg(long, env = "MESSENGER_PUSH_CONTACT", default_value = "mailto:admin@localhost")]
    push_contact: String,
    /// Allow Web Push endpoints on private networks and plain http, for a
    /// push service (like ntfy) running on your LAN.
    #[arg(long, env = "MESSENGER_ALLOW_PRIVATE_PUSH")]
    allow_private_push: bool,
    /// APNs auth key (.p8 file) from your Apple developer account. Pushes to
    /// iPhones need it, plus --apns-key-id and --apns-team-id.
    #[arg(long, env = "MESSENGER_APNS_KEY", requires_all = ["apns_key_id", "apns_team_id"])]
    apns_key: Option<PathBuf>,
    /// The key's 10-character id.
    #[arg(long, env = "MESSENGER_APNS_KEY_ID")]
    apns_key_id: Option<String>,
    /// Your Apple developer team id.
    #[arg(long, env = "MESSENGER_APNS_TEAM_ID")]
    apns_team_id: Option<String>,
    /// The iPhone app's bundle id.
    #[arg(long, env = "MESSENGER_APNS_TOPIC", default_value = "com.qwantarc.messenger")]
    apns_topic: String,
    /// Don't limit how fast anyone can sign up, look people up or claim key
    /// packages. Only for testing the server under load.
    #[arg(long, env = "MESSENGER_NO_RATE_LIMITS")]
    no_rate_limits: bool,
    /// Who may sign up: "invite", with a code from someone already here or
    /// from `messenger-server invite`; or "open", anyone who finds the server.
    #[arg(long, env = "MESSENGER_SIGN_UP", value_enum, default_value_t = SignUp::Invite)]
    sign_up: SignUp,
    /// Turns on calls: the address of the LiveKit server apps connect to,
    /// like wss://livekit.example.com (docs/CALLS.md).
    #[arg(long, env = "MESSENGER_LIVEKIT_URL", requires_all = ["livekit_api_key", "livekit_api_secret"])]
    livekit_url: Option<String>,
    /// LiveKit's API key: LIVEKIT_API_KEY in the media machine's .env.
    #[arg(long, env = "MESSENGER_LIVEKIT_API_KEY")]
    livekit_api_key: Option<String>,
    /// That key's secret.
    #[arg(long, env = "MESSENGER_LIVEKIT_API_SECRET", hide_env_values = true)]
    livekit_api_secret: Option<String>,
    /// Who runs this server: a person's or a company's name. With it (and
    /// --contact and --hosting) the server has a privacy policy at /privacy,
    /// terms at /terms and a page to delete an account at /delete-account,
    /// and people accept the terms by signing up. Read them first: they speak
    /// in this name.
    #[arg(long, env = "MESSENGER_OPERATOR", requires_all = ["contact", "hosting"])]
    operator: Option<String>,
    /// The e-mail address those pages give.
    #[arg(long, env = "MESSENGER_CONTACT")]
    contact: Option<String>,
    /// Where the server and its files are, and which companies have a hand in
    /// it: a sentence or two for the privacy policy.
    #[arg(long, env = "MESSENGER_HOSTING")]
    hosting: Option<String>,
    /// A folder with the website to show at the front page (`site/build.mjs`
    /// makes it).
    #[arg(long, env = "MESSENGER_SITE")]
    site: Option<std::path::PathBuf>,
    /// The username that takes reports about people. The apps send a report
    /// to it as an encrypted message; without it they have no Report button.
    #[arg(long, env = "MESSENGER_REPORTS_TO")]
    reports_to: Option<String>,
    /// The newest Android app people can get, by its version code. Older ones say there's
    /// an update. Set it once people can really get it.
    #[arg(long, env = "MESSENGER_ANDROID_LATEST")]
    android_latest: Option<u32>,
    /// The oldest Android app that may still be used. Older ones show nothing but
    /// that they have to be updated.
    #[arg(long, env = "MESSENGER_ANDROID_OLDEST")]
    android_oldest: Option<u32>,
    /// The newest iPhone app people can get, by its build number. Older ones say there's
    /// an update. Set it once people can really get it.
    #[arg(long, env = "MESSENGER_IPHONE_LATEST")]
    iphone_latest: Option<u32>,
    /// The oldest iPhone app that may still be used. Older ones show nothing but
    /// that they have to be updated.
    #[arg(long, env = "MESSENGER_IPHONE_OLDEST")]
    iphone_oldest: Option<u32>,
    /// The newest Mac app people can get, by its build number. Older ones say there's
    /// an update. Set it once people can really get it.
    #[arg(long, env = "MESSENGER_MAC_LATEST")]
    mac_latest: Option<u32>,
    /// The oldest Mac app that may still be used. Older ones show nothing but
    /// that they have to be updated.
    #[arg(long, env = "MESSENGER_MAC_OLDEST")]
    mac_oldest: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum SignUp {
    Invite,
    Open,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Prints new invite codes for people to sign up with, then exits. Safe
    /// while the server runs; give it the server's --db. With Docker:
    /// docker compose -f infra/docker-compose.yml exec server messenger-server --db /data/server.db invite
    Invite {
        /// How many codes to make.
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Days each code works for.
        #[arg(long, default_value_t = 7)]
        days: u32,
    },
    /// Closes someone's account: when they break the terms, or ask for it and
    /// have neither a device nor the recovery key any more. Shows when it was
    /// made and last used; only with --yes is it deleted. Safe while the
    /// server runs.
    Remove {
        username: String,
        /// Delete it. It can't be brought back.
        #[arg(long)]
        yes: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();
    let args = Args::parse();
    match args.command {
        Some(Command::Invite { count, days }) => {
            for code in messenger_server::make_invites(&args.db, count, days)? {
                println!("{code}");
            }
            return Ok(());
        }
        Some(Command::Remove { username, yes }) => {
            println!("{}", messenger_server::remove_account(&args.db, &username, yes)?);
            return Ok(());
        }
        None => {}
    }
    let reports_to = match args.reports_to.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => Some(
            messenger_protocol::normalize_username(name.trim_start_matches('@'))
                .map_err(|e| anyhow::anyhow!("--reports-to: {e}"))?,
        ),
        None => None,
    };
    let apps = messenger_protocol::api::Apps {
        android: versions("android", args.android_latest, args.android_oldest)?,
        iphone: versions("iphone", args.iphone_latest, args.iphone_oldest)?,
        mac: versions("mac", args.mac_latest, args.mac_oldest)?,
    };
    let apns = match (args.apns_key, args.apns_key_id, args.apns_team_id) {
        (Some(path), Some(key_id), Some(team_id)) => Some(messenger_server::push::ApnsConfig {
            key_pem: std::fs::read_to_string(&path)
                .map_err(|e| anyhow::anyhow!("can't read the APNs key {}: {e}", path.display()))?,
            key_id,
            team_id,
            topic: args.apns_topic,
        }),
        _ => None,
    };
    let config = messenger_server::Config {
        db_path: args.db,
        retention: std::time::Duration::from_secs(u64::from(args.retention_days) * 24 * 3600),
        push: messenger_server::push::PushConfig {
            apns,
            contact: args.push_contact,
            allow_private_endpoints: args.allow_private_push,
            ..Default::default()
        },
        blobs: messenger_server::blobs::BlobConfig {
            dir: args.blobs,
            max_bytes: args.max_file_mb.saturating_mul(1024 * 1024),
            daily_quota_bytes: args.daily_upload_mb.saturating_mul(1024 * 1024),
            s3: match (args.s3_endpoint, args.s3_bucket, args.s3_access_key, args.s3_secret_key) {
                (Some(endpoint), Some(bucket), Some(access_key), Some(secret_key)) => {
                    Some(messenger_server::s3::S3Config {
                        endpoint,
                        bucket,
                        region: args.s3_region,
                        access_key,
                        secret_key,
                    })
                }
                _ => None,
            },
        },
        rate_limits: !args.no_rate_limits,
        invite_only: args.sign_up == SignUp::Invite,
        calls: match (args.livekit_url, args.livekit_api_key, args.livekit_api_secret) {
            (Some(url), Some(api_key), Some(api_secret)) => {
                Some(messenger_server::calls::CallsConfig { url, api_key, api_secret })
            }
            _ => None,
        },
        operator: match (args.operator, args.contact, args.hosting) {
            (Some(name), Some(contact), Some(hosting)) => {
                Some(messenger_server::pages::Operator { name, contact, hosting })
            }
            _ => None,
        },
        reports_to,
        apps,
    };
    let website = match &args.site {
        Some(dir) => messenger_server::pages::website(dir).context("the website (--site)")?,
        None => axum::Router::new(),
    };
    let listener = tokio::net::TcpListener::bind(args.listen).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    if config.invite_only {
        tracing::info!("signing up needs an invite code; `messenger-server invite` makes one");
    }
    messenger_server::serve_with(listener, config, website, shutdown_signal()).await
}

/// An app's versions. One that has to be updated needs something to update to,
/// or everyone would be shut out.
fn versions(
    app: &str,
    latest: Option<u32>,
    oldest: Option<u32>,
) -> anyhow::Result<messenger_protocol::api::AppVersions> {
    if let Some(oldest) = oldest {
        match latest {
            None => anyhow::bail!("--{app}-oldest needs --{app}-latest: the version people can update to"),
            Some(latest) if oldest > latest => {
                anyhow::bail!("--{app}-oldest ({oldest}) is newer than --{app}-latest ({latest}): nobody could get in")
            }
            Some(_) => {}
        }
    }
    Ok(messenger_protocol::api::AppVersions { latest, oldest })
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("shutting down");
}

#[cfg(test)]
mod tests {
    use super::versions;

    #[test]
    fn nobody_is_shut_out_without_an_update_to_get() {
        assert!(versions("android", None, None).is_ok());
        assert!(versions("android", Some(20), None).is_ok());
        assert!(versions("android", Some(20), Some(20)).is_ok());
        assert!(versions("android", None, Some(10)).is_err());
        assert!(versions("android", Some(20), Some(21)).is_err());
    }
}
