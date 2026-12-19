#!/usr/bin/env bash
# Makes the media machine on Google Cloud (docs/CALLS-TRIAL.md): a fixed
# address, firewall rules that open LiveKit's ports and allow SSH only through
# Google's Identity-Aware Proxy, and an Ubuntu 24.04 VM. Run it wherever gcloud
# is signed in to the project, such as Cloud Shell or your own computer:
#   PROJECT=<project id> infra/media/gcloud.sh
# Optional: REGION (asia-south2, Delhi; asia-south1 is Mumbai, where a new or
# free-trial project may have no quota for E2 machines: use MACHINE=n2-standard-2
# there), ZONE, NAME (livekit-media), MACHINE (e2-standard-2: 2 vCPU, 8 GB),
# NETWORK (default). It's safe to run again: what already exists is left as it is.
#
# The VM gets this folder in its metadata, and unpacks it to
# /opt/messenger-media on first boot, so it only needs setup.sh run on it.
set -euo pipefail
: "${PROJECT:?set PROJECT to the Google Cloud project id}"
REGION="${REGION:-asia-south2}"
ZONE="${ZONE:-$REGION-a}"
NAME="${NAME:-livekit-media}"
MACHINE="${MACHINE:-e2-standard-2}"
NETWORK="${NETWORK:-default}"
TAG="$NAME"

g() { gcloud --project "$PROJECT" --quiet "$@"; }

echo "== Compute Engine, and Identity-Aware Proxy for SSH"
g services enable compute.googleapis.com iap.googleapis.com

echo "== A fixed address"
if ! g compute addresses describe "$NAME" --region "$REGION" >/dev/null 2>&1; then
  g compute addresses create "$NAME" --region "$REGION"
fi
ip="$(g compute addresses describe "$NAME" --region "$REGION" --format='value(address)')"

echo "== Firewall"
# Each rule applies only to VMs with this machine's network tag.
rule() {
  local name="$1"
  shift
  if ! g compute firewall-rules describe "$name" >/dev/null 2>&1; then
    g compute firewall-rules create "$name" --network "$NETWORK" --direction INGRESS \
      --target-tags "$TAG" "$@"
  fi
}
# Media over UDP (LiveKit's mux) and TCP, TURN, and TURN over TLS.
rule "$NAME-media" --action ALLOW --rules udp:7882-7883,tcp:7881,udp:3478,tcp:443 \
  --source-ranges 0.0.0.0/0 --priority 1000
# TURN relays media on to LiveKit by way of the machine's own address, from
# the relay ports in livekit.yaml.in; only that address may use them.
rule "$NAME-turn-relay" --action ALLOW --rules udp:30000-40000 --source-ranges "$ip/32" --priority 1000
# SSH only through Identity-Aware Proxy: its range is allowed first, and
# everyone else is refused ahead of the network's own default-allow-ssh.
rule "$NAME-ssh-iap" --action ALLOW --rules tcp:22 --source-ranges 35.235.240.0/20 --priority 900
rule "$NAME-ssh-deny" --action DENY --rules tcp:22 --source-ranges 0.0.0.0/0 --priority 950

echo "== The VM"
if ! g compute instances describe "$NAME" --zone "$ZONE" >/dev/null 2>&1; then
  # This folder, without anything secret or made by setup.sh, as metadata,
  # and a startup script that unpacks it once (later changes on the VM stay).
  here="$(cd "$(dirname "$0")" && pwd)"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  tar -C "$here" --exclude=.env --exclude=secrets --exclude=livekit.yaml --exclude=__pycache__ -czf - . |
    base64 | tr -d '\n' > "$tmp/bundle"
  cat > "$tmp/startup.sh" <<'STARTUP'
#!/bin/bash
# Unpacks the media machine's setup (infra/media) from this VM's metadata, once.
set -eu
dir=/opt/messenger-media
if [ ! -f "$dir/setup.sh" ]; then
  mkdir -p "$dir"
  curl -fsS -H 'Metadata-Flavor: Google' \
    http://metadata.google.internal/computeMetadata/v1/instance/attributes/messenger-media |
    base64 -d | tar -xz -C "$dir"
fi
STARTUP
  g compute instances create "$NAME" --zone "$ZONE" --machine-type "$MACHINE" \
    --network "$NETWORK" --address "$ip" --tags "$TAG" \
    --image-family ubuntu-2404-lts-amd64 --image-project ubuntu-os-cloud \
    --boot-disk-size 20GB --boot-disk-type pd-balanced \
    --shielded-secure-boot --shielded-vtpm --shielded-integrity-monitoring \
    --metadata enable-oslogin=TRUE \
    --metadata-from-file "messenger-media=$tmp/bundle,startup-script=$tmp/startup.sh"
fi

cat <<EOF

Done: $NAME in $ZONE, at $ip.
1. DNS: an A record for TURN's name (such as turn.qwantarc.com) pointing at
   $ip, DNS only (grey cloud).
2. Log in (Cloud Shell works) and run the setup, which asks a few questions:
     gcloud compute ssh $NAME --zone $ZONE --project $PROJECT --tunnel-through-iap
     sudo /opt/messenger-media/setup.sh
EOF
