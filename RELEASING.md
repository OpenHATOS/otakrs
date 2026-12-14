# Release Ownership, Versioning, and Tagging

This document defines ownership and procedures for cutting releases of `otakrs` in accordance with ADR-0009.

## Release Ownership

- **Owner:** Repository maintainers (`@kerryhatcher` and the OpenHATOS maintainers team) own version bumps, annotated Git tags, GitHub Releases, and package publication.
- **Automation:** GitHub Actions (`.github/workflows/release.yml`) builds and attaches release archives, `SHA256SUMS`, Linux packages (`.deb`, `.rpm`, `.AppImage`), and the OCI image (`ghcr.io/openhatos/otak`) on every `v*` tag push.

## Versioning Policy

- `otakrs` follows [Semantic Versioning 2.0.0](https://semver.org/).
- Pre-`1.0` releases (`0.y.z`) may introduce breaking API or CLI changes in minor (`0.Y.0`) versions; patch (`0.y.Z`) versions contain backward-compatible fixes only.
- Workspace crates share a synchronized release version in `Cargo.toml` / member manifests.

## Tagging and Release Procedure

1. Ensure `main` is green across all CI jobs (`just ci` and `just maturity`).
2. Update the package version(s) and `Cargo.lock` in a release preparation PR (`chore(release): prepare vX.Y.Z`) and merge to `main`.
3. Create and push an annotated tag from `main`:
   ```sh
   git checkout main
   git pull --ff-only origin main
   git tag -a vX.Y.Z -m "Release vX.Y.Z"
   git push origin vX.Y.Z
   ```
4. Monitor `.github/workflows/release.yml` until all jobs (`build`, `linux-packages`, `oci`, `release`) succeed.
5. Verify the published release:
   - Confirm `SHA256SUMS` and target archives (`.tgz`, `.zip`, `.deb`, `.rpm`, `.AppImage`) are attached to the GitHub Release.
   - Verify `cargo binstall otak` installs the tagged release cleanly.
   - Verify `docker run --rm ghcr.io/openhatos/otak:X.Y.Z --version` prints `otak X.Y.Z`.
