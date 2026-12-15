# Contributing to otakrs

Install Rust through rustup and use the toolchain in `rust-toolchain.toml`. Install the compatibility toolchain and the same development tools as CI.

```sh
rustup toolchain install 1.90.0 --profile minimal
cargo install just --version 1.59.0 --locked
cargo install cargo-nextest --version 0.9.152 --locked
cargo install cargo-deny --version 0.20.2 --locked
```

Use the Node version in `.node-version`. Run `just` to list checks and `just ci` to run the Rust, MSRV, Wasm, API and dependency checks. The API recipe installs validators from the committed npm lockfile.

Start with the [M0 plan](https://github.com/OpenHATOS/otakrs/wiki/Plan-M0-Core-Protocol). Use focused PRs and Conventional Commits. Public API and wire decisions follow the [RFC process](https://github.com/OpenHATOS/otakrs/wiki/RFC-Process). See [Interop Testing](https://github.com/OpenHATOS/otakrs/wiki/Interop-Testing) for fixture provenance and verification.

Run `just maturity` with Bessemer `0.1.2` to reproduce the CI maturity report. Level 1 is the enforced target; the CI job fails on error-severity findings.

Use `cargo xtask dist <format>` (`tarball`, `deb`, `rpm`, `appimage`, or `oci`; pass `--dry-run` to preview commands) to build local CLI distribution artifacts. See [RELEASING.md](RELEASING.md) for release ownership, versioning, and tagging procedures.
