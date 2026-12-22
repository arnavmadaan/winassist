# Code signing policy

**Status:** releases are not code-signed yet, so Windows may warn about the
installer.

## Who does what

* Committers and reviewers: [arnavmadaan](https://github.com/arnavmadaan)
* Approvers: [arnavmadaan](https://github.com/arnavmadaan)

Changes from anyone else are reviewed by a committer before they are merged.
Every release is approved by hand: the workflow only prepares a draft.

## What gets signed

Only WinAssist's own files, built from this repository by the
[Release workflow](../.github/workflows/release.yml): `winassist.exe`, the
installer and the uninstaller. Other people's programs, such as `cloudflared`,
are never signed as WinAssist.

## Checking a download

With the [GitHub CLI](https://cli.github.com):

```powershell
gh attestation verify WinAssist-Setup-<version>.exe --repo arnavmadaan/winassist
```

This confirms that the file was built by this repository's workflow. Installed
copies check their updates by themselves, see
[features/releases.md](features/releases.md).

## Privacy

See the [privacy policy](../PRIVACY.md).
