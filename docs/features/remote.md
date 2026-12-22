# Feature: phone access (week 3)

Use WinAssist from your phone, from anywhere: chat with it, approve or deny
its actions, and watch (optionally control) the PC screen. Pair once by
scanning a QR code. No account, no app store, no server to rent.

## Using it

1. On the PC: **Settings → Phone**, tick **Let my phone reach WinAssist**,
   keep **Temporary address** (or pick a [permanent one](#permanent-address)),
   and **Save settings**. The
   status line turns to *Online at https://….trycloudflare.com* after a few
   seconds (the first time, WinAssist downloads `cloudflared`, ~55 MB).
2. Click **Pair a phone…** and scan the QR code with the phone's camera.
   The page that opens pairs itself; add it to the home screen to use it like
   an app.
3. Chat as on the desktop. Approval requests appear on the desktop **and** on
   every connected phone; whichever answers first wins and the other side
   shows who answered.
4. **Screen** shows the PC live and lets you operate it; see
   [Operating the PC from the phone](phone-control.md). That needs **Allow
   paired phones to control this PC**, in Settings → Phone or next to the QR
   code.
5. Remove a phone in **Settings → Phone**; it is disconnected within seconds.

6. **Settings** opens the phone Settings screen (see below).

Options: *Same Wi-Fi only* (LAN mode, `http://<PC IP>:18765`), the port, and
*Ask before every change requested from a phone*.

## Permanent address

The temporary address changes at every start, and browsers keep the phone's
key per address, so the phone has to be paired again. Two choices keep the
address, and so the pairing:

| | Tailscale (Funnel) | Own domain (Cloudflare) |
|---|---|---|
| Address | `https://<pc>.<tailnet>.ts.net` | `https://pc.example.com` |
| Cost | Free account | Free account, plus a domain |
| On the phone | Nothing to install | Nothing to install |

**Tailscale.** Pick *Permanent address, free* and save. Settings then says
what is missing, one step at a time, each with a link: install Tailscale, sign
in, allow Funnel once. The first time, the address can take up to 10 minutes
to work (public DNS). Funnel is a beta feature with bandwidth limits.

**Own domain.** The domain must be on Cloudflare. Under *Networking >
Tunnels*, create a tunnel and paste the install command it shows into Settings
(WinAssist takes the token out of it; nothing gets installed as a service).
Then add a *published application* for the address with the service
`http://localhost:18765`. WinAssist opens the address itself and says so if it
doesn't lead back here.

Pair the phone once more after switching, because the address is new.

Details: `crates/assistant-remote/src/permanent.rs`. Tailscale runs in
foreground mode, so the address closes when WinAssist quits and existing
`tailscale serve` settings are never changed; if port 443 is taken it uses
8443 or 10000. The Cloudflare token is kept in Credential Manager and handed
over in an environment variable, not on the command line. On Windows both
helpers are in a job object, so they end even if WinAssist crashes.

## Phone Settings screen

**This PC** changes Windows settings directly, without going through the
model, so it is instant and works even without an API key:

* Appearance: light/dark mode, accent colour (or automatic), wallpaper from
  the built-in Windows pictures, or **Send a photo from this phone** (with
  fill/fit/stretch/center/span/tile).
* Taskbar: icons left/centre, auto-hide, Task View and Widgets buttons,
  search style.
* Sound and screen: volume, mute, brightness.
* Wi-Fi: radio on/off, find networks, connect (password asked only for a new
  network), disconnect.
* Bluetooth: radio on/off, paired devices (remove), find nearby devices (pair).
* Open any of 28 Windows Settings pages on the PC.

Each control runs one of the settings tools with the same checks as a model
call: only the 18 settings tools are allowed (never files, processes or
schedules), a tool switched off in Safety stays off, and risky changes
(Wi-Fi off, disconnect, unpair) still need approval, shown as a sheet on the
phone and as the usual dialog on the PC. Every change (not reads) also appears
in the chat on the PC and phones as *"… (from Pixel 7)"*. Sections that don't
apply to the PC (no Bluetooth radio, no software brightness) show why.

**WinAssist** edits the app's own settings: provider, model (with
suggestions), base URL, reasoning, a new API key (write-only: the phone is
only told whether a key is saved), safety mode, enabled tools, allowed
folders and close-to-tray. The PC checks every field (folders must exist,
URLs must be http(s)) before saving; the desktop shows *Settings changed from
<phone>*. **Phone access settings (on/off, transport, mouse control, "ask
before every change from a phone") can only be changed on the PC**, so a
phone can never give itself more power.

Photos sent as wallpaper are decoded and re-encoded as JPEG on the PC (which
drops EXIF data such as location), stored in
`%APPDATA%\WinAssist\wallpapers`, and only the newest 10 are kept.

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

* A new temporary address usually works within seconds, but Cloudflare sometimes
  needs 5 to 20 minutes to publish it. The QR code appears once it works; until
  then use *Same Wi-Fi only* or a permanent address.
  WinAssist checks it over DNS-over-HTTPS and loads the page through it before
  showing the QR code, so a phone never scans a link that doesn't work yet.
* The temporary address changes each time WinAssist starts, so **re-scan the
  QR code after the PC restarts**, or use a
  [permanent address](#permanent-address).
* The permanent addresses are tested against stand-ins for the `tailscale` and
  `cloudflared` programs, not against real accounts yet.
* Screen sharing is JPEG frames over the encrypted socket (simple, works
  through any tunnel), not video; expect a few frames per second. H.264 over
  WebRTC/WebCodecs is a later upgrade.
* One monitor is shown at a time (pick it above the picture). The lock
  screen, UAC prompts and elevated windows can't be captured or controlled (Windows blocks it).
* Cloudflare serves the page's HTML/JS. Message contents are end-to-end
  encrypted, but a compromised tunnel could serve modified JS; see
  [SECURITY.md](../SECURITY.md).

## Testing

* Unit/integration (Linux and Windows): crypto round trips and tampering,
  replay, pairing (single use, expiry, wrong token, forged key, unknown
  device, revocation, persistence), hub fan-out/history/approvals, protocol
  wire format and redaction, tunnel URL parsing, a real-socket test that pairs,
  chats, approves, resumes and gets kicked on revocation.
* Phone Settings: validation of settings updates (phone-access fields can't
  be changed, folders must exist, URLs, keys), wallpaper re-encoding and
  pruning, the uploaded-wallpaper folder being allowed while the rest of the
  data folder isn't. `tools/remote-smoke/phone-settings.cjs` drives the
  Settings screen against the real app: on Windows CI it switches to dark
  mode, sets the accent colour, moves the taskbar icons left, applies a
  built-in wallpaper, uploads a photo as wallpaper, denies "Wi-Fi off", and
  changes the model and folders; `run.ps1` then checks the registry and
  `config.json`.
* Browser: `tools/remote-smoke/phone.cjs` drives the phone app in a Pixel 7
  viewport (pair, chat, approve, reload/resume, screen, control). CI runs it
  against the `demo` example on Linux, and against the real `winassist.exe`
  over a real Cloudflare tunnel on `windows-latest`.

Try it without a PC:

```sh
cargo run -p assistant-remote --example demo -- 18700   # prints PAIR_URL=...
```
