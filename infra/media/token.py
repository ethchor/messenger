#!/usr/bin/env python3
"""Makes LiveKit access tokens for the call trial (docs/CALLS-TRIAL.md).

Reads LIVEKIT_API_KEY and LIVEKIT_API_SECRET from infra/media/.env (or the
environment), and prints a token that lets one person into one room: they can
send and receive audio and video, and nothing else. With --url it also prints
links for LiveKit Meet and for the trial page.

  python3 infra/media/token.py --room trial --identity alice --url wss://livekit.example.com
"""

import argparse
import base64
import hashlib
import hmac
import json
import os
import pathlib
import secrets
import sys
import time
import urllib.parse


def read_env(path: pathlib.Path) -> dict:
    values = {}
    if path.exists():
        for line in path.read_text().splitlines():
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                key, value = line.split("=", 1)
                values[key.strip()] = value.strip()
    return values


def b64url(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def make_token(key: str, secret: str, room: str, identity: str, hours: float) -> str:
    now = int(time.time())
    claims = {
        "iss": key,
        "sub": identity,
        "nbf": now - 10,
        "exp": now + int(hours * 3600),
        "video": {
            "room": room,
            "roomJoin": True,
            "canPublish": True,
            "canSubscribe": True,
            "canPublishData": False,
        },
    }
    header = {"alg": "HS256", "typ": "JWT"}
    signing_input = ".".join(
        b64url(json.dumps(part, separators=(",", ":")).encode()) for part in (header, claims)
    )
    signature = hmac.new(secret.encode(), signing_input.encode(), hashlib.sha256).digest()
    return f"{signing_input}.{b64url(signature)}"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--room", default="trial", help="room name (default: trial)")
    parser.add_argument("--identity", default=None, help="participant identity (default: random)")
    parser.add_argument("--hours", type=float, default=24, help="how long the token works (default: 24)")
    parser.add_argument("--url", default=None, help="LiveKit's address, such as wss://livekit.example.com")
    parser.add_argument("--passphrase", default=None, help="for the LiveKit Meet link: turns on its encryption with this passphrase")
    parser.add_argument("--env", default=str(pathlib.Path(__file__).with_name(".env")), help="the .env to read")
    args = parser.parse_args()

    env = {**read_env(pathlib.Path(args.env)), **os.environ}
    key, secret = env.get("LIVEKIT_API_KEY"), env.get("LIVEKIT_API_SECRET")
    if not key or not secret:
        print("No LIVEKIT_API_KEY and LIVEKIT_API_SECRET in .env or the environment.", file=sys.stderr)
        return 1

    identity = args.identity or f"p-{secrets.token_hex(4)}"
    token = make_token(key, secret, args.room, identity, args.hours)
    print(token)
    if args.url:
        quoted = urllib.parse.quote(token, safe="")
        url = urllib.parse.quote(args.url, safe="")
        # Meet reads its passphrase from after the #, which browsers never send to a server.
        secret_part = f"#{urllib.parse.quote(args.passphrase, safe='')}" if args.passphrase else ""
        print(f"\nLiveKit Meet: https://meet.livekit.io/custom?liveKitUrl={url}&token={quoted}{secret_part}", file=sys.stderr)
        print(f"Trial page:   http://localhost:8000/?url={url}&token={quoted}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
