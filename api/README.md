# API specifications

These files are the machine-readable contracts for otak-server's web services. The [Web Services](https://github.com/OpenHATOS/otakrs/wiki/Web-Services) wiki page explains them.

| File | Format | Contents |
|---|---|---|
| `openapi/marti-api.yaml` | OpenAPI 3.1 | The TAK Server–compatible Marti REST subset (version, enrollment, profiles, contacts, groups, data packages) |
| `openapi/otak-api.yaml` | OpenAPI 3.1 | `/oauth/token` (TAK-compatible) and the otakrs extensions under `/otak/api/v1` |
| `asyncapi/tak-streams.yaml` | AsyncAPI 3.1 | The `/takproto/1` WebSocket, CoT streams (TLS 8089, upstream `stcp` 8088, otakrs dev TCP 8087), and mesh multicast |

Each Marti operation records its upstream origin in `x-tak-source`, its otakrs milestone in `x-otak-milestone`, and `x-otak-verified: false` when its shape has not yet been confirmed against a captured response.

Run `just api` from the repository root to install the locked validators and check all three contracts.
