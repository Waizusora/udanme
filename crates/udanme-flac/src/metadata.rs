//! FLAC metadata block parsing and STREAMINFO validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlacStreamInfo {
    min_block_size:u16, max_block_size:u16, min_frame_size:u32, max_frame_size:u32,
    sample_rate:u32, channels:u8, bits_per_sample:u8, total_samples:u64, md5:[u8;16],
}
impl FlacStreamInfo {
    /// Minimum block size in samples.
    #[must_use] pub const fn min_block_size(self)->u16{self.min_block_size}
    /// Maximum block size in samples.
    #[must_use] pub const fn max_block_size(self)->u16{self.max_block_size}
    /// Minimum frame size in bytes, or zero if unknown.
    #[must_use] pub const fn min_frame_size(self)->u32{self.min_frame_size}
    /// Maximum frame size in bytes, or zero if unknown.
    #[must_use] pub const fn max_frame_size(self)->u32{self.max_frame_size}
    /// Sample rate in hertz.
    #[must_use] pub const fn sample_rate(self)->u32{self.sample_rate}
    /// Channel count.
    #[must_use] pub const fn channels(self)->u8{self.channels}
    /// Bits per sample.
    #[must_use] pub const fn bits_per_sample(self)->u8{self.bits_per_sample}
    /// Total samples per channel; zero means unknown.
    #[must_use] pub const fn total_samples(self)->u64{self.total_samples}
    /// MD5 signature of the decoded audio samples.
    #[must_use] pub const fn md5(self)->[u8;16]{self.md5}
}
#[derive(Clone,Debug,Eq,PartialEq)]
pub struct FlacMetadata { stream_info:FlacStreamInfo, metadata_blocks:usize }
impl FlacMetadata {
    /// Returns STREAMINFO.
    #[must_use] pub const fn stream_info(&self)->FlacStreamInfo{self.stream_info}
    /// Returns the number of metadata blocks.
    #[must_use] pub const fn metadata_blocks(&self)->usize{self.metadata_blocks}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum FlacMetadataError { InvalidMarker,TruncatedMetadata,InvalidStreamInfoBlock,ReservedBlockType,InvalidStreamInfo }
impl core::fmt::Display for FlacMetadataError {
    fn fmt(&self,f:&mut core::fmt::Formatter<'_>)->core::fmt::Result {
        f.write_str(match self {Self::InvalidMarker=>"invalid FLAC marker",Self::TruncatedMetadata=>"truncated FLAC metadata",Self::InvalidStreamInfoBlock=>"invalid STREAMINFO block",Self::ReservedBlockType=>"reserved metadata block type",Self::InvalidStreamInfo=>"invalid STREAMINFO values"})
    }
}
impl std::error::Error for FlacMetadataError {}
/// Parses the FLAC marker and metadata blocks. STREAMINFO must be first and unique.
/// Unknown defined metadata blocks are skipped. Returns metadata and frame-data offset.
/// # Errors
/// Returns an error for malformed markers, block boundaries, reserved types or STREAMINFO.
pub fn parse_metadata(input:&[u8])->Result<(FlacMetadata,usize),FlacMetadataError>{
    if input.get(..4)!=Some(b"fLaC"){return Err(FlacMetadataError::InvalidMarker)}
    let mut off=4usize;let mut count=0usize;let mut last=false;let mut info=None;
    while !last {
        let h=input.get(off..off+4).ok_or(FlacMetadataError::TruncatedMetadata)?;
        last=h[0]&0x80!=0;let kind=h[0]&0x7f;
        if kind==127{return Err(FlacMetadataError::ReservedBlockType)}
        let len=(usize::from(h[1])<<16)|(usize::from(h[2])<<8)|usize::from(h[3]);
        let start=off+4;let end=start.checked_add(len).ok_or(FlacMetadataError::TruncatedMetadata)?;
        let payload=input.get(start..end).ok_or(FlacMetadataError::TruncatedMetadata)?;
        if count==0&&kind!=0{return Err(FlacMetadataError::InvalidStreamInfoBlock)}
        if kind==0 {if count!=0||len!=34{return Err(FlacMetadataError::InvalidStreamInfoBlock)} info=Some(parse_stream_info(payload)?);}
        count+=1;off=end;
    }
    Ok((FlacMetadata{stream_info:info.ok_or(FlacMetadataError::InvalidStreamInfoBlock)?,metadata_blocks:count},off))
}
fn parse_stream_info(d:&[u8])->Result<FlacStreamInfo,FlacMetadataError>{
    if d.len()!=34{return Err(FlacMetadataError::InvalidStreamInfoBlock)}
    let min_block=u16::from_be_bytes([d[0],d[1]]);let max_block=u16::from_be_bytes([d[2],d[3]]);
    let min_frame=(u32::from(d[4])<<16)|(u32::from(d[5])<<8)|u32::from(d[6]);
    let max_frame=(u32::from(d[7])<<16)|(u32::from(d[8])<<8)|u32::from(d[9]);
    let p=u64::from_be_bytes(d[10..18].try_into().expect("checked length"));
    let rate=((p>>44)&0xfffff) as u32;let channels=(((p>>41)&7)+1) as u8;
    let bits=(((p>>36)&31)+1) as u8;let total=p&0xfffffffff;
    if min_block<16||max_block<min_block||rate==0||rate>655350||min_frame!=0&&max_frame!=0&&min_frame>max_frame{return Err(FlacMetadataError::InvalidStreamInfo)}
    let mut md5=[0;16];md5.copy_from_slice(&d[18..34]);
    Ok(FlacStreamInfo{min_block_size:min_block,max_block_size:max_block,min_frame_size:min_frame,max_frame_size:max_frame,sample_rate:rate,channels,bits_per_sample:bits,total_samples:total,md5})
}
#[cfg(test)] mod tests {
 use super::*;
 fn file()->Vec<u8>{let mut v=b"fLaC".to_vec();v.extend_from_slice(&[0x80,0,0,34]);let mut d=[0u8;34];d[..2].copy_from_slice(&16u16.to_be_bytes());d[2..4].copy_from_slice(&4096u16.to_be_bytes());let p=(48000u64<<44)|(1u64<<41)|(15u64<<36)|96000;d[10..18].copy_from_slice(&p.to_be_bytes());v.extend_from_slice(&d);v}
 #[test] fn parses_streaminfo(){let(m,n)=parse_metadata(&file()).unwrap();assert_eq!(m.stream_info().sample_rate(),48000);assert_eq!(m.stream_info().channels(),2);assert_eq!(m.stream_info().bits_per_sample(),16);assert_eq!(m.stream_info().total_samples(),96000);assert_eq!(n,42);}
 #[test] fn skips_other_metadata(){let mut v=b"fLaC".to_vec();v.extend_from_slice(&[0,0,0,2,7,8]);v.extend_from_slice(&file()[4..]);let(m,n)=parse_metadata(&v).unwrap();assert_eq!(m.metadata_blocks(),2);assert_eq!(n,v.len());}
 #[test] fn rejects_invalid_metadata(){assert_eq!(parse_metadata(b"fLaC").err(),Some(FlacMetadataError::TruncatedMetadata));let mut v=file();v[8..10].copy_from_slice(&0u16.to_be_bytes());assert_eq!(parse_metadata(&v).err(),Some(FlacMetadataError::InvalidStreamInfo));}
}
