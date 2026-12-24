# Releases, updates and signing

## What the user sees

* WinAssist looks for a new version shortly after it starts and every 12
  hours, and downloads it in the background. A bar above the chat then offers
  **Restart to update**. Nothing is installed without that click.
* **Settings → General → Updates** shows the version, has **Check for updates**, and can
  switch the automatic part off.
* Settings, pairing and the start-at-login choice survive the update.
* A copy that wasn't installed with the installer only gets a download link.

## Making a release

1. Raise `version` in the top-level `Cargo.toml` and merge it.
2. GitHub → Actions → **Release** → *Run workflow* (or push a `v…` tag).
3. The workflow repeats the update test, builds from scratch and creates a
   **draft** release with the installer, `latest.json`, `latest.json.sig` and
   `SHA256SUMS.txt`.
4. Read the draft and press **Publish release**. From then on installed copies
   find it. A version with a suffix, such as `0.2.0-beta.1`, becomes a
   *pre-release*, which installed copies are not offered.

The Visual C++ runtime is built into the exe (`.cargo/config.toml`), so it
starts on a PC without the redistributable; packaging fails if that is lost.

## Setup needed once

### Update key
Until this is done, *Settings → General → Updates* says updates are not set up.

1. Open `tools/release/update-key.html` in a browser and press *Make a key*.
2. Save the private key in a password manager and as the repository secret
   `WINASSIST_UPDATE_KEY`.
3. Put the public key in `crates/assistant-update/update-key.pub`.

Copies in use only trust the key they were built with. If the private key is
lost, users must install the next version by hand.

### Where releases are published
The app reads `releases/latest/download/latest.json` of this repository, which
has been public since 2026-12-22. To move releases elsewhere, change `FEED` in
`crates/assistant-app/src/updater.rs`, `RELEASES` in `release_ui.rs`, and the
addresses in `release.yml`.

### Code signing
Unsigned, Windows SmartScreen warns about the installer. Options, as of
December 2026:

| Option | Cost | Notes |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms) | Free | Open-source projects only: public repo, OSI licence, already released, a code-signing policy page, two-factor sign-in, and a manual approval per release. They can decline. |
| OV certificate (DigiCert, Sectigo, …) | [About $150–300 a year](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | Available worldwide. The key is on a token or in the seller's cloud. |
| Azure Artifact Signing | [About $10 a month](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | Individuals only in the USA and Canada. |

With any of them the warning fades as the downloads build reputation; since
2024 even EV certificates don't skip that.

`tools/release/sign.ps1` signs the exe, the installer and the uninstaller when
one of these is set:

* `WINASSIST_SIGN_COMMAND`: a command with `{file}` in it (a cloud signing
  tool). The workflow reads it from the secret of the same name.
* `WINASSIST_SIGN_THUMBPRINT`: a certificate in the Windows certificate store,
  for signing on your own PC with `tools/release/package.ps1`.

#### Applying to SignPath Foundation
Apply at <https://signpath.org/apply>. What they ask for and where it is:

| Condition | Status |
|---|---|
| Public repository, OSI licence, uninstaller, product name and version in the files | Done |
| [Code signing policy](../CODE-SIGNING-POLICY.md) linked from the README, [privacy policy](../../PRIVACY.md) shown by the installer | Done |
| Built from source by GitHub Actions | Done |
| Already released | **Publish the first (unsigned) release before applying** |
| Two-factor sign-in on GitHub and SignPath | **Owner to check** |

The attribution line their terms require is only true once they accept, so add
it to the policy then.

SignPath signs through its own GitHub action instead of a command, so choosing
it means adding that step to `release.yml`.

## How it works

`crates/assistant-update` checks the feed and the download and contains
`update-tool`, which writes the signed manifest.
`crates/assistant-app/src/updater.rs` schedules checks and starts the installer
with `/SILENT /RELAUNCH=1`. `tools/release/package.ps1` is used by both the
workflow and the test. Reasons are in ADR-046 and ADR-047.

## Testing

* Unit tests (all platforms): wrong key, changed or missing signature, older
  version, damaged, longer, shorter or swapped installer, clean-up.
* `tools/update-smoke/run.ps1` on `windows-latest`: builds 0.1.0 and 0.1.1 with
  a throwaway key and a self-signed certificate, checks the signatures,
  refuses an update signed with another key, then clicks *Restart to update*
  and checks that 0.1.1 runs with settings kept.
