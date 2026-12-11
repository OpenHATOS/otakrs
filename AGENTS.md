# Working on otakrs

- Run `just ci` before submitting changes. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup.
- Use the wiki [M0 plan](https://github.com/OpenHATOS/otakrs/wiki/Plan-M0-Core-Protocol) and [Standards](https://github.com/OpenHATOS/otakrs/wiki/Standards) for protocol work.
- Keep reusable libraries in `crates/` and applications in `apps/`. Keep protocol parsing and negotiation independent of network I/O.
- Pair wire behavior changes with regression tests and matching standards updates. Label fixture provenance and use only redistributable, sanitized data.
- Update the machine-readable contracts in `api/` when changing a corresponding HTTP or WebSocket interface.
- Keep local TAK downloads in the ignored `tak-gov/` directory.
