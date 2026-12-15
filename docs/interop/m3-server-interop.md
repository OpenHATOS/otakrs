# M3 Server Interop Records

This document tracks M3 server interoperability verification across `otakrs` automated suites and stock TAK clients.

> Note: Automated loopback and mTLS tests between `otakrs` components verify protocol, PKI, routing, and Marti contract behavior in CI, but do **not** substitute for native client runs against ATAK, iTAK, or WinTAK. External client rows remain marked `Pending lab run` until executed with authorized local client builds.

## 1. Automated CI Baseline (`otak-server-core` + `otak-cli` + `otak-marti`)

| Scenario | Test Coverage | Status |
| --- | --- | --- |
| Port 8446 enrollment (`tls/config`, `signClient/v2` JSON & XML, `tls/profile/enrollment`) | `crates/otak-server-core/tests/enrollment.rs`, `tests/security.rs` | Verified in CI |
| Enrolled cert -> Port 8089 mTLS stream + v1 negotiation + SA routing | `crates/otak-server-core/tests/router.rs`, `tests/security.rs`, `apps/otak-cli/tests/cli.rs` | Verified in CI |
| Group isolation (disjoint groups do not receive CoT) | `crates/otak-server-core/tests/router.rs` | Verified in CI |
| Slow-client backpressure (`DropNewest` and `Disconnect`) | `crates/otak-server-core/tests/router.rs` | Verified in CI |
| Marti version, contacts, groups, data package upload/query/download, `b-f-t-r` | `crates/otak-server-core/tests/marti.rs` | Verified in CI |
| Security regressions (zip-slip, SHA-256 mismatch, CN spoofing, inactive user) | `crates/otak-server-core/tests/security.rs` | Verified in CI |

## 2. ATAK-CIV Record

- **Target build**: ATAK-CIV 5.x (Android)
- **Control server**: TAK Server 5.9-RELEASE-24 (when available)
- **Checklist**:
  - [ ] Enroll over port 8446 using HTTP Basic credentials; verify `.p12` stored and truststore applied
  - [ ] Two-way SA exchange with `otak` CLI over port 8089 mTLS (TAK v1)
  - [ ] Data package upload (`POST /Marti/sync/missionupload`), `b-f-t-r` delivery, and download (`/Marti/sync/content`)
  - [ ] Reconnect after network drop without duplicate state
  - [ ] Group isolation verified across two accounts in disjoint groups
- **Result**: Pending lab run (no Android device / ATAK-CIV APK in CI environment).

## 3. iTAK Record

- **Target build**: iTAK (iOS)
- **Checklist**:
  - [ ] Import enrollment profile `.zip` (`GET /Marti/api/tls/profile/enrollment`)
  - [ ] Complete certificate enrollment and connect on port 8089 mTLS
  - [ ] Two-way SA exchange with `otak` CLI
  - [ ] Data package download via Marti sync
- **Result**: Pending lab run (requires iOS device).

## 4. WinTAK-CIV Reference Case (`#130`)

- **Target build**: WinTAK-CIV `5.9.0.139`
- **Control server**: TAK Server `5.9-RELEASE-24`
- **Checklist**:
  - [ ] Confirm WinTAK-CIV `5.9.0.139` build version string in `takv`
  - [ ] Enrollment over port 8446
  - [ ] Native position (SA) exchange
  - [ ] Map marker round trip
  - [ ] Data package transfer (`missionupload` / `missionquery` / `content`)
  - [ ] Reconnect after transport drop
  - [ ] Group isolation between disjoint groups
- **Result**: Pending lab run (requires Windows host with authorized WinTAK-CIV `5.9.0.139` artifact; `tak-gov/` artifacts are kept local and never committed).
