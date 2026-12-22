//! FLAC metadata block parsing and STREAMINFO validation.

/// The mandatory STREAMINFO data describing a FLAC stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacStreamInfo {
    min_block_size: u16, max_block_size: u16, min_frame_size: u32, max_frame_size: u32,
    sample_rate: u32, channels: u8, bits_per_sample: u8, total_samples: u64, md5: [u8; 16],
}
impl FlacStreamInfo {
    /// Returns the minimum block size in samples per channel.
    #[must_use] pub const fn min_block_size(self) -> u16 { self.min_block_size }
    /// Returns the maximum block size in samples per channel.
    #[must_use] pub const fn max_block_size(self) -> u16 { self.max_block_size }
    /// Returns the minimum frame size in bytes, or zero when unknown.
    #[must_use] pub const fn min_frame_size(self) -> u32 { self.min_frame_size }
    /// Returns the maximum frame size in bytes, or zero when unknown.
    #[must_use] pub const fn max_frame_size(self) -> u32 { self.max_frame_size }
    /// Returns the sample rate in hertz.
    #[must_use] pub const fn sample_rate(self) -> u32 { self.sample_rate }
    /// Returns the number of channels.
    #[must_use] pub const fn channels(self) -> u8 { self.channels }
    /// Returns the number of bits per sample.
    #[must_use] pub const fn bits_per_sample(self) -> u8 { self.bits_per_sample }
    /// Returns the total number of samples per channel; zero means unknown.
    #[must_use] pub const fn total_samples(self) -> u64 { self.total_samples }
    /// Returns the MD5 signature of the decoded audio samples.
    #[must_use] pub const fn md5(self) -> [u8; 16] { self.md5 }
}

/// A seek point from a FLAC SEEKTABLE block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacSeekPoint { sample_number: u64, stream_offset: u64, frame_samples: u16 }
impl FlacSeekPoint {
    /// Returns the target sample number; u64::MAX denotes a placeholder.
    #[must_use] pub const fn sample_number(self) -> u64 { self.sample_number }
    /// Returns the byte offset from the first byte of the first frame.
    #[must_use] pub const fn stream_offset(self) -> u64 { self.stream_offset }
    /// Returns the sample count of the target frame.
    #[must_use] pub const fn frame_samples(self) -> u16 { self.frame_samples }
    /// Returns whether this is a placeholder seek point.
    #[must_use] pub const fn is_placeholder(self) -> bool { self.sample_number == u64::MAX }
}

/// One parsed Vorbis comment field, split at its first equals sign.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacVorbisComment { name: String, value: String }
impl FlacVorbisComment {
    /// Returns the case-preserving field name.
    #[must_use] pub fn name(&self) -> &str { &self.name }
    /// Returns the field value.
    #[must_use] pub fn value(&self) -> &str { &self.value }
}

/// Parsed FLAC metadata block payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FlacMetadataBlock {
    /// STREAMINFO block (always first and unique).
    StreamInfo(FlacStreamInfo),
    /// Padding bytes; all bytes are required to be zero.
    Padding {
        /// Number of padding bytes in the block.
        length: usize,
    },
    /// Application-specific payload with a four-byte identifier.
    Application {
        /// Four-byte application identifier.
        id: [u8; 4],
        /// Remaining application-defined bytes.
        data: Vec<u8>,
    },
    /// Ordered seek points.
    SeekTable(Vec<FlacSeekPoint>),
    /// UTF-8 vendor string and comment fields.
    VorbisComment {
        /// UTF-8 vendor string.
        vendor: String,
        /// Ordered Vorbis comment fields.
        comments: Vec<FlacVorbisComment>,
    },
    /// Parsed CUESHEET tracks and index points.
    CueSheet(FlacCueSheet),
    /// Parsed picture metadata and its image or URI payload.
    Picture(FlacPicture),
}
impl FlacMetadataBlock {
    /// Returns the numeric FLAC metadata block type.
    #[must_use]
    pub const fn kind(&self) -> u8 {
        match self { Self::StreamInfo(_) => 0, Self::Padding { .. } => 1,
            Self::Application { .. } => 2, Self::SeekTable(_) => 3,
            Self::VorbisComment { .. } => 4, Self::CueSheet(_) => 5, Self::Picture(_) => 6 }
    }
}

/// Parsed FLAC metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacMetadata { stream_info: FlacStreamInfo, blocks: Vec<FlacMetadataBlock> }
impl FlacMetadata {
    /// Returns the mandatory STREAMINFO block.
    #[must_use] pub const fn stream_info(&self) -> FlacStreamInfo { self.stream_info }
    /// Returns the number of metadata blocks, including STREAMINFO.
    #[must_use] pub fn metadata_blocks(&self) -> usize { self.blocks.len() }
    /// Returns all parsed metadata blocks in file order.
    #[must_use] pub fn blocks(&self) -> &[FlacMetadataBlock] { &self.blocks }
    /// Returns the first Vorbis comment block, if present.
    #[must_use]
    pub fn vorbis_comment(&self) -> Option<(&str, &[FlacVorbisComment])> {
        self.blocks.iter().find_map(|block| match block {
            FlacMetadataBlock::VorbisComment { vendor, comments } => Some((vendor.as_str(), comments.as_slice())),
            _ => None,
        })
    }
    /// Returns the first WAVEFORMATEXTENSIBLE_CHANNEL_MASK value, if present.
    ///
    /// The mask identifies speaker positions, not channel order. It may be
    /// zero or contain fewer set bits than the stream's channel count.
    #[must_use]
    pub fn channel_mask(&self) -> Option<u32> {
        self.vorbis_comment()?.1.iter().find_map(|comment| {
            comment.name.eq_ignore_ascii_case("WAVEFORMATEXTENSIBLE_CHANNEL_MASK")
                .then(|| parse_channel_mask_value(&comment.value))
                .flatten()
        })
    }
    /// Returns the seek table, if present.
    #[must_use]
    pub fn seek_table(&self) -> Option<&[FlacSeekPoint]> {
        self.blocks.iter().find_map(|block| match block {
            FlacMetadataBlock::SeekTable(points) => Some(points.as_slice()), _ => None,
        })
    }
}

/// Errors produced while parsing FLAC metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlacMetadataError {
    /// The input does not begin with the FLAC marker.
    InvalidMarker,
    /// A metadata header or payload is truncated.
    TruncatedMetadata,
    /// STREAMINFO is missing, misplaced, duplicated, or has the wrong length.
    InvalidStreamInfoBlock,
    /// A reserved metadata block type was encountered.
    ReservedBlockType,
    /// STREAMINFO contains values outside the format constraints.
    InvalidStreamInfo,
    /// A PADDING block contains a non-zero byte.
    InvalidPadding,
    /// An APPLICATION block is shorter than its four-byte identifier.
    InvalidApplication,
    /// A SEEKTABLE has invalid length, ordering, or duplicate sample points.
    InvalidSeekTable,
    /// More than one SEEKTABLE block was present.
    DuplicateSeekTable,
    /// A VORBIS_COMMENT block has invalid structure, text, or field syntax.
    InvalidVorbisComment,
    /// More than one VORBIS_COMMENT block was present.
    DuplicateVorbisComment,
    /// A WAVEFORMATEXTENSIBLE_CHANNEL_MASK field has an invalid hexadecimal value.
    InvalidChannelMask,
    /// A CUESHEET block has invalid fields or track/index structure.
    InvalidCueSheet,
    /// A PICTURE block has invalid lengths, text, or picture type.
    InvalidPicture,
    /// A singleton PICTURE type (1 or 2) occurs more than once.
    DuplicatePictureType,
}
impl core::fmt::Display for FlacMetadataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::InvalidMarker => "invalid FLAC marker", Self::TruncatedMetadata => "truncated FLAC metadata",
            Self::InvalidStreamInfoBlock => "invalid STREAMINFO block", Self::ReservedBlockType => "reserved metadata block type",
            Self::InvalidStreamInfo => "invalid STREAMINFO values", Self::InvalidPadding => "PADDING block contains non-zero data",
            Self::InvalidApplication => "invalid APPLICATION block", Self::InvalidSeekTable => "invalid SEEKTABLE block",
            Self::DuplicateSeekTable => "duplicate SEEKTABLE block", Self::InvalidVorbisComment => "invalid VORBIS_COMMENT block",
            Self::DuplicateVorbisComment => "duplicate VORBIS_COMMENT block",
            Self::InvalidChannelMask => "invalid WAVEFORMATEXTENSIBLE_CHANNEL_MASK value",
            Self::InvalidCueSheet => "invalid CUESHEET block",
            Self::InvalidPicture => "invalid PICTURE block",
            Self::DuplicatePictureType => "duplicate singleton PICTURE type",
        })
    }
}
impl std::error::Error for FlacMetadataError {}

/// Parses the FLAC marker and all metadata blocks.
///
/// STREAMINFO must be the first and only STREAMINFO block. PADDING,
/// APPLICATION, SEEKTABLE, VORBIS_COMMENT, CUESHEET, and PICTURE are
/// parsed and validated. Metadata types
/// 7 through 126 are reserved and rejected.
///
/// # Errors
/// Returns an error for malformed markers, truncated blocks, invalid known
/// metadata payloads, reserved block types, or invalid STREAMINFO data.
pub fn parse_metadata(input: &[u8]) -> Result<(FlacMetadata, usize), FlacMetadataError> {
    if input.get(..4) != Some(b"fLaC") { return Err(FlacMetadataError::InvalidMarker); }
    let mut offset = 4usize;
    let mut last = false;
    let mut stream_info = None;
    let mut blocks = Vec::new();
    let mut seen_seek_table = false;
    let mut seen_vorbis_comment = false;
    let mut seen_picture_icons = [false; 2];
    while !last {
        let header_end = offset.checked_add(4).ok_or(FlacMetadataError::TruncatedMetadata)?;
        let header = input.get(offset..header_end).ok_or(FlacMetadataError::TruncatedMetadata)?;
        last = header[0] & 0x80 != 0;
        let kind = header[0] & 0x7f;
        if kind >= 7 { return Err(FlacMetadataError::ReservedBlockType); }
        let length = (usize::from(header[1]) << 16) | (usize::from(header[2]) << 8) | usize::from(header[3]);
        let payload_end = header_end.checked_add(length).ok_or(FlacMetadataError::TruncatedMetadata)?;
        let payload = input.get(header_end..payload_end).ok_or(FlacMetadataError::TruncatedMetadata)?;
        if blocks.is_empty() && kind != 0 { return Err(FlacMetadataError::InvalidStreamInfoBlock); }
        let block = match kind {
            0 => {
                if !blocks.is_empty() || length != 34 { return Err(FlacMetadataError::InvalidStreamInfoBlock); }
                let info = parse_stream_info(payload)?;
                stream_info = Some(info);
                FlacMetadataBlock::StreamInfo(info)
            }
            1 => {
                if payload.iter().any(|byte| *byte != 0) { return Err(FlacMetadataError::InvalidPadding); }
                FlacMetadataBlock::Padding { length }
            }
            2 => {
                if payload.len() < 4 { return Err(FlacMetadataError::InvalidApplication); }
                FlacMetadataBlock::Application {
                    id: payload[..4].try_into().expect("checked application identifier length"),
                    data: payload[4..].to_vec(),
                }
            }
            3 => {
                if seen_seek_table { return Err(FlacMetadataError::DuplicateSeekTable); }
                seen_seek_table = true;
                FlacMetadataBlock::SeekTable(parse_seek_table(payload)?)
            }
            4 => {
                if seen_vorbis_comment { return Err(FlacMetadataError::DuplicateVorbisComment); }
                seen_vorbis_comment = true;
                let (vendor, comments) = parse_vorbis_comment(payload)?;
                for comment in &comments {
                    if comment.name.eq_ignore_ascii_case("WAVEFORMATEXTENSIBLE_CHANNEL_MASK")
                        && parse_channel_mask_value(&comment.value).is_none()
                    {
                        return Err(FlacMetadataError::InvalidChannelMask);
                    }
                }
                FlacMetadataBlock::VorbisComment { vendor, comments }
            }
            5 => FlacMetadataBlock::CueSheet(parse_cuesheet(payload)?),
            6 => {
                let picture = parse_picture(payload)?;
                if (1..=2).contains(&picture.picture_type) {
                    let slot = usize::try_from(picture.picture_type - 1).expect("picture type index");
                    if seen_picture_icons[slot] { return Err(FlacMetadataError::DuplicatePictureType); }
                    seen_picture_icons[slot] = true;
                }
                FlacMetadataBlock::Picture(picture)
            },
            _ => return Err(FlacMetadataError::ReservedBlockType),
        };
        blocks.push(block);
        offset = payload_end;
    }
    Ok((FlacMetadata {
        stream_info: stream_info.ok_or(FlacMetadataError::InvalidStreamInfoBlock)?,
        blocks,
    }, offset))
}


/// Parsed CUESHEET index point.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacCueSheetIndex { offset: u64, number: u8 }
impl FlacCueSheetIndex {
    /// Sample offset relative to the containing track.
    #[must_use] pub const fn offset(self) -> u64 { self.offset }
    /// Index number.
    #[must_use] pub const fn number(self) -> u8 { self.number }
}
/// Parsed CUESHEET track.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacCueSheetTrack { offset: u64, number: u8, is_audio: bool, pre_emphasis: bool, isrc: [u8;12], indices: Vec<FlacCueSheetIndex> }
impl FlacCueSheetTrack {
    /// First-index sample offset from the audio stream start.
    #[must_use] pub const fn offset(&self) -> u64 { self.offset }
    /// Track number (170 or 255 for lead-out).
    #[must_use] pub const fn number(&self) -> u8 { self.number }
    /// Whether the track contains audio.
    #[must_use] pub const fn is_audio(&self) -> bool { self.is_audio }
    /// Pre-emphasis flag.
    #[must_use] pub const fn pre_emphasis(&self) -> bool { self.pre_emphasis }
    /// Twelve-byte ISRC, all zeroes when absent.
    #[must_use] pub const fn isrc(&self) -> [u8;12] { self.isrc }
    /// Ordered index points.
    #[must_use] pub fn indices(&self) -> &[FlacCueSheetIndex] { &self.indices }
}
/// Parsed CUESHEET metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacCueSheet { media_catalog_number: String, lead_in_samples: u64, is_cd: bool, tracks: Vec<FlacCueSheetTrack> }
impl FlacCueSheet {
    /// Media catalog number without zero padding.
    #[must_use] pub fn media_catalog_number(&self) -> &str { &self.media_catalog_number }
    /// Lead-in length in samples.
    #[must_use] pub const fn lead_in_samples(&self) -> u64 { self.lead_in_samples }
    /// Whether this is a CD-DA cuesheet.
    #[must_use] pub const fn is_cd(&self) -> bool { self.is_cd }
    /// Tracks in order, with lead-out last.
    #[must_use] pub fn tracks(&self) -> &[FlacCueSheetTrack] { &self.tracks }
}
/// Parsed PICTURE metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlacPicture { picture_type: u32, media_type: String, description: String, width: u32, height: u32, color_depth: u32, colors: u32, data: Vec<u8> }
impl FlacPicture {
    /// Picture type (0 through 20).
    #[must_use] pub const fn picture_type(&self) -> u32 { self.picture_type }
    /// Media type or URI marker.
    #[must_use] pub fn media_type(&self) -> &str { &self.media_type }
    /// UTF-8 description.
    #[must_use] pub fn description(&self) -> &str { &self.description }
    /// Informational width in pixels.
    #[must_use] pub const fn width(&self) -> u32 { self.width }
    /// Informational height in pixels.
    #[must_use] pub const fn height(&self) -> u32 { self.height }
    /// Informational color depth.
    #[must_use] pub const fn color_depth(&self) -> u32 { self.color_depth }
    /// Informational indexed-color count.
    #[must_use] pub const fn colors(&self) -> u32 { self.colors }
    /// Original image or URI payload.
    #[must_use] pub fn data(&self) -> &[u8] { &self.data }
    /// Whether the payload is a URI rather than image data.
    #[must_use] pub fn is_uri(&self) -> bool { self.media_type == "-->" }
}

fn parse_cuesheet(data: &[u8]) -> Result<FlacCueSheet, FlacMetadataError> {
    const HEADER: usize = 396;
    if data.len() < HEADER { return Err(FlacMetadataError::InvalidCueSheet); }
    let catalog = &data[..128];
    let catalog_len = catalog.iter().position(|b| *b == 0).unwrap_or(128);
    if catalog[catalog_len..].iter().any(|b| *b != 0) || !catalog[..catalog_len].iter().all(|b| (0x20..=0x7e).contains(b)) {
        return Err(FlacMetadataError::InvalidCueSheet);
    }
    let lead_in = u64::from_be_bytes(data[128..136].try_into().expect("fixed field"));
    if data[136] & 0x7f != 0 || data[137..395].iter().any(|b| *b != 0) { return Err(FlacMetadataError::InvalidCueSheet); }
    let is_cd = data[136] & 0x80 != 0;
    if is_cd && (lead_in < 88_200 || catalog_len != 13 || !catalog[..13].iter().all(u8::is_ascii_digit)) {
        return Err(FlacMetadataError::InvalidCueSheet);
    }
    let count = usize::from(data[395]);
    if count == 0 || (is_cd && count > 100) { return Err(FlacMetadataError::InvalidCueSheet); }
    let mut cursor = HEADER;
    let mut tracks = Vec::with_capacity(count);
    let mut seen = [false; 256];
    for n in 0..count {
        let end = cursor.checked_add(36).ok_or(FlacMetadataError::InvalidCueSheet)?;
        let raw = data.get(cursor..end).ok_or(FlacMetadataError::InvalidCueSheet)?;
        let offset = u64::from_be_bytes(raw[..8].try_into().expect("track offset"));
        let number = raw[8];
        let isrc: [u8;12] = raw[9..21].try_into().expect("ISRC");
        let flags = raw[21];
        if number == 0 || seen[usize::from(number)] || flags & 0x3f != 0 || raw[22..35].iter().any(|b| *b != 0)
            || (!isrc.iter().all(|b| *b == 0) && !isrc.iter().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())) {
            return Err(FlacMetadataError::InvalidCueSheet);
        }
        seen[usize::from(number)] = true;
        let indices_count = usize::from(raw[35]);
        let lead_out = n + 1 == count;
        if lead_out {
            if indices_count != 0 || number != if is_cd { 170 } else { 255 } { return Err(FlacMetadataError::InvalidCueSheet); }
        } else if indices_count == 0 || (is_cd && (!(1..=99).contains(&number) || indices_count > 100)) {
            return Err(FlacMetadataError::InvalidCueSheet);
        }
        if is_cd && offset % 588 != 0 { return Err(FlacMetadataError::InvalidCueSheet); }
        cursor = end;
        let mut indices = Vec::with_capacity(indices_count);
        let mut previous: Option<u8> = None;
        for i in 0..indices_count {
            let end = cursor.checked_add(12).ok_or(FlacMetadataError::InvalidCueSheet)?;
            let item = data.get(cursor..end).ok_or(FlacMetadataError::InvalidCueSheet)?;
            let index_offset = u64::from_be_bytes(item[..8].try_into().expect("index offset"));
            let index_number = item[8];
            if item[9..12].iter().any(|b| *b != 0)
                || (is_cd && ((i == 0 && index_number > 1)
                    || (i > 0 && previous.map(|p| p.saturating_add(1)) != Some(index_number))
                    || index_offset % 588 != 0)) {
                return Err(FlacMetadataError::InvalidCueSheet);
            }
            previous = Some(index_number);
            indices.push(FlacCueSheetIndex { offset: index_offset, number: index_number });
            cursor = end;
        }
        tracks.push(FlacCueSheetTrack { offset, number, is_audio: flags & 0x80 == 0, pre_emphasis: flags & 0x40 != 0, isrc, indices });
    }
    if cursor != data.len() { return Err(FlacMetadataError::InvalidCueSheet); }
    Ok(FlacCueSheet { media_catalog_number: String::from_utf8(catalog[..catalog_len].to_vec()).map_err(|_| FlacMetadataError::InvalidCueSheet)?, lead_in_samples: lead_in, is_cd, tracks })
}
fn is_mime_token(value: &[u8]) -> bool {
    !value.is_empty()
        && value.iter().all(|byte| {
            (0x21..=0x7e).contains(byte)
                && ![40, 41, 60, 62, 64, 44, 59, 58, 92, 34, 47, 91, 93, 63, 61]
                    .contains(byte)
        })
}

fn valid_picture_media_type(media: &[u8]) -> bool {
    if media == b"-->" {
        return true;
    }
    if !media.iter().all(|byte| (0x20..=0x7e).contains(byte)) {
        return false;
    }

    let essence_end = media.iter().position(|byte| *byte == b';').unwrap_or(media.len());
    let essence = trim_ascii_spaces(&media[..essence_end]);
    let Some(slash) = essence.iter().position(|byte| *byte == b'/') else {
        return false;
    };
    if essence[slash + 1..].contains(&b'/')
        || !is_mime_token(&essence[..slash])
        || !is_mime_token(&essence[slash + 1..])
    {
        return false;
    }

    let mut cursor = essence_end;
    while cursor < media.len() {
        if media[cursor] != b';' {
            return false;
        }
        cursor += 1;
        while media.get(cursor) == Some(&b' ') {
            cursor += 1;
        }

        let name_start = cursor;
        while cursor < media.len()
            && media[cursor] != b'='
            && media[cursor] != b';'
            && media[cursor] != b' '
        {
            cursor += 1;
        }
        if !is_mime_token(&media[name_start..cursor]) {
            return false;
        }
        while media.get(cursor) == Some(&b' ') {
            cursor += 1;
        }
        if media.get(cursor) != Some(&b'=') {
            return false;
        }
        cursor += 1;
        while media.get(cursor) == Some(&b' ') {
            cursor += 1;
        }

        if media.get(cursor) == Some(&b'"') {
            cursor += 1;
            let mut closed = false;
            while cursor < media.len() {
                match media[cursor] {
                    b'"' => {
                        cursor += 1;
                        closed = true;
                        break;
                    }
                    b'\\' => {
                        cursor += 1;
                        if !media.get(cursor).is_some_and(|byte| (0x20..=0x7e).contains(byte)) {
                            return false;
                        }
                        cursor += 1;
                    }
                    byte if (0x20..=0x7e).contains(&byte) => cursor += 1,
                    _ => return false,
                }
            }
            if !closed {
                return false;
            }
        } else {
            let value_start = cursor;
            while cursor < media.len() && media[cursor] != b';' {
                cursor += 1;
            }
            if !is_mime_token(trim_ascii_spaces(&media[value_start..cursor])) {
                return false;
            }
        }

        while media.get(cursor) == Some(&b' ') {
            cursor += 1;
        }
        if cursor < media.len() && media[cursor] != b';' {
            return false;
        }
    }
    true
}

fn trim_ascii_spaces(mut value: &[u8]) -> &[u8] {
    while value.first() == Some(&b' ') {
        value = &value[1..];
    }
    while value.last() == Some(&b' ') {
        value = &value[..value.len() - 1];
    }
    value
}

fn parse_picture(data: &[u8]) -> Result<FlacPicture, FlacMetadataError> {
    let mut p = 0usize;
    let picture_type = read_be_u32(data, &mut p)?;
    if picture_type > 20 { return Err(FlacMetadataError::InvalidPicture); }
    let media_len = read_be_u32(data, &mut p)?;
    let media = take_be(data, &mut p, media_len)?;
    if !valid_picture_media_type(media) { return Err(FlacMetadataError::InvalidPicture); }
    let media_type = core::str::from_utf8(media).map_err(|_| FlacMetadataError::InvalidPicture)?.to_owned();
    let desc_len = read_be_u32(data, &mut p)?;
    let desc = core::str::from_utf8(take_be(data, &mut p, desc_len)?).map_err(|_| FlacMetadataError::InvalidPicture)?.to_owned();
    let width = read_be_u32(data, &mut p)?;
    let height = read_be_u32(data, &mut p)?;
    let color_depth = read_be_u32(data, &mut p)?;
    let colors = read_be_u32(data, &mut p)?;
    let payload_len = read_be_u32(data, &mut p)?;
    let payload = take_be(data, &mut p, payload_len)?.to_vec();
    if p != data.len() { return Err(FlacMetadataError::InvalidPicture); }
    Ok(FlacPicture { picture_type, media_type, description: desc, width, height, color_depth, colors, data: payload })
}
fn read_be_u32(data: &[u8], p: &mut usize) -> Result<u32, FlacMetadataError> {
    Ok(u32::from_be_bytes(take_be(data, p, 4)?.try_into().expect("u32")))
}
fn take_be<'a>(data: &'a [u8], p: &mut usize, len: u32) -> Result<&'a [u8], FlacMetadataError> {
    let len = usize::try_from(len).map_err(|_| FlacMetadataError::InvalidPicture)?;
    let end = p.checked_add(len).ok_or(FlacMetadataError::InvalidPicture)?;
    let out = data.get(*p..end).ok_or(FlacMetadataError::InvalidPicture)?;
    *p = end; Ok(out)
}

fn parse_seek_table(data: &[u8]) -> Result<Vec<FlacSeekPoint>, FlacMetadataError> {
    if data.len() % 18 != 0 { return Err(FlacMetadataError::InvalidSeekTable); }
    let mut points = Vec::with_capacity(data.len() / 18);
    let mut previous_sample = None;
    let mut placeholders_started = false;
    for entry in data.chunks_exact(18) {
        let sample_number = u64::from_be_bytes(entry[..8].try_into().expect("fixed seek point"));
        let stream_offset = u64::from_be_bytes(entry[8..16].try_into().expect("fixed seek point"));
        let frame_samples = u16::from_be_bytes([entry[16], entry[17]]);
        if sample_number == u64::MAX { placeholders_started = true; }
        else {
            if placeholders_started || previous_sample.is_some_and(|prev| sample_number <= prev) {
                return Err(FlacMetadataError::InvalidSeekTable);
            }
            previous_sample = Some(sample_number);
        }
        points.push(FlacSeekPoint { sample_number, stream_offset, frame_samples });
    }
    Ok(points)
}

fn parse_channel_mask_value(value: &str) -> Option<u32> {
    let bytes = value.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'0' || !matches!(bytes[1], b'x' | b'X') {
        return None;
    }
    let digits = &value[2..];
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    // RFC 9639 permits zero-padding. Bound the significant value to the
    // 32-bit channel-mask width without rejecting extra leading zeroes.
    let significant = digits.trim_start_matches('0');
    if significant.len() > 8 {
        return None;
    }
    if significant.is_empty() {
        return Some(0);
    }
    u32::from_str_radix(significant, 16).ok()
}

fn parse_vorbis_comment(data: &[u8]) -> Result<(String, Vec<FlacVorbisComment>), FlacMetadataError> {
    let mut cursor = 0usize;
    let vendor_length = read_le_u32(data, &mut cursor)?;
    let vendor_bytes = take(data, &mut cursor, vendor_length)?;
    let vendor = core::str::from_utf8(vendor_bytes).map_err(|_| FlacMetadataError::InvalidVorbisComment)?.to_owned();
    let comment_count = read_le_u32(data, &mut cursor)?;
    let remaining = data.len().saturating_sub(cursor);
    if u64::from(comment_count) > (remaining / 4) as u64 {
        return Err(FlacMetadataError::InvalidVorbisComment);
    }
    let mut comments = Vec::with_capacity(comment_count as usize);
    for _ in 0..comment_count {
        let field_length = read_le_u32(data, &mut cursor)?;
        let field_bytes = take(data, &mut cursor, field_length)?;
        let field = core::str::from_utf8(field_bytes).map_err(|_| FlacMetadataError::InvalidVorbisComment)?;
        let (name, value) = field.split_once('=').ok_or(FlacMetadataError::InvalidVorbisComment)?;
        if name.is_empty() || !name.bytes().all(|b| (0x20..=0x7e).contains(&b) && b != b'=') {
            return Err(FlacMetadataError::InvalidVorbisComment);
        }
        comments.push(FlacVorbisComment { name: name.to_owned(), value: value.to_owned() });
    }
    if cursor != data.len() { return Err(FlacMetadataError::InvalidVorbisComment); }
    Ok((vendor, comments))
}
fn read_le_u32(data: &[u8], cursor: &mut usize) -> Result<u32, FlacMetadataError> {
    let bytes = take(data, cursor, 4)?;
    Ok(u32::from_le_bytes(bytes.try_into().expect("four-byte integer")))
}
fn take<'a>(data: &'a [u8], cursor: &mut usize, length: u32) -> Result<&'a [u8], FlacMetadataError> {
    let length = usize::try_from(length).map_err(|_| FlacMetadataError::InvalidVorbisComment)?;
    let end = cursor.checked_add(length).ok_or(FlacMetadataError::InvalidVorbisComment)?;
    let result = data.get(*cursor..end).ok_or(FlacMetadataError::InvalidVorbisComment)?;
    *cursor = end;
    Ok(result)
}

fn parse_stream_info(data: &[u8]) -> Result<FlacStreamInfo, FlacMetadataError> {
    if data.len() != 34 {
        return Err(FlacMetadataError::InvalidStreamInfoBlock);
    }

    let min_block_size = u16::from_be_bytes([data[0], data[1]]);
    let max_block_size = u16::from_be_bytes([data[2], data[3]]);
    let min_frame_size = (u32::from(data[4]) << 16)
        | (u32::from(data[5]) << 8)
        | u32::from(data[6]);
    let max_frame_size = (u32::from(data[7]) << 16)
        | (u32::from(data[8]) << 8)
        | u32::from(data[9]);
    let packed = u64::from_be_bytes(data[10..18].try_into().expect("checked STREAMINFO length"));
    let sample_rate = ((packed >> 44) & 0x0f_ffff) as u32;
    let channels = (((packed >> 41) & 0x07) + 1) as u8;
    let bits_per_sample = (((packed >> 36) & 0x1f) + 1) as u8;
    let total_samples = packed & 0x0f_ffff_ffff;

    if min_block_size < 16
        || max_block_size < min_block_size
        || sample_rate > 1_048_575
        || !(4..=32).contains(&bits_per_sample)
        || (min_frame_size != 0 && max_frame_size != 0 && min_frame_size > max_frame_size)
    {
        return Err(FlacMetadataError::InvalidStreamInfo);
    }

    let mut md5 = [0; 16];
    md5.copy_from_slice(&data[18..34]);

    Ok(FlacStreamInfo {
        min_block_size,
        max_block_size,
        min_frame_size,
        max_frame_size,
        sample_rate,
        channels,
        bits_per_sample,
        total_samples,
        md5,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info_payload() -> [u8; 34] {
        info_payload_with_channels(2)
    }

    fn info_payload_with_channels(channels: u8) -> [u8; 34] {
        let mut data = [0u8; 34];
        data[..2].copy_from_slice(&16u16.to_be_bytes());
        data[2..4].copy_from_slice(&4096u16.to_be_bytes());
        let packed = (48_000u64 << 44)
            | (u64::from(channels - 1) << 41)
            | (15u64 << 36)
            | 96_000;
        data[10..18].copy_from_slice(&packed.to_be_bytes());
        data
    }

    fn file(extra: &[(u8, Vec<u8>)]) -> Vec<u8> {
        file_with_channels(extra, 2)
    }

    fn file_with_channels(extra: &[(u8, Vec<u8>)], channels: u8) -> Vec<u8> {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[if extra.is_empty() { 0x80 } else { 0 }, 0, 0, 34]);
        bytes.extend_from_slice(&info_payload_with_channels(channels));
        for (index, (kind, payload)) in extra.iter().enumerate() {
            let length = payload.len();
            bytes.extend_from_slice(&[
                (if index + 1 == extra.len() { 0x80 } else { 0 }) | *kind,
                (length >> 16) as u8, (length >> 8) as u8, length as u8,
            ]);
            bytes.extend_from_slice(payload);
        }
        bytes
    }

    fn put_string(value: &[u8], output: &mut Vec<u8>) {
        output.extend_from_slice(&(value.len() as u32).to_le_bytes());
        output.extend_from_slice(value);
    }

    fn comments() -> Vec<u8> {
        let mut data = Vec::new();
        put_string(b"encoder", &mut data);
        data.extend_from_slice(&2u32.to_le_bytes());
        put_string(b"TITLE=Example", &mut data);
        put_string("ARTIST=Åudio".as_bytes(), &mut data);
        data
    }

    #[test]
    fn parses_streaminfo_and_block_order() {
        let bytes = file(&[(1, vec![0, 0]), (2, [b"TEST".as_slice(), &[1, 2]].concat())]);
        let (metadata, offset) = parse_metadata(&bytes).unwrap();
        assert_eq!(offset, bytes.len());
        assert_eq!(metadata.stream_info().sample_rate(), 48_000);
        assert_eq!(metadata.metadata_blocks(), 3);
        assert_eq!(metadata.blocks()[1], FlacMetadataBlock::Padding { length: 2 });
        assert_eq!(metadata.blocks()[2], FlacMetadataBlock::Application {
            id: *b"TEST", data: vec![1, 2],
        });
    }

    #[test]
    fn accepts_zero_sample_rate_for_non_audio_streaminfo() {
        let mut bytes = file(&[]);
        let packed = (1u64 << 41) | (15u64 << 36) | 96_000;
        bytes[18..26].copy_from_slice(&packed.to_be_bytes());

        let (metadata, offset) = parse_metadata(&bytes).unwrap();
        assert_eq!(metadata.stream_info().sample_rate(), 0);
        assert_eq!(metadata.stream_info().channels(), 2);
        assert_eq!(offset, bytes.len());
    }

    #[test]
    fn accepts_streaminfo_sample_rates_above_legacy_limit_and_at_20_bit_maximum() {
        for sample_rate in [655_351u32, 1_048_575] {
            let mut bytes = file(&[]);
            let packed = (u64::from(sample_rate) << 44)
                | (1u64 << 41)
                | (15u64 << 36)
                | 96_000;
            bytes[18..26].copy_from_slice(&packed.to_be_bytes());

            let (metadata, offset) = parse_metadata(&bytes).unwrap();
            assert_eq!(metadata.stream_info().sample_rate(), sample_rate);
            assert_eq!(offset, bytes.len());
        }
    }

    #[test]
    fn streaminfo_accepts_block_and_bit_depth_boundaries() {
        let mut bytes = file(&[]);
        bytes[8..10].copy_from_slice(&16u16.to_be_bytes());
        bytes[10..12].copy_from_slice(&u16::MAX.to_be_bytes());
        let packed = (48_000u64 << 44) | (7u64 << 41) | (31u64 << 36);
        bytes[18..26].copy_from_slice(&packed.to_be_bytes());

        let (metadata, _) = parse_metadata(&bytes).unwrap();
        assert_eq!(metadata.stream_info().min_block_size(), 16);
        assert_eq!(metadata.stream_info().max_block_size(), u16::MAX);
        assert_eq!(metadata.stream_info().channels(), 8);
        assert_eq!(metadata.stream_info().bits_per_sample(), 32);
    }

    #[test]
    fn streaminfo_rejects_invalid_block_size_bit_depth_and_frame_size_bounds() {
        let mut cases = Vec::new();

        let mut min_block_too_small = file(&[]);
        min_block_too_small[8..10].copy_from_slice(&15u16.to_be_bytes());
        cases.push(min_block_too_small);

        let mut max_block_below_min = file(&[]);
        max_block_below_min[8..10].copy_from_slice(&1024u16.to_be_bytes());
        max_block_below_min[10..12].copy_from_slice(&512u16.to_be_bytes());
        cases.push(max_block_below_min);

        let mut invalid_bit_depth = file(&[]);
        let packed = (48_000u64 << 44) | (1u64 << 41) | (2u64 << 36);
        invalid_bit_depth[18..26].copy_from_slice(&packed.to_be_bytes());
        cases.push(invalid_bit_depth);

        let mut invalid_frame_bounds = file(&[]);
        invalid_frame_bounds[12..15].copy_from_slice(&100u32.to_be_bytes()[1..]);
        invalid_frame_bounds[15..18].copy_from_slice(&99u32.to_be_bytes()[1..]);
        cases.push(invalid_frame_bounds);

        for (index, bytes) in cases.iter().enumerate() {
            assert_eq!(
                parse_metadata(bytes).err(),
                Some(FlacMetadataError::InvalidStreamInfo),
                "invalid STREAMINFO case {index} must be rejected"
            );
        }
    }

    #[test]
    fn streaminfo_zero_frame_size_fields_mean_unknown() {
        let mut bytes = file(&[]);
        bytes[12..18].fill(0);
        let (metadata, _) = parse_metadata(&bytes).unwrap();
        assert_eq!(metadata.stream_info().min_frame_size(), 0);
        assert_eq!(metadata.stream_info().max_frame_size(), 0);
    }

    fn channel_mask_comment(name: &[u8], value: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        put_string(b"encoder", &mut data);
        data.extend_from_slice(&1u32.to_le_bytes());
        let mut field = name.to_vec();
        field.push(b'=');
        field.extend_from_slice(value);
        put_string(&field, &mut data);
        data
    }

    #[test]
    fn channel_mask_is_case_insensitive_and_accepts_zero_padding() {
        for (name, value, expected) in [
            (b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK".as_slice(), b"0x0008".as_slice(), 8u32),
            (b"waveformatextensible_channel_mask".as_slice(), b"0X5003".as_slice(), 0x5003),
            (b"WaveFormatExtensible_Channel_Mask".as_slice(), b"0x00000000".as_slice(), 0),
        ] {
            let (metadata, _) = parse_metadata(&file(&[(4, channel_mask_comment(name, value))])).unwrap();
            assert_eq!(metadata.channel_mask(), Some(expected));
        }
    }

    #[test]
    fn channel_mask_may_be_zero_or_cover_fewer_speakers_than_audio_channels() {
        for (mask, expected) in [(b"0x0".as_slice(), 0u32), (b"0x3".as_slice(), 3u32)] {
            let (metadata, _) = parse_metadata(&file_with_channels(
                &[(4, channel_mask_comment(b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK", mask))],
                4,
            )).unwrap();
            assert_eq!(metadata.stream_info().channels(), 4);
            assert_eq!(metadata.channel_mask(), Some(expected));
        }
    }

    #[test]
    fn channel_mask_accepts_unbounded_zero_padding_within_metadata_limits() {
        for value in [
            "0x0000000000000008",
            "0X00000000000000000000000000000000",
            "0x0000000000005003",
        ] {
            let (metadata, _) = parse_metadata(&file(&[(
                4,
                channel_mask_comment(b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK", value.as_bytes()),
            )])).unwrap();
            let expected = if value.ends_with('8') { 8 } else if value.ends_with("5003") { 0x5003 } else { 0 };
            assert_eq!(metadata.channel_mask(), Some(expected), "{value}");
        }
    }

    #[test]
    fn rejects_channel_masks_wider_than_32_significant_bits() {
        for value in ["0x100000000", "0x0000000100000000"] {
            assert_eq!(
                parse_metadata(&file(&[(
                    4,
                    channel_mask_comment(b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK", value.as_bytes()),
                )])).err(),
                Some(FlacMetadataError::InvalidChannelMask),
                "{value}"
            );
        }
    }

    #[test]
    fn rejects_malformed_channel_mask_values() {
        for value in [
            b"".as_slice(), b"0".as_slice(), b"0x".as_slice(), b"0xG".as_slice(),
            b"0x3 ".as_slice(), b" 0x3".as_slice(), b"0x100000000".as_slice(),
        ] {
            assert_eq!(
                parse_metadata(&file(&[(4, channel_mask_comment(b"WAVEFORMATEXTENSIBLE_CHANNEL_MASK", value))])).err(),
                Some(FlacMetadataError::InvalidChannelMask),
                "malformed channel mask {value:?} must be rejected"
            );
        }
    }

    #[test]
    fn parses_utf8_vorbis_comment_fields() {
        let (metadata, _) = parse_metadata(&file(&[(4, comments())])).unwrap();
        let (vendor, fields) = metadata.vorbis_comment().unwrap();
        assert_eq!(vendor, "encoder");
        assert_eq!((fields[0].name(), fields[0].value()), ("TITLE", "Example"));
        assert_eq!((fields[1].name(), fields[1].value()), ("ARTIST", "Åudio"));
    }

    #[test]
    fn vorbis_comment_accepts_printable_ascii_name_upper_bound() {
        let mut payload = Vec::new();
        put_string(b"vendor", &mut payload);
        payload.extend_from_slice(&1u32.to_le_bytes());
        put_string(b"TAG~=value=with=equals", &mut payload);

        let (metadata, _) = parse_metadata(&file(&[(4, payload)])).unwrap();
        let (_, fields) = metadata.vorbis_comment().unwrap();
        assert_eq!(fields[0].name(), "TAG~");
        assert_eq!(fields[0].value(), "value=with=equals");
    }

    #[test]
    fn vorbis_comment_rejects_non_printable_field_names() {
        let mut payload = Vec::new();
        put_string(b"vendor", &mut payload);
        payload.extend_from_slice(&1u32.to_le_bytes());
        put_string(b"TA\tG=value", &mut payload);

        assert_eq!(
            parse_metadata(&file(&[(4, payload)])).err(),
            Some(FlacMetadataError::InvalidVorbisComment)
        );
    }

    #[test]
    fn parses_seek_table_and_placeholders() {
        let mut seek = Vec::new();
        for sample in [0u64, 1024, u64::MAX] {
            seek.extend_from_slice(&sample.to_be_bytes());
            seek.extend_from_slice(&0u64.to_be_bytes());
            seek.extend_from_slice(&16u16.to_be_bytes());
        }
        let (metadata, _) = parse_metadata(&file(&[(3, seek)])).unwrap();
        let points = metadata.seek_table().unwrap();
        assert_eq!(points.len(), 3);
        assert_eq!(points[1].sample_number(), 1024);
        assert!(points[2].is_placeholder());
    }

    #[test]
    fn seek_table_placeholders_allow_undefined_fields_and_repeat_at_end() {
        let mut seek = Vec::new();
        for (sample, offset, frame_samples) in [
            (0u64, 12u64, 512u16),
            (1024, 4096, 1024),
            (u64::MAX, u64::MAX, u16::MAX),
            (u64::MAX, 0xfeed_beef, 0),
        ] {
            seek.extend_from_slice(&sample.to_be_bytes());
            seek.extend_from_slice(&offset.to_be_bytes());
            seek.extend_from_slice(&frame_samples.to_be_bytes());
        }

        let (metadata, _) = parse_metadata(&file(&[(3, seek)])).unwrap();
        let points = metadata.seek_table().unwrap();
        assert_eq!(points.len(), 4);
        assert!(points[2].is_placeholder());
        assert_eq!(points[2].stream_offset(), u64::MAX);
        assert_eq!(points[2].frame_samples(), u16::MAX);
        assert!(points[3].is_placeholder());
        assert_eq!(points[3].stream_offset(), 0xfeed_beef);
        assert_eq!(points[3].frame_samples(), 0);
    }

    #[test]
    fn seek_table_rejects_real_points_after_placeholders_and_duplicate_samples() {
        let encode = |samples: &[u64]| {
            let mut seek = Vec::new();
            for sample in samples {
                seek.extend_from_slice(&sample.to_be_bytes());
                seek.extend_from_slice(&0u64.to_be_bytes());
                seek.extend_from_slice(&16u16.to_be_bytes());
            }
            seek
        };

        for samples in [&[0, u64::MAX, 1][..], &[0, 0][..], &[7, 7][..]] {
            assert_eq!(
                parse_metadata(&file(&[(3, encode(samples))])).err(),
                Some(FlacMetadataError::InvalidSeekTable)
            );
        }
    }

    fn valid_cuesheet(is_cd: bool) -> Vec<u8> {
        let mut data = vec![0u8; 396];
        if is_cd { data[..13].copy_from_slice(b"1234567890123"); }
        data[128..136].copy_from_slice(&(if is_cd { 88_200u64 } else { 0 }).to_be_bytes());
        if is_cd { data[136] = 0x80; }
        data[395] = 2;
        let mut track = vec![0u8; 36]; track[8] = 1; track[35] = 1;
        data.extend_from_slice(&track);
        let mut index = vec![0u8; 12]; index[8] = 1; data.extend_from_slice(&index);
        let mut lead_out = vec![0u8; 36];
        lead_out[..8].copy_from_slice(&588u64.to_be_bytes());
        lead_out[8] = if is_cd { 170 } else { 255 }; data.extend_from_slice(&lead_out);
        data
    }
    fn picture(media: &[u8], description: &[u8], payload: &[u8], kind: u32) -> Vec<u8> {
        let mut data = Vec::new(); data.extend_from_slice(&kind.to_be_bytes());
        data.extend_from_slice(&(media.len() as u32).to_be_bytes()); data.extend_from_slice(media);
        data.extend_from_slice(&(description.len() as u32).to_be_bytes()); data.extend_from_slice(description);
        for value in [640u32, 480, 24, 0] { data.extend_from_slice(&value.to_be_bytes()); }
        data.extend_from_slice(&(payload.len() as u32).to_be_bytes()); data.extend_from_slice(payload); data
    }
    #[test]
    fn parses_typed_cuesheet_tracks_and_indices() {
        let (metadata, _) = parse_metadata(&file(&[(5, valid_cuesheet(true))])).unwrap();
        let FlacMetadataBlock::CueSheet(cue) = &metadata.blocks()[1] else { panic!("expected cuesheet"); };
        assert!(cue.is_cd()); assert_eq!(cue.media_catalog_number(), "1234567890123");
        assert_eq!(cue.lead_in_samples(), 88_200); assert_eq!(cue.tracks()[0].number(), 1);
        assert_eq!(cue.tracks()[0].indices()[0].number(), 1); assert_eq!(cue.tracks()[1].number(), 170);
    }

    #[test]
    fn non_cd_cuesheet_does_not_apply_cd_index_numbering_rules() {
        let mut data = valid_cuesheet(false);
        // Two index points may use arbitrary numbers in a non-CD cuesheet.
        data[431] = 2;
        let mut second = vec![0u8; 12];
        second[..8].copy_from_slice(&123u64.to_be_bytes());
        second[8] = 200;
        data.splice(444..444, second);
        // The second index is inserted after the first index and before lead-out.
        let (metadata, _) = parse_metadata(&file(&[(5, data)])).unwrap();
        let FlacMetadataBlock::CueSheet(cue) = &metadata.blocks()[1] else { panic!("expected cuesheet"); };
        assert_eq!(cue.tracks()[0].indices().len(), 2);
        assert_eq!(cue.tracks()[0].indices()[0].number(), 1);
        assert_eq!(cue.tracks()[0].indices()[1].number(), 200);
    }

    #[test]
    fn cd_cuesheet_rejects_more_than_one_hundred_indices_per_track() {
        let mut data = vec![0u8; 396];
        data[..13].copy_from_slice(b"1234567890123");
        data[128..136].copy_from_slice(&88_200u64.to_be_bytes());
        data[136] = 0x80;
        data[395] = 2;
        let mut track = vec![0u8; 36];
        track[8] = 1;
        track[35] = 101;
        data.extend_from_slice(&track);
        for number in 0..101u8 {
            let mut index = vec![0u8; 12];
            index[8] = number;
            data.extend_from_slice(&index);
        }
        let mut lead_out = vec![0u8; 36];
        lead_out[8] = 170;
        data.extend_from_slice(&lead_out);

        assert_eq!(
            parse_metadata(&file(&[(5, data)])).err(),
            Some(FlacMetadataError::InvalidCueSheet)
        );
    }
    #[test]
    fn parses_picture_binary_and_uri_payloads() {
        let image = picture(b"image/png", "Cover Å".as_bytes(), &[0x89, b'P', b'N', b'G'], 3);
        let uri = picture(b"-->", b"remote", b"https://example.test/cover.png", 4);
        let (metadata, _) = parse_metadata(&file(&[(6, image), (6, uri)])).unwrap();
        let FlacMetadataBlock::Picture(cover) = &metadata.blocks()[1] else { panic!("expected picture"); };
        assert_eq!(cover.media_type(), "image/png"); assert_eq!(cover.description(), "Cover Å");
        assert_eq!(cover.width(), 640); assert_eq!(cover.data(), &[0x89, b'P', b'N', b'G']);
        let FlacMetadataBlock::Picture(link) = &metadata.blocks()[2] else { panic!("expected picture"); };
        assert!(link.is_uri()); assert_eq!(link.data(), b"https://example.test/cover.png");
    }
    #[test]
    fn rejects_malformed_cuesheet_reserved_bits_and_tracks() {
        let mut invalid = valid_cuesheet(false); invalid[136] = 1;
        assert_eq!(parse_metadata(&file(&[(5, invalid)])).err(), Some(FlacMetadataError::InvalidCueSheet));
        let mut invalid = valid_cuesheet(false); invalid[404] = 0;
        assert_eq!(parse_metadata(&file(&[(5, invalid)])).err(), Some(FlacMetadataError::InvalidCueSheet));
        assert_eq!(parse_metadata(&file(&[(5, vec![0; 395])])).err(), Some(FlacMetadataError::InvalidCueSheet));
    }
    #[test]
    fn picture_accepts_every_defined_type_and_repeated_non_icon_types() {
        let mut blocks = Vec::new();
        for kind in 0..=20 {
            blocks.push((6, picture(b"image/png", b"", b"", kind)));
        }
        blocks.push((6, picture(b"image/jpeg", b"alternate", b"data", 3)));
        let (metadata, _) = parse_metadata(&file(&blocks)).unwrap();
        let pictures: Vec<_> = metadata.blocks().iter().filter_map(|block| match block {
            FlacMetadataBlock::Picture(picture) => Some(picture),
            _ => None,
        }).collect();
        assert_eq!(pictures.len(), 22);
        assert_eq!(pictures[0].picture_type(), 0);
        assert_eq!(pictures[20].picture_type(), 20);
        assert_eq!(pictures[21].picture_type(), 3);
    }

    #[test]
    fn picture_accepts_quoted_mime_parameters_containing_delimiters() {
        let media = b"image/svg+xml; name=\"front;rear\"; title=\"a\\\"b\"";
        let (metadata, _) = parse_metadata(&file(&[(6, picture(media, b"vector", b"<svg/>", 3))])).unwrap();
        let FlacMetadataBlock::Picture(parsed) = &metadata.blocks()[1] else {
            panic!("expected MIME picture");
        };
        assert_eq!(parsed.media_type(), core::str::from_utf8(media).unwrap());
    }

    #[test]
    fn picture_accepts_mime_parameters_and_uri_marker() {
        let mime = picture(b"image/svg+xml; charset=utf-8", b"vector", b"<svg/>", 3);
        let uri = picture(b"-->", b"remote", b"https://example.test/cover.png", 4);
        let (metadata, _) = parse_metadata(&file(&[(6, mime), (6, uri)])).unwrap();
        let FlacMetadataBlock::Picture(vector) = &metadata.blocks()[1] else {
            panic!("expected MIME picture");
        };
        assert_eq!(vector.media_type(), "image/svg+xml; charset=utf-8");
    }

    #[test]
    fn picture_accepts_relative_uri_and_keeps_payload_opaque() {
        let uri = picture(b"-->", b"relative artwork", b"../images/cover%20art.png", 3);
        let (metadata, _) = parse_metadata(&file(&[(6, uri)])).unwrap();
        let FlacMetadataBlock::Picture(picture) = &metadata.blocks()[1] else {
            panic!("expected picture");
        };
        assert!(picture.is_uri());
        assert_eq!(picture.data(), b"../images/cover%20art.png");
    }

    #[test]
    fn picture_rejects_each_truncated_or_overlong_length_field() {
        let valid = picture(b"image/png", b"cover", b"png", 3);

        let mut media_length = valid.clone();
        media_length[4..8].copy_from_slice(&u32::MAX.to_be_bytes());

        let description_length_offset = 8 + b"image/png".len();
        let mut description_length = valid.clone();
        description_length[description_length_offset..description_length_offset + 4]
            .copy_from_slice(&u32::MAX.to_be_bytes());

        let payload_length_offset = valid.len() - b"png".len() - 4;
        let mut payload_length = valid.clone();
        payload_length[payload_length_offset..payload_length_offset + 4]
            .copy_from_slice(&u32::MAX.to_be_bytes());

        for malformed in [media_length, description_length, payload_length] {
            assert_eq!(
                parse_metadata(&file(&[(6, malformed)])).err(),
                Some(FlacMetadataError::InvalidPicture)
            );
        }

        let mut trailing = valid;
        trailing.push(0);
        assert_eq!(
            parse_metadata(&file(&[(6, trailing)])).err(),
            Some(FlacMetadataError::InvalidPicture)
        );
    }

    #[test]
    fn picture_rejects_empty_non_mime_media_type_and_invalid_utf8() {
        for media in [
            &b""[..],
            &b"image/\n"[..],
            &b"image"[..],
            &b"/png"[..],
            &b"image/"[..],
            &b"image/png;"[..],
            &b"image/png; charset"[..],
            &[0x80][..],
        ] {
            assert_eq!(
                parse_metadata(&file(&[(6, picture(media, b"", b"", 3))])).err(),
                Some(FlacMetadataError::InvalidPicture)
            );
        }
        assert_eq!(
            parse_metadata(&file(&[(6, picture(b"image/png", &[0xff], b"", 3))])).err(),
            Some(FlacMetadataError::InvalidPicture)
        );
    }

    #[test]
    fn picture_rejects_reserved_types_and_only_singletons_must_be_unique() {
        assert_eq!(
            parse_metadata(&file(&[(6, picture(b"image/png", b"", b"", 21))])).err(),
            Some(FlacMetadataError::InvalidPicture)
        );
        for kind in [1u32, 2] {
            let icon = picture(b"image/png", b"icon", b"x", kind);
            assert_eq!(
                parse_metadata(&file(&[(6, icon.clone()), (6, icon)])).err(),
                Some(FlacMetadataError::DuplicatePictureType)
            );
        }
        let cover = picture(b"image/png", b"cover", b"x", 3);
        assert!(parse_metadata(&file(&[(6, cover.clone()), (6, cover)])).is_ok());
    }

    #[test]
    fn rejects_invalid_picture_lengths_text_types_and_duplicate_icons() {
        assert_eq!(parse_metadata(&file(&[(6, vec![0; 7])])).err(), Some(FlacMetadataError::InvalidPicture));
        assert_eq!(parse_metadata(&file(&[(6, picture(b"image/png", &[0xff], b"x", 3))])).err(),
            Some(FlacMetadataError::InvalidPicture));
        assert_eq!(parse_metadata(&file(&[(6, picture(b"image/png", b"", b"x", 21))])).err(),
            Some(FlacMetadataError::InvalidPicture));
        let icon = picture(b"image/png", b"icon", b"x", 1);
        assert_eq!(parse_metadata(&file(&[(6, icon.clone()), (6, icon)])).err(),
            Some(FlacMetadataError::DuplicatePictureType));
    }

    #[test]
    fn application_preserves_four_byte_id_and_opaque_binary_payload() {
        let id = [0x00, 0xff, b'A', b'Z'];
        let payload = [0x00, 0xff, 0x80, 0x01, 0x00];
        let mut application = id.to_vec();
        application.extend_from_slice(&payload);

        let empty_application = *b"TEST";
        let (metadata, _) = parse_metadata(&file(&[
            (2, empty_application.to_vec()),
            (2, application),
        ])).unwrap();

        let FlacMetadataBlock::Application { id: empty_id, data: empty_data } = &metadata.blocks()[1] else {
            panic!("expected first application block");
        };
        assert_eq!(empty_id, b"TEST");
        assert!(empty_data.is_empty());

        let FlacMetadataBlock::Application { id: parsed_id, data } = &metadata.blocks()[2] else {
            panic!("expected second application block");
        };
        assert_eq!(parsed_id, &id);
        assert_eq!(data, &payload);
    }

    #[test]
    fn application_rejects_every_truncated_identifier_length() {
        for length in 0..4 {
            assert_eq!(
                parse_metadata(&file(&[(2, vec![0x5a; length])])).err(),
                Some(FlacMetadataError::InvalidApplication),
                "application identifier length {length} must be rejected"
            );
        }
    }

    #[test]
    fn padding_allows_zero_length_and_multiple_zero_filled_blocks() {
        let (metadata, _) = parse_metadata(&file(&[
            (1, Vec::new()),
            (1, vec![0; 16]),
            (1, Vec::new()),
        ])).unwrap();

        assert!(matches!(metadata.blocks()[1], FlacMetadataBlock::Padding { length: 0 }));
        assert!(matches!(metadata.blocks()[2], FlacMetadataBlock::Padding { length: 16 }));
        assert!(matches!(metadata.blocks()[3], FlacMetadataBlock::Padding { length: 0 }));
    }

    #[test]
    fn rejects_nonzero_padding_and_short_application() {
        assert_eq!(parse_metadata(&file(&[(1, vec![0, 1])])).err(), Some(FlacMetadataError::InvalidPadding));
        assert_eq!(parse_metadata(&file(&[(2, vec![1, 2, 3])])).err(), Some(FlacMetadataError::InvalidApplication));
    }

    #[test]
    fn rejects_invalid_seek_table_length_and_order() {
        assert_eq!(parse_metadata(&file(&[(3, vec![0; 17])])).err(), Some(FlacMetadataError::InvalidSeekTable));
        let mut seek = Vec::new();
        for sample in [20u64, 10] {
            seek.extend_from_slice(&sample.to_be_bytes());
            seek.extend_from_slice(&0u64.to_be_bytes());
            seek.extend_from_slice(&16u16.to_be_bytes());
        }
        assert_eq!(parse_metadata(&file(&[(3, seek)])).err(), Some(FlacMetadataError::InvalidSeekTable));
    }

    #[test]
    fn rejects_invalid_and_duplicate_vorbis_comments() {
        assert_eq!(parse_metadata(&file(&[(4, vec![0xff, 0, 0, 0, 0, 0, 0, 0])])).err(),
            Some(FlacMetadataError::InvalidVorbisComment));
        assert_eq!(parse_metadata(&file(&[(4, comments()), (4, comments())])).err(),
            Some(FlacMetadataError::DuplicateVorbisComment));
    }

    #[test]
    fn rejects_duplicate_seek_table_and_reserved_type() {
        assert_eq!(parse_metadata(&file(&[(3, vec![]), (3, vec![])])).err(),
            Some(FlacMetadataError::DuplicateSeekTable));
        for kind in [7u8, 126, 127] {
            assert_eq!(
                parse_metadata(&file(&[(kind, vec![])])).err(),
                Some(FlacMetadataError::ReservedBlockType),
                "metadata type {kind} must not be parsed as a defined block"
            );
        }
    }

    #[test]
    fn rejects_missing_or_misplaced_streaminfo() {
        let mut bytes = b"fLaC".to_vec();
        bytes.extend_from_slice(&[0x81, 0, 0, 0]);
        assert_eq!(parse_metadata(&bytes).err(), Some(FlacMetadataError::InvalidStreamInfoBlock));
    }

    #[test]
    fn rejects_adversarial_declared_lengths_without_overread() {
        let mut bytes = file(&[]);
        bytes[4] = 0;
        bytes.extend_from_slice(&[0x86, 0xff, 0xff, 0xff, 0]);
        assert_eq!(parse_metadata(&bytes).err(), Some(FlacMetadataError::TruncatedMetadata));

        let mut truncated_header = file(&[]);
        truncated_header[4] = 0;
        truncated_header.extend_from_slice(&[0x80, 0, 0]);
        assert_eq!(parse_metadata(&truncated_header).err(), Some(FlacMetadataError::TruncatedMetadata));
    }

    #[test]
    fn metadata_offset_stops_exactly_before_audio_frames() {
        let mut bytes = file(&[(1, vec![0; 8]), (2, [b"TEST".as_slice(), &[0, 0xff, 0x80]].concat())]);
        let metadata_end = bytes.len();
        bytes.extend_from_slice(&[0xff, 0xf8, 0x00, 0x00, 0x12, 0x34]);

        let (metadata, offset) = parse_metadata(&bytes).unwrap();
        assert_eq!(offset, metadata_end);
        assert_eq!(&bytes[offset..], &[0xff, 0xf8, 0x00, 0x00, 0x12, 0x34]);
        assert_eq!(metadata.metadata_blocks(), 3);
    }

    #[test]
    fn last_metadata_flag_terminates_metadata_even_when_audio_follows() {
        let mut bytes = file(&[]);
        bytes.extend_from_slice(&[0xff, 0xf8, 0x00, 0x00]);

        let (_, offset) = parse_metadata(&bytes).unwrap();
        assert_eq!(offset, 42);
        assert_eq!(&bytes[offset..], &[0xff, 0xf8, 0x00, 0x00]);
    }

    #[test]
    fn rejects_duplicate_streaminfo_after_first_block() {
        let mut bytes = file(&[]);
        bytes[4] = 0;
        bytes.extend_from_slice(&[0x80, 0, 0, 34]);
        bytes.extend_from_slice(&info_payload());

        assert_eq!(
            parse_metadata(&bytes).err(),
            Some(FlacMetadataError::InvalidStreamInfoBlock)
        );
    }

    #[test]
    fn rejects_missing_last_metadata_flag_at_end_of_input() {
        let mut bytes = file(&[]);
        bytes[4] = 0;

        assert_eq!(
            parse_metadata(&bytes).err(),
            Some(FlacMetadataError::TruncatedMetadata)
        );
    }

    #[test]
    fn rejects_adversarial_vorbis_comment_lengths_before_allocating_entries() {
        // A hostile count must be bounded by the remaining encoded length.
        let mut excessive_count = Vec::new();
        put_string(b"vendor", &mut excessive_count);
        excessive_count.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            parse_metadata(&file(&[(4, excessive_count)])).err(),
            Some(FlacMetadataError::InvalidVorbisComment)
        );

        // Declared vendor and field lengths must be checked against the slice.
        let excessive_vendor = u32::MAX.to_le_bytes().to_vec();
        assert_eq!(
            parse_metadata(&file(&[(4, excessive_vendor)])).err(),
            Some(FlacMetadataError::InvalidVorbisComment)
        );

        let mut excessive_field = Vec::new();
        put_string(b"vendor", &mut excessive_field);
        excessive_field.extend_from_slice(&1u32.to_le_bytes());
        excessive_field.extend_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            parse_metadata(&file(&[(4, excessive_field)])).err(),
            Some(FlacMetadataError::InvalidVorbisComment)
        );
    }

    #[test]
    fn parses_large_sequence_of_small_metadata_blocks_without_losing_boundaries() {
        const BLOCKS: usize = 4_096;
        let extra: Vec<_> = (0..BLOCKS)
            .map(|index| {
                if index % 2 == 0 {
                    (1, Vec::new())
                } else {
                    (2, b"TEST".to_vec())
                }
            })
            .collect();
        let bytes = file(&extra);
        let (metadata, offset) = parse_metadata(&bytes).unwrap();

        assert_eq!(metadata.metadata_blocks(), BLOCKS + 1);
        assert_eq!(offset, bytes.len());
        assert!(metadata.blocks()[1..].iter().enumerate().all(|(index, block)| {
            if index % 2 == 0 {
                matches!(block, FlacMetadataBlock::Padding { length: 0 })
            } else {
                matches!(block, FlacMetadataBlock::Application { id: [b'T', b'E', b'S', b'T'], data } if data.is_empty())
            }
        }));
    }

    #[test]
    fn arbitrary_metadata_bytes_never_panic() {
        let mut state = 0x9e37_79b9_u32;
        for length in 0..512usize {
            let mut input = Vec::with_capacity(length + 4);
            input.extend_from_slice(b"fLaC");
            for _ in 0..length {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                input.push(state as u8);
            }
            let result = std::panic::catch_unwind(|| parse_metadata(&input));
            assert!(result.is_ok(), "parser panicked for deterministic adversarial input of length {length}");
        }
    }


    #[test]
    fn every_truncation_boundary_of_each_metadata_type_is_panic_free() {
        let fixtures = [
            file(&[]),
            file(&[(1, vec![0; 7])]),
            file(&[(2, b"TESTpayload".to_vec())]),
            file(&[(3, {
                let mut seek = Vec::new();
                seek.extend_from_slice(&0u64.to_be_bytes());
                seek.extend_from_slice(&12u64.to_be_bytes());
                seek.extend_from_slice(&512u16.to_be_bytes());
                seek
            })]),
            file(&[(4, comments())]),
            file(&[(5, valid_cuesheet(false))]),
            file(&[(6, picture(b"image/png", b"cover", b"image-data", 3))]),
        ];

        for (fixture_index, fixture) in fixtures.iter().enumerate() {
            assert!(parse_metadata(fixture).is_ok(), "fixture {fixture_index} must be valid");
            for end in 0..fixture.len() {
                let truncated = &fixture[..end];
                let result = std::panic::catch_unwind(|| parse_metadata(truncated));
                assert!(
                    result.is_ok(),
                    "parser panicked for fixture {fixture_index} truncated at byte {end}"
                );
                assert!(
                    result.unwrap().is_err(),
                    "truncated fixture {fixture_index} unexpectedly parsed at byte {end}"
                );
            }
        }
    }

    #[test]
    fn single_bit_mutations_of_valid_metadata_are_panic_free() {
        let fixtures = [
            file(&[]),
            file(&[(1, vec![0; 7])]),
            file(&[(2, b"TESTpayload".to_vec())]),
            file(&[(3, {
                let mut seek = Vec::new();
                seek.extend_from_slice(&0u64.to_be_bytes());
                seek.extend_from_slice(&12u64.to_be_bytes());
                seek.extend_from_slice(&512u16.to_be_bytes());
                seek
            })]),
            file(&[(4, comments())]),
            file(&[(5, valid_cuesheet(false))]),
            file(&[(6, picture(b"image/png", b"cover", b"image-data", 3))]),
        ];

        for (fixture_index, fixture) in fixtures.iter().enumerate() {
            for byte_index in 0..fixture.len() {
                for bit in 0..8 {
                    let mut mutated = fixture.clone();
                    mutated[byte_index] ^= 1 << bit;
                    let result = std::panic::catch_unwind(|| parse_metadata(&mutated));
                    assert!(
                        result.is_ok(),
                        "parser panicked for fixture {fixture_index}, byte {byte_index}, bit {bit}"
                    );
                }
            }
        }
    }

    #[test]
    fn metadata_header_length_mutations_never_read_past_input() {
        for kind in 0..=127u8 {
            for length_bytes in [
                [0x00, 0x00, 0x00],
                [0x00, 0x00, 0x01],
                [0x00, 0xff, 0xff],
                [0xff, 0xff, 0xff],
            ] {
                let mut input = file(&[]);
                input[4] = kind | 0x80;
                input.extend_from_slice(&[length_bytes[0], length_bytes[1], length_bytes[2]]);
                let result = std::panic::catch_unwind(|| parse_metadata(&input));
                assert!(
                    result.is_ok(),
                    "parser panicked for metadata type {kind} and length {length_bytes:?}"
                );
            }
        }
    }

}
