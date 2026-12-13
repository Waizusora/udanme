#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    // Keep STREAMINFO valid and constant so mutations concentrate on arbitrary
    // frame-header bytes instead of having to rediscover valid file metadata.
    let mut metadata_bytes = Vec::with_capacity(42);
    metadata_bytes.extend_from_slice(b"fLaC");
    metadata_bytes.extend_from_slice(&[0x80, 0, 0, 34]);
    let mut stream_info_bytes = [0u8; 34];
    stream_info_bytes[..2].copy_from_slice(&16u16.to_be_bytes());
    stream_info_bytes[2..4].copy_from_slice(&4096u16.to_be_bytes());
    let packed = (48_000u64 << 44) | (1u64 << 41) | (15u64 << 36);
    stream_info_bytes[10..18].copy_from_slice(&packed.to_be_bytes());
    metadata_bytes.extend_from_slice(&stream_info_bytes);

    let Ok((metadata, _audio_offset)) = udanme_flac::parse_metadata(&metadata_bytes) else {
        return;
    };
    let _ = udanme_flac::scan_frame_header_candidates(input, metadata.stream_info());
});
