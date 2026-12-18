#!/usr/bin/env bash
# Makes the media machine on Google Cloud (docs/CALLS-TRIAL.md): a fixed
# address, firewall rules that open LiveKit's ports and allow SSH only through
# Google's Identity-Aware Proxy, and an Ubuntu 24.04 VM. Run it wherever gcloud
# is signed in to the project, such as Cloud Shell or your own computer:
#   PROJECT=<project id> infra/media/gcloud.sh
# Optional: REGION (asia-south1, Mumbai; asia-south2 is Delhi), ZONE, NAME
# (livekit-media), MACHINE (e2-standard-2: 2 vCPU, 8 GB), NETWORK (default).
# It's safe to run again: what already exists is left as it is.
set -euo pipefail
: "${PROJECT:?set PROJECT to the Google Cloud project id}"
REGION="${REGION:-asia-south1}"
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
  g compute instances create "$NAME" --zone "$ZONE" --machine-type "$MACHINE" \
    --network "$NETWORK" --address "$ip" --tags "$TAG" \
    --image-family ubuntu-2404-lts-amd64 --image-project ubuntu-os-cloud \
    --boot-disk-size 20GB --boot-disk-type pd-balanced \
    --shielded-secure-boot --shielded-vtpm --shielded-integrity-monitoring \
    --metadata enable-oslogin=TRUE
fi

cat <<EOF

Done: $NAME in $ZONE, at $ip.
1. DNS: an A record for TURN's name (such as turn.qwantarc.com) pointing at
   $ip, DNS only (grey cloud).
2. Copy the setup onto it and run it, from the repository:
     gcloud compute scp --recurse infra/media $NAME:~/media --zone $ZONE --project $PROJECT --tunnel-through-iap
     gcloud compute ssh $NAME --zone $ZONE --project $PROJECT --tunnel-through-iap \\
       --command 'sudo rm -rf /opt/messenger-media && sudo mv ~/media /opt/messenger-media && sudo /opt/messenger-media/setup.sh'
   (setup.sh asks a few questions, so ssh in and run it there if --command
   gives no prompt.)
EOF
