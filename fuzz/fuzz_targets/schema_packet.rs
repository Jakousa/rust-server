#![no_main]

use bytes::BytesMut;
use libfuzzer_sys::fuzz_target;
use shardspan_schema::bitpack::{get_varint_u32, get_varint_u64, BitReader};
use shardspan_schema::ClientPacket;

fuzz_target!(|data: &[u8]| {
    // 1. Streaming frame decoder on arbitrary bytes.
    let mut frame_buf = BytesMut::from(data);
    while let Ok(Some(_packet)) = ClientPacket::decode_frame(&mut frame_buf) {}

    // 2. Standalone packet decoder.
    let _ = ClientPacket::decode(data);

    // 3. BitReader operations on arbitrary bitstreams.
    let mut reader = BitReader::new(data);
    let _ = reader.read_bool();
    let bit_count = data.first().copied().unwrap_or(0) as usize % 66;
    let _ = reader.read_bits(bit_count);
    let _ = reader.get_varint_u32();
    let _ = reader.get_varint_u64();
    let byte_len = data.get(1).copied().unwrap_or(0) as usize;
    let _ = reader.read_bytes(byte_len);

    // 4. Direct LEB128 varint decoders.
    let mut slice_u32 = data;
    let _ = get_varint_u32(&mut slice_u32);

    let mut slice_u64 = data;
    let _ = get_varint_u64(&mut slice_u64);
});
