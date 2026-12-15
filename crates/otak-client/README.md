# otak-client

Runtime-agnostic TAK client state engine shared by terminal (`otak-tui`), desktop (`otak-map`), and WebAssembly (`otak-wasm`) clients.

`otak-client` has no `tokio` or OS networking dependencies and builds cleanly for `wasm32-unknown-unknown`.
