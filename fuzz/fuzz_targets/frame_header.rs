#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    if let Ok((metadata, audio_offset)) = udanme_flac::parse_metadata(input) {
        let _ = udanme_flac::scan_frame_header_candidates(
            &input[audio_offset..],
            metadata.stream_info(),
        );
    }
});
