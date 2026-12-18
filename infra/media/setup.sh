#!/usr/bin/env bash
# Prepares the media machine for calls (docs/CALLS.md, "The media VPS"): a
# fresh Ubuntu 24.04 VM with a public address of its own, such as the one
# gcloud.sh makes on Google Cloud. Copy this folder onto it and run it as root
# (docs/CALLS-TRIAL.md has the steps):
#   sudo /opt/messenger-media/setup.sh
#
# It installs Docker, opens only LiveKit's ports and SSH, turns on security
# updates, writes .env if there isn't one, gets TURN's certificate from
# Let's Encrypt by DNS challenge (and renews it when due), writes livekit.yaml
# and starts LiveKit and the tunnel. It's safe to run again.
set -euo pipefail
cd "$(dirname "$0")"

if [ "$(id -u)" != 0 ]; then
  echo "Run this as root (sudo)." >&2
  exit 1
fi

echo "== Packages"
apt-get update -q
apt-get install -y -q ufw unattended-upgrades openssl curl
if ! command -v docker >/dev/null; then
  curl -fsSL https://get.docker.com | sh
fi

new_key() { echo "API$(openssl rand -hex 6)"; }
new_secret() { openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | cut -c1-48; }

echo "== Settings"
mkdir -p secrets
chmod 700 secrets
if [ ! -f .env ]; then
  read -rp "TURN's hostname, pointing straight at this machine (e.g. turn.example.com): " turn
  read -rp "Email for Let's Encrypt: " email
  read -rp "Tunnel token for livekit.<domain> (Cloudflare Zero Trust → Networks → Tunnels): " token
  sed -e "s|^TUNNEL_TOKEN=.*|TUNNEL_TOKEN=$token|" \
      -e "s|^TURN_DOMAIN=.*|TURN_DOMAIN=$turn|" \
      -e "s|^LETSENCRYPT_EMAIL=.*|LETSENCRYPT_EMAIL=$email|" \
      .env.example > .env
  chmod 600 .env
  echo "Wrote infra/media/.env."
fi
# Make the API key and secret once, if .env doesn't have them.
if ! grep -q '^LIVEKIT_API_KEY=.' .env; then
  sed -i "s|^LIVEKIT_API_KEY=.*|LIVEKIT_API_KEY=$(new_key)|" .env
fi
if ! grep -q '^LIVEKIT_API_SECRET=.' .env; then
  sed -i "s|^LIVEKIT_API_SECRET=.*|LIVEKIT_API_SECRET=$(new_secret)|" .env
fi
set -a
# shellcheck source=/dev/null
. ./.env
set +a
: "${TURN_DOMAIN:?set TURN_DOMAIN in infra/media/.env}"
: "${LETSENCRYPT_EMAIL:?set LETSENCRYPT_EMAIL in infra/media/.env}"
: "${TUNNEL_TOKEN:?set TUNNEL_TOKEN in infra/media/.env}"
if [ ! -s secrets/cloudflare.ini ]; then
  echo "TURN's certificate comes by DNS challenge, so port 80 stays closed. It needs a Cloudflare"
  echo "API token with Zone → DNS → Edit for ${TURN_DOMAIN#*.} (My Profile → API Tokens → Create Token)."
  read -rsp "Cloudflare API token: " cf_token
  echo
  ( umask 077; printf 'dns_cloudflare_api_token = %s\n' "$cf_token" > secrets/cloudflare.ini )
fi

echo "== This machine's address"
# On Google Cloud the metadata server knows it; elsewhere TURN's name points at it.
public_ip="$(curl -fsS -m 2 -H 'Metadata-Flavor: Google' \
  http://metadata.google.internal/computeMetadata/v1/instance/network-interfaces/0/access-configs/0/external-ip 2>/dev/null || true)"
dns_ip="$(getent ahostsv4 "$TURN_DOMAIN" 2>/dev/null | awk 'NR == 1 {print $1}' || true)"
public_ip="${public_ip:-$dns_ip}"
if [ -z "$dns_ip" ]; then
  echo "Warning: $TURN_DOMAIN doesn't resolve yet. Point its A record at this machine (DNS only), then run this again." >&2
elif [ "$dns_ip" != "$public_ip" ]; then
  echo "Warning: $TURN_DOMAIN points at $dns_ip, but this machine is $public_ip." >&2
fi

echo "== Firewall"
# SSH, and LiveKit's ports: media over UDP and TCP, TURN, and TURN over TLS.
# On Google Cloud the VPC's firewall has to allow the same (gcloud.sh does).
ufw allow OpenSSH
ufw allow 7882:7883/udp comment 'LiveKit media, UDP mux'
ufw allow 7881/tcp comment 'LiveKit media over TCP'
ufw allow 3478/udp comment 'TURN'
ufw allow 443/tcp comment 'TURN over TLS'
# TURN relays media on to LiveKit by way of this machine's own public address,
# from the relay ports in livekit.yaml.in; nobody else may use them.
if [ -n "$public_ip" ]; then
  ufw allow proto udp from "$public_ip" to any port 30000:40000 comment 'TURN relaying to LiveKit'
fi
ufw --force enable

echo "== Security updates"
dpkg-reconfigure -f noninteractive unattended-upgrades

echo "== TURN's certificate"
./renew-cert.sh --first

echo "== LiveKit's settings"
sed "s|\${TURN_DOMAIN}|$TURN_DOMAIN|g" livekit.yaml.in > livekit.yaml

echo "== Start"
docker compose up -d

echo "== Renewing the certificate"
line="40 3 * * * $(pwd)/renew-cert.sh >> /var/log/livekit-cert.log 2>&1"
# "|| true": with pipefail, an empty crontab (or one holding only this line)
# fails the grep, and the subshell would stop before adding the line.
( crontab -l 2>/dev/null | grep -v 'renew-cert.sh' || true ; echo "$line" ) | crontab -

echo "== Check"
for _ in $(seq 1 30); do
  if curl -fsS http://127.0.0.1:7880 >/dev/null 2>&1; then break; fi
  sleep 1
done
if curl -fsS http://127.0.0.1:7880 >/dev/null 2>&1; then
  echo "LiveKit answers on port 7880."
else
  echo "LiveKit isn't answering yet: docker compose -f $(pwd)/docker-compose.yml logs livekit" >&2
fi
docker compose ps
cat <<EOF

Done. TURN is at $TURN_DOMAIN (UDP 3478, TLS 443); signalling goes through the
tunnel's hostname, wss://livekit.<domain>. Tokens for the trial:
  python3 $(pwd)/token.py --room trial --identity alice
EOF
