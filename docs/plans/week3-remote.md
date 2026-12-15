# Plan: week 3 · remote access from the phone

Goal: from a phone anywhere on the internet, chat with WinAssist, approve or
deny its actions, and watch (and optionally control) the PC screen. Pairing
is a QR code scan. No account, no server to rent for the default setup, and
the transport never sees plaintext.

## Shape

```
 phone browser (PWA)                     internet                    the PC
┌──────────────────────┐   wss (TLS)   ┌───────────┐   http/ws    ┌───────────────────────────────┐
│ chat · approvals ·   │◀────────────▶ │  tunnel   │◀───────────▶ │ assistant-remote (axum, 127.0.0.1)
│ live screen · touch  │  E2E-encrypted│ (Cloudflare│  ciphertext │  ├ serves the PWA (embedded)   │
│ tweetnacl, IndexedDB │  frames       │ quick tun. │  only       │  ├ /ws: E2E session per device │
└──────────────────────┘               │ or relay) │              │  ├ RemoteConfirmer → approvals │
                                       └───────────┘              │  └ screen: capture → JPEG     │
                                                                  └──────────┬────────────────────┘
                                                                             │ same Command / UiEvent
                                                                       worker (agent, tools)
```

* **Transport is dumb, crypto is end to end.** The PWA's HTML/JS is served
  through the tunnel (TLS to the tunnel edge), but every WebSocket message is
  a NaCl `box` between the phone's device key and the PC's key. The tunnel
  operator could only drop or delay frames.
* **Default transport: Cloudflare quick tunnel** (`cloudflared tunnel --url
  http://127.0.0.1:<port>`), which gives a random `https://*.trycloudflare.com`
  URL with no account. `cloudflared.exe` is downloaded on first use from
  Cloudflare's GitHub releases into `%APPDATA%\WinAssist\bin`, with its
  SHA-256 shown in Settings. Alternatives behind the same `Tunnel` trait:
  **LAN only** (bind to the LAN IP, for testing) and **self-hosted relay**
  (`winassist-relay`, a ~200-line Rust WebSocket forwarder that can run on
  any VPS/Fly/Render; later).
* The quick-tunnel URL changes on every start, so the phone keeps the PC's
  public key, and re-pairing is a re-scan. A named tunnel or the relay gives a
  stable URL later.

## Pairing and auth (device keys)

1. PC has a long-term X25519 key `PC` (in Credential Manager).
2. "Pair a phone" shows a QR: `https://<tunnel>/#v1.<PC pub b64url>.<token>`;
   `token` is 128 random bits, single use, valid 5 minutes. The fragment is
   never sent to any server.
3. Phone makes its device key `D` (tweetnacl, stored in IndexedDB), opens
   `/ws`, sends `hello{D_pub, box(PC, D)["pair", token, device name]}`.
4. PC checks the token (constant time, then burns it), stores `D_pub` +
   name in `paired_devices.json`, and the user sees "iPhone paired" in the app.
5. Every later connection: `hello{D_pub, box(PC, D)[ "resume", ephemeral
   E_pub, ts ]}`; PC accepts only known `D_pub`, replies with its own
   ephemeral key; the session uses `box(E_pc, E_phone)` (forward secrecy).
   Messages carry a strictly increasing counter (replay protection); random
   24-byte nonces.
6. Devices can be renamed/revoked in Settings; revoking closes live sessions.

## Protocol (inside the encrypted channel, JSON)

phone → PC: `send{text}`, `cancel`, `approve{id, allow}`, `history?`,
`screen{on, fps, max_width}`, `input{tap|drag|scroll|key|text}`.
PC → phone: `event{AgentEvent}` (tool cards with redacted args, text,
errors), `confirm{id, tool, summary, risk}`, `alarm{...}`, `frame{jpeg b64,
w, h, seq}`, `status{busy, model}`.

## Approvals on the phone

`RemoteConfirmer` wraps the desktop confirmer: an approval request goes to the
desktop modal **and** every connected phone; the first answer wins, the others
are dismissed. If no phone is connected and the desktop is idle, it still
waits on the desktop. The policy is unchanged (dangerous ⇒ approval), plus an
option "Ask before everything when the request came from the phone".

## Screen streaming and control

* v1: capture the primary monitor (GDI `BitBlt` from the desktop DC,
  cursor drawn in), downscale to `max_width` (default 1280), JPEG q≈60, send
  at up to 8 fps only while the phone's viewer is open, skipping frames when
  the socket is backed up. Simple, works through any tunnel, E2E-encrypted.
* v2 (later): `Windows.Graphics.Capture` + H.264 (Media Foundation) over
  WebRTC data channel or WebCodecs for smoother video.
* Control (off by default, a Settings switch "Allow control from paired
  phones"): taps/drags/scroll/text → `SendInput`, coordinates normalised 0..1.
  A visible "Remote control active" banner on the PC while in use.

## Phone app (PWA)

Plain TypeScript-free JS + one small CSS file, embedded in the exe with
`rust-embed`, installable to the home screen (manifest + service worker that
caches the shell only). Views: chat (same cards as desktop), approval sheet,
screen viewer with pinch-zoom and a control toggle, devices/about. tweetnacl
(public domain, ~30 KB) vendored with its hash.

## Crates

* new `assistant-remote` (OS-independent server, crypto, protocol, tunnel
  manager; capture/input behind `cfg(windows)` with a Linux stub that streams
  a test pattern so it is testable in the cloud).
* deps: `axum` 0.8 (ws), `crypto_box` 0.9 (NaCl box, interoperable with
  tweetnacl), `rand`, `base64`, `qrcode` 0.15 (QR rendered into egui),
  `rust-embed` 8, `image` 0.25 (jpeg).

## Testing

* Unit: crypto interop vectors (Rust ↔ tweetnacl via Node in CI),
  pairing token single-use/expiry, replay rejection, unknown device rejected,
  revocation, protocol round trips.
* Integration on Linux: start the server, drive the PWA with Playwright in a
  phone viewport (pair via QR URL, chat with the mock model, approve a delete,
  open the screen viewer), screenshots.
* Windows CI: same Playwright flow against the real exe on `windows-latest`
  through a real Cloudflare quick tunnel if the runner allows outbound
  `cloudflared`, else LAN mode; screenshots of phone and desktop.

## Phases

1. R1 · crate skeleton, crypto + protocol + pairing with tests.
2. R2 · server, embedded PWA chat + approvals, desktop "Pair a phone" QR.
3. R3 · tunnel manager (cloudflared download/start/URL parse), LAN mode.
4. R4 · screen streaming + optional control.
5. R5 · docs, security review, CI flows, screenshots.
