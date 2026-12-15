# Feature: phone access (week 3)

Use WinAssist from your phone, from anywhere: chat with it, approve or deny
its actions, and watch (optionally control) the PC screen. Pair once by
scanning a QR code. No account, no app store, no server to rent.

## Using it

1. On the PC: **Settings → Phone**, tick **Let my phone reach WinAssist**,
   keep **From anywhere (Cloudflare tunnel)**, and **Save settings**. The
   status line turns to *Online at https://….trycloudflare.com* after a few
   seconds (the first time, WinAssist downloads `cloudflared`, ~55 MB).
2. Click **Pair a phone…** and scan the QR code with the phone's camera.
   The page that opens pairs itself; add it to the home screen to use it like
   an app.
3. Chat as on the desktop. Approval requests appear on the desktop **and** on
   every connected phone; whichever answers first wins and the other side
   shows who answered.
4. **Screen** shows the PC's primary monitor (about 4 frames per second). If
   **Allow paired phones to control the mouse and keyboard** is on, tick
   **Control**: tap = click, long-press = right-click, drag = drag, and type
   into the box at the bottom.
5. Remove a phone in **Settings → Phone**; it is disconnected within seconds.

Options: *Same Wi-Fi only* (LAN mode, `http://<PC IP>:18765`), the port, and
*Ask before every change requested from a phone*.

## How it works

```
phone browser ──wss──▶ Cloudflare edge ──▶ cloudflared ──▶ 127.0.0.1:18765 (WinAssist)
      └────────────── NaCl box, end to end (Cloudflare sees ciphertext) ──────────────┘
```

* `crates/assistant-remote`: `crypto` (NaCl box, tweetnacl-compatible),
  `pairing` (device store, one-time tokens, handshake), `protocol`
  (messages), `hub` (fan-out, replay buffer, shared approvals), `server`
  (axum: embedded web app + `/ws`), `tunnel` (cloudflared / LAN),
  `winscreen` (GDI capture, `SendInput`), `testpattern` (Linux stand-in).
* `crates/assistant-remote/web`: the phone app (plain JS, no build step,
  tweetnacl 1.0.3 vendored), served with a strict CSP.
* `crates/assistant-app/src/remote.rs`: starts/stops server and tunnel from
  settings, and bridges phone messages into the chat worker.

### Pairing and sessions

* The PC has a long-term X25519 key (Credential Manager,
  `WinAssist/phone-pairing-key`).
* The QR code is `https://<tunnel>/#v1.<PC public key>.<token>`. The part
  after `#` is never sent to any server. The token is 128 random bits, works
  once and expires after 5 minutes; the page removes it from the address bar.
* The phone makes its own key (kept in the browser's storage for that site)
  and sends `box(PC, phone)[pair, token, name, ephemeral key]`. The PC
  checks the token in constant time, burns it, and stores the phone's key.
* Every connection after that is `box(PC, phone)[resume, ephemeral key,
  time]`; unknown keys and clocks more than 5 minutes off are refused.
* Each session uses a fresh ephemeral-ephemeral box (forward secrecy) and a
  strictly increasing counter in each direction (replays are rejected and end
  the session). 20 failed handshakes in a minute pause new attempts.

## Limits

* The quick-tunnel address changes each time WinAssist starts, and browsers
  keep the phone's key per address, so **re-scan the QR code after the PC
  restarts**. A stable address (Cloudflare named tunnel or a self-hosted
  relay) is on the roadmap.
* Screen sharing is JPEG frames over the encrypted socket (simple, works
  through any tunnel), not video; expect a few frames per second. H.264 over
  WebRTC/WebCodecs is a later upgrade.
* Only the primary monitor is shared. The lock screen, UAC prompts and
  elevated windows can't be captured or controlled (Windows blocks it).
* Cloudflare serves the page's HTML/JS. Message contents are end-to-end
  encrypted, but a compromised tunnel could serve modified JS; see
  [SECURITY.md](../SECURITY.md).

## Testing

* Unit/integration (Linux and Windows): crypto round trips and tampering,
  replay, pairing (single use, expiry, wrong token, forged key, unknown
  device, revocation, persistence), hub fan-out/history/approvals, protocol
  wire format and redaction, tunnel URL parsing, a real-socket test that pairs,
  chats, approves, resumes and gets kicked on revocation.
* Browser: `tools/remote-smoke/phone.cjs` drives the phone app in a Pixel 7
  viewport (pair, chat, approve, reload/resume, screen, control). CI runs it
  against the `demo` example on Linux, and against the real `winassist.exe`
  over a real Cloudflare tunnel on `windows-latest`.

Try it without a PC:

```sh
cargo run -p assistant-remote --example demo -- 18700   # prints PAIR_URL=...
```
