#![no_main]
use libfuzzer_sys::fuzz_target;
use otak_proto::mesh_decode;

fuzz_target!(|data: &[u8]| {
    let _ = mesh_decode(data);
});
