# ATAK-CIV Mesh Exchange Checklist and Result Record

Repeatable verification procedure for UDP multicast mesh interoperability between `otak` CLI and ATAK-CIV on a local test network (tracking issue #77).

## Environment Requirements

- Local Wi-Fi / LAN segment permitting IPv4 multicast (`239.2.3.1:6969` for SA, `224.10.10.1:17012` for mesh GeoChat).
- `otak` built from this repository (`cargo build --locked --release -p otak-cli`).
- Android device running ATAK-CIV with **Mesh Network** enabled (default SA group `239.2.3.1:6969`).
- Do **not** commit raw device captures, credentials, or real-world user coordinates.

## Repeatable Procedure

### 1. Loopback Baseline (Automated)
Verify two `otak mesh` processes discover each other on loopback:
```sh
cargo test --locked -p otak-cli --test cli two_mesh_cli_instances_see_each_other_on_loopback
```

### 2. Receive ATAK-CIV Self-SA in `otak`
1. Identify the host IPv4 interface on the test LAN (for example `192.168.1.50`).
2. Start `otak mesh` on the SA multicast group:
   ```sh
   otak mesh --join 239.2.3.1:6969 --interface 192.168.1.50 \
     --uid OTAK-CLI-1 --callsign OTAK-1 --lat 32.84069 --lon -83.63240 \
     --format line
   ```
3. Confirm ATAK-CIV's self-SA event (`a-f-G-U-C`) prints with the device's UID, callsign, and coordinates.

### 3. Verify `otak` Appears in ATAK-CIV
1. While `otak mesh` is running (v1 protobuf by default), confirm `OTAK-1` appears as a friendly ground unit on the ATAK-CIV map at `(32.84069, -83.63240)`.
2. Repeat with `--v0` to verify TAK Protocol v0 XML mesh interoperability.

### 4. One-Shot Marker Injection
Send a synthetic marker over mesh and verify ATAK-CIV displays it:
```sh
otak send --mesh 239.2.3.1:6969 --interface 192.168.1.50 --xml testdata/cot/atak_sa.xml
```

## Recorded Results

| Date | Commit | Peer / Version | Transport | Outcome | Notes |
|---|---|---|---|---|---|
| 2026-12-14 | `079b519` | `otak-cli` loopback pair | IPv4 multicast `239.2.3.1` (v1 & v0) | Pass | Verified via `two_mesh_cli_instances_see_each_other_on_loopback` and `otak-net` `tests/mesh.rs` (`v0`, `v1`, bare XML). |
| _TBD_ | _TBD_ | ATAK-CIV 5.9.x (Android) | LAN `239.2.3.1:6969` (v1 & v0) | Pending hardware run | Record device version, commit SHA, and sanitized outcome here after running steps 2–4 on a test Wi-Fi network. |
