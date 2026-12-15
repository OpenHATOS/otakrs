# Package Repository Signing Key Custody

This document defines key generation, storage, rotation, and revocation procedures for the OpenHATOS `otakrs` signed `apt` and `dnf` repositories published on GitHub Pages.

## 1. Key Architecture

- **Primary Certify Key (offline)**: Ed25519 / RSA-4096 OpenPGP primary key stored offline on hardware security tokens (e.g., YubiKey) held by designated OpenHATOS release maintainers. Never uploaded to GitHub Actions.
- **Signing Subkey (CI)**: Dedicated OpenPGP signing subkey (`[S]`) with a 2-year expiration, exported encrypted and stored in the protected `release` GitHub Actions environment as:
  - `REPO_GPG_PRIVATE_KEY` (ASCII-armored private subkey)
  - `REPO_GPG_PASSPHRASE` (subkey passphrase)
- **Public Key Distribution**: Published at `https://openhatos.github.io/otakrs/otakrs.asc` and mirrored in GitHub Release assets.

## 2. Rotation & Revocation

1. **Scheduled Rotation**: Generate a new signing subkey 90 days before expiry, cross-sign with the offline primary key, republish `otakrs.asc`, and rotate `REPO_GPG_PRIVATE_KEY` in the `release` environment.
2. **Emergency Revocation**: Publish a signed subkey revocation certificate from the offline primary key, replace `REPO_GPG_PRIVATE_KEY`, and re-sign repository metadata (`InRelease`, `Release.gpg`, `repomd.xml.asc`).

## 3. End-User Verification

### Debian / Ubuntu (`apt`)

```bash
curl -fsSL https://openhatos.github.io/otakrs/otakrs.asc | sudo tee /etc/apt/keyrings/otakrs.asc >/dev/null
echo "deb [signed-by=/etc/apt/keyrings/otakrs.asc] https://openhatos.github.io/otakrs/apt stable main" | sudo tee /etc/apt/sources.list.d/otakrs.list
sudo apt-get update && sudo apt-get install otak otak-server otak-tui
```

### Fedora / RHEL (`dnf`)

```bash
sudo dnf config-manager addrepo --from-repofile=https://openhatos.github.io/otakrs/rpm/otakrs.repo
sudo dnf install otak otak-server otak-tui
```
