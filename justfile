default:
    @just --list

# Validate all checks that run in the CI workflow.
ci: rust msrv api deny

rust: fmt lint test docs wasm

fmt:
    cargo fmt --all --check

lint:
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings

test:
    cargo nextest run --locked --workspace --all-features
    cargo test --locked --workspace --all-features --doc

docs:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --all-features --no-deps

msrv:
    cargo +1.88.0 test --locked --workspace --all-features

wasm:
    cargo check --locked -p otak-cot -p otak-proto -p otak-client -p otak-wasm --target wasm32-unknown-unknown

api:
    npm --prefix api ci --ignore-scripts --no-audit --no-fund
    npm --prefix api run lint

deny:
    cargo deny --locked check

maturity:
    bessemer --target-level 1 --fail-on error
