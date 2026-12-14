# otak-net

Tokio transport for TAK `CoT` streams and UDP multicast mesh. Drives `otak-proto`'s `StreamDecoder`, negotiation state machine, and mesh datagram codec over plain TCP, TLS, mutual TLS, and IPv4 multicast, with optional exponential-backoff reconnection and `CoT` ping keepalive. Protocol parsing and framing stay in `otak-proto`.

See [Plan-M1-Transport-and-CLI](https://github.com/OpenHATOS/otakrs/wiki/Plan-M1-Transport-and-CLI).
