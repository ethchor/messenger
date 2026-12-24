// Deletes an account from the browser. The recovery key makes the same signing
// key here as in the apps (crates/core/src/keys.rs), and only the signature is
// sent (`delete_account_payload` in crates/protocol/src/auth.rs).
"use strict";

const LETTERS = "abcdefghijklmnopqrstuvwxyz234567";
const utf8 = (text) => new TextEncoder().encode(text);

/** The 40 bytes that 64 letters and digits stand for, or null. */
function parseKey(text) {
  const chars = text.toLowerCase().replace(/[\s-]/g, "");
  if (chars.length !== 64) return null;
  const secret = new Uint8Array(40);
  let bits = 0, count = 0, at = 0;
  for (const char of chars) {
    const value = LETTERS.indexOf(char);
    if (value < 0) return null;
    bits = (bits << 5) | value;
    count += 5;
    if (count >= 8) {
      count -= 8;
      secret[at++] = bits >> count;
      bits &= (1 << count) - 1;
    }
  }
  return secret;
}

async function signingKey(secret) {
  const base = await crypto.subtle.importKey("raw", secret, "HKDF", false, ["deriveBits"]);
  const how = { name: "HKDF", hash: "SHA-256", salt: utf8("messenger recovery v1"), info: utf8("recovery signing key") };
  const seed = new Uint8Array(await crypto.subtle.deriveBits(how, base, 256));
  // An Ed25519 private key in PKCS #8: always these 16 bytes, then the seed.
  const start = [0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
  return crypto.subtle.importKey("pkcs8", new Uint8Array([...start, ...seed]), { name: "Ed25519" }, false, ["sign"]);
}

function payload(username, now) {
  const field = (bytes) => {
    const length = new Uint8Array(4);
    new DataView(length.buffer).setUint32(0, bytes.length);
    return [...length, ...bytes];
  };
  const time = new Uint8Array(8);
  new DataView(time.buffer).setBigUint64(0, BigInt(now));
  return new Uint8Array([0xff, ...utf8("messenger delete account v1"), ...field(utf8(username)), ...field(time)]);
}

const base64url = (bytes) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes))).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");

async function deleteAccount(username, secret) {
  const now = Date.now();
  let signature;
  try {
    signature = await crypto.subtle.sign("Ed25519", await signingKey(secret), payload(username, now));
  } catch {
    return "This browser is too old for this. Try a newer one, or delete the account in the app.";
  }
  let response;
  try {
    response = await fetch("/v1/accounts/delete", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ username, timestamp_ms: now, recovery_signature: base64url(signature) }),
    });
  } catch {
    return "Can’t reach the server. Try again.";
  }
  if (response.ok) return null;
  if (response.status === 429) return "Too many tries. Wait a few minutes, then try again.";
  if (response.status === 401 || response.status === 400)
    return "This username and this recovery key don’t belong together. If you’re sure they do, check that this device’s clock is right.";
  return "That didn’t work. Try again later.";
}

const form = document.getElementById("delete");
const result = document.getElementById("result");
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const username = form.username.value.trim().toLowerCase().replace(/^@/, "");
  const secret = parseKey(form.key.value);
  if (!secret) {
    result.textContent = "A recovery key has 64 letters and digits. Check that it’s all there.";
    return;
  }
  const button = form.querySelector("button");
  button.disabled = true;
  result.textContent = "Deleting…";
  const problem = await deleteAccount(username, secret);
  button.disabled = false;
  if (problem) {
    result.textContent = problem;
    return;
  }
  form.replaceChildren(result);
  result.textContent = `The account ${username} is deleted.`;
});
