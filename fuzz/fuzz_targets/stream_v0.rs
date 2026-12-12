#![no_main]
use libfuzzer_sys::fuzz_target;
use otak_proto::{ProtocolVersion, StreamDecoder};

fuzz_target!(|data: &[u8]| {
    let mut decoder = StreamDecoder::new(ProtocolVersion::V0);
    for chunk in data.chunks(7) {
        decoder.push(chunk);
        let mut seen = 0;
        while let Some(payload) = decoder.next() {
            let _ = payload;
            seen += 1;
            assert!(seen < 64);
        }
    }
});
