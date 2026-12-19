#!/usr/bin/env bash
# Gets TURN's certificate from Let's Encrypt, or renews it when it's due, by
# DNS challenge through Cloudflare, so no port has to be open for it. Restarts
# LiveKit when the certificate changes, which drops any call going on: cron
# runs this at 03:40, and a certificate is renewed about every 60 days.
#   renew-cert.sh --first   # setup.sh: get it if there isn't one yet
#   renew-cert.sh           # cron: renew if due
set -euo pipefail
cd "$(dirname "$0")"
set -a
# shellcheck source=/dev/null
. ./.env
set +a

certbot() {
  docker run --rm \
    -v /etc/letsencrypt:/etc/letsencrypt \
    -v /var/lib/letsencrypt:/var/lib/letsencrypt \
    -v "$(pwd)/secrets/cloudflare.ini:/cloudflare.ini:ro" \
    certbot/dns-cloudflare:latest "$@"
}

if [ "${1:-}" = --first ] && [ ! -d "/etc/letsencrypt/live/$TURN_DOMAIN" ]; then
  certbot certonly --non-interactive --agree-tos -m "$LETSENCRYPT_EMAIL" \
    --dns-cloudflare --dns-cloudflare-credentials /cloudflare.ini \
    --dns-cloudflare-propagation-seconds 30 \
    -d "$TURN_DOMAIN"
  exit 0
fi

marker=/etc/letsencrypt/.livekit-renewed
rm -f "$marker"
certbot renew --non-interactive --deploy-hook "touch $marker"
if [ -f "$marker" ]; then
  rm -f "$marker"
  docker compose restart livekit
  echo "$(date -Is) renewed TURN's certificate and restarted LiveKit"
fi
