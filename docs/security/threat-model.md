# M3 Server Threat Model (`otak-server`)

This document records the threat model for the M3 TAK-compatible server surface implemented in `crates/otak-server-core` and packaged for `apps/otak-server`.

## 1. Scope & Trust Boundaries

| Listener / Surface | Default Port | Transport Security | Authentication | Trust Boundary |
| --- | --- | --- | --- | --- |
| CoT Stream Router | `8089/tcp` | Mutual TLS (TLS 1.3 / 1.2 via `rustls`) | X.509 client certificate signed by server CA | Untrusted network -> authenticated TAK clients |
| Marti REST API | `8443/tcp` | Mutual TLS | X.509 client certificate | Untrusted network -> authenticated TAK clients |
| Enrollment Service | `8446/tcp` | Server-authenticated TLS | HTTP Basic (`ServerStore::authenticate_user`) | Untrusted network -> enrolling users (no client cert yet) |
| Dev Plain TCP | `8087/tcp` | None (**disabled by default**) | None | Isolated loopback / lab only (`--insecure-tcp`) |
| Persistent Store | Local disk | OS filesystem permissions (`0750 otak:otak`) | Process UID (`otak`) | Host OS boundary |

## 2. Assets to Protect

1. **Server CA Private Key (`ca.p12`)**: Compromise allows minting arbitrary client certificates.
2. **User Credentials (`ServerStore` `users` table)**: Compromise allows unauthorized enrollment on port `8446`.
3. **Group Isolation**: CoT events and data packages belonging to one group must not leak to disjoint groups.
4. **Server Availability**: A slow, stalled, or malicious peer must not exhaust server memory or block healthy peers.
5. **Host Filesystem Integrity**: Maliciously crafted data package `.zip` uploads must not traverse paths (zip-slip) or corrupt state.

## 3. Threats & Mitigations

| Threat | Mitigation in `otakrs` | Automated Verification |
| --- | --- | --- |
| **T1: CA key theft from disk** | `ServerCa::generate_and_save` encrypts the CA private key at rest in PKCS#12 (`otak-pki`); wrong passphrase fails decryption. | `crates/otak-server-core/tests/enrollment.rs` |
| **T2: Identity spoofing during CSR enrollment** | `ServerCa::sign_client_csr` extracts the CSR subject `CN` and rejects any CSR whose `CN` does not strictly match the authenticated Basic username (HTTP `400`). Issued certs are scoped to `ClientAuth` EKU. | `crates/otak-server-core/tests/enrollment.rs` |
| **T3: Timing side-channel on password checks** | `ServerStore::authenticate_user` compares credentials in constant time using `subtle::ConstantTimeEq` and rejects inactive accounts. | `crates/otak-server-core/tests/core.rs`, `tests/security.rs` |
| **T4: Cross-group CoT leakage** | `CotRouter::route_from` checks `sender.groups.is_disjoint(&peer.groups)` before forwarding and never echoes back to the sender. | `crates/otak-server-core/tests/router.rs` |
| **T5: Slow-client memory exhaustion / head-of-line blocking** | `CotRouter` enforces a bounded per-client `mpsc` queue (`RouterConfig::max_client_queue`) using non-blocking `try_send` with configurable `SlowClientPolicy` (`DropNewest` or `Disconnect`). | `crates/otak-server-core/tests/router.rs` |
| **T6: Oversized framing / DoS on stream decoder** | `otak-proto::StreamDecoder` enforces strict frame size limits for both TAK v0 XML and TAK v1 varint-prefixed protobuf frames. | `crates/otak-proto/tests/frame.rs` |
| **T7: Zip-slip / tampered data package upload** | `/Marti/sync/missionupload` verifies the SHA-256 digest against the `hash` query parameter and validates the archive with `otak_datapkg::DataPackage::read_zip`, which rejects `..` and absolute paths. `PUT` is rejected with HTTP `405`. | `crates/otak-server-core/tests/marti.rs`, `tests/security.rs` |
| **T8: Accidental cleartext exposure** | Plain TCP port `8087` is disabled by default (`insecure_tcp_bind = ""` in `server.toml`) and requires explicit opt-in. | `packaging/compose/server.toml` |
| **T9: Container / host privilege escalation** | OCI image runs on `gcr.io/distroless/static-debian12:nonroot`; Compose sets `read_only: true`, `no-new-privileges:true`, `cap_drop: [ALL]`; systemd unit sets `User=otak`, `ProtectSystem=strict`, `NoNewPrivileges=yes`, empty `CapabilityBoundingSet`. | `xtask/src/main.rs` |

## 4. Residual Risks & Planned Hardening

- Password storage in `ServerStore` currently uses constant-time secret comparison; migrating to salted Argon2id hashes before production multi-tenant deployment is tracked for M8.
- Certificate revocation (CRL / OCSP) and per-IP enrollment rate limiting are planned for post-M3 hardening.

## 5. Web Auth, CSRF & Cross-Site WebSocket Threat Model (ADR-0012)

| Threat | Mitigation in `otakrs` | Automated Verification |
| --- | --- | --- |
| **T10: Unintended exposure of OAuth2 password grant** | `WebAuthConfig::allow_password_grant` defaults to `false`; `POST /oauth/token` returns HTTP `403` unless explicitly opted in. | `crates/otak-server-core/tests/web_auth.rs` |
| **T11: XSS token theft / CSRF cookie replay** | `POST /oauth/token` issues `Set-Cookie: access_token=<jwt>; HttpOnly; Secure; SameSite=Strict; Path=/`. HS256 signatures are verified in constant time via `subtle::ConstantTimeEq`. | `crates/otak-server-core/tests/web_auth.rs` |
| **T12: Cross-Site WebSocket Hijacking (CSWSH) on `/takproto/1`** | `GET /takproto/1` requires an exact `Origin` match against `WebAuthConfig::allowed_origins` (rejecting missing or unlisted origins with HTTP `403`) before upgrading the WebSocket. | `crates/otak-server-core/tests/web_auth.rs` |
