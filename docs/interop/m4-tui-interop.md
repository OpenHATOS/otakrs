# M4 TUI Interop Record (`otak-tui`)

## 1. Automated CI Baseline (`otak-tui` + `otak-server-core`)

| Scenario | Test Coverage | Status |
| --- | --- | --- |
| Live contacts streamed from `CotRouter` (`otak-server-core`) rendered in `otak-tui` Contacts tab | `apps/otak-tui/tests/tui.rs::live_contacts_streamed_from_server_router` | Verified in CI |
| Five-view navigation (`Contacts`, `Markers`, `GeoChat`, `CoT Log`, `Connection`) and unread clearing | `apps/otak-tui/tests/tui.rs::renders_all_five_tabs_and_handles_navigation` | Verified in CI |
| Packaging assets (`Dockerfile.otak-tui`, `otak-tui.desktop`, `binstall`/`deb`/`rpm`/`AppImage`/`OCI` plans) | `xtask/src/main.rs` | Verified in CI |

## 2. TAK Server 5.9-RELEASE-24 Reference Run

- **Target server**: TAK Server `5.9-RELEASE-24` (port 8089 mTLS)
- **Checklist**:
  - [ ] Connect `otak-tui` over mTLS with enrolled PKCS#12 identity
  - [ ] Observe live ATAK/WinTAK SA contacts in the `1:Contacts` table
  - [ ] Observe markers in `2:Markers` and GeoChat messages in `3:GeoChat`
- **Result**: Pending lab run (no TAK Server instance in CI environment).
