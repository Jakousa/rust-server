#![no_main]

use libfuzzer_sys::fuzz_target;
use shardspan_plugin_voxel::{decode_rle, decode_rle_raw, encode_rle};

fuzz_target!(|data: &[u8]| {
    if let Ok(chunk) = decode_rle(data) {
        let _ = encode_rle(&chunk);
    }

    let _ = decode_rle_raw(data);
});
