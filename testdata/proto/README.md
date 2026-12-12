# Protobuf and stream fixtures

Captured 2026-12-12 from the local TAK Server 5.9 RELEASE-24 lab (synthetic `OTAKRS-TEST-CA`, user `admin`, uid `otakrs-lab-1`, callsign `OTAKRS-LAB`). No real location, identity or credential is present.

| File | Direction | Contents |
|---|---|---|
| `takserver_59_greeting.xml` | server → client, v0 | `t-x-takp-v` offering version 1, with `TakServerVersionInfo` |
| `takserver_59_response.xml` | server → client, v0 | `t-x-takp-r` with `status="true"` |
| `takserver_59_reject.xml` | server → client, v0 | `t-x-takp-r` with `status="false"` for a version-2 request |
| `takserver_59_relay.bin` | server → client, v1 | One relayed position report frame (`0xBF` + varint + `TakMessage`) |

Reproduction: start the hardened containers with loopback-only publishing, connect to 8089 with the synthetic client certificate, send `takp-q` for version 1, then send the position frame on one connection and read the relay on another. See [Research: TAK capture lab](https://github.com/OpenHATOS/otakrs/wiki/Research-TAK-Capture-Lab) and [Interop Testing](https://github.com/OpenHATOS/otakrs/wiki/Interop-Testing). Raw captures stay local; only these sanitized files are committed.
