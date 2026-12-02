//! FLAC frame header parsing and CRC-8 validation.
use super::metadata::FlacStreamInfo;
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum FlacBlockingStrategy {
 /// Frame-number based blocking.
 Fixed,
 /// Sample-number based blocking.
 Variable,
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct FlacFrameHeader { strategy:FlacBlockingStrategy,number:u64,block:u32,rate:u32,channels:u8,bits:u8,size:usize }
impl FlacFrameHeader {
 /// Returns the blocking strategy.
 #[must_use] pub const fn blocking_strategy(self)->FlacBlockingStrategy{self.strategy}
 /// Returns the coded frame or sample number.
 #[must_use] pub const fn coded_number(self)->u64{self.number}
 /// Returns block size in samples per channel.
 #[must_use] pub const fn block_size(self)->u32{self.block}
 /// Returns sample rate in hertz.
 #[must_use] pub const fn sample_rate(self)->u32{self.rate}
 /// Returns channel count.
 #[must_use] pub const fn channels(self)->u8{self.channels}
 /// Returns bits per sample.
 #[must_use] pub const fn bits_per_sample(self)->u8{self.bits}
 /// Returns header length including CRC-8.
 #[must_use] pub const fn header_size(self)->usize{self.size}
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum FlacFrameHeaderError { InvalidSync,ReservedField,InvalidNumber,TruncatedHeader,InvalidBlockOrRate,InvalidChannelOrSampleSize,CrcMismatch,StreamInfoMismatch }
impl core::fmt::Display for FlacFrameHeaderError {
 fn fmt(&self,f:&mut core::fmt::Formatter<'_>)->core::fmt::Result{f.write_str(match self{Self::InvalidSync=>"invalid FLAC sync",Self::ReservedField=>"reserved FLAC header field",Self::InvalidNumber=>"invalid UTF-8 coded number",Self::TruncatedHeader=>"truncated FLAC frame header",Self::InvalidBlockOrRate=>"invalid block or sample-rate code",Self::InvalidChannelOrSampleSize=>"invalid channel or sample-size code",Self::CrcMismatch=>"FLAC header CRC-8 mismatch",Self::StreamInfoMismatch=>"frame header conflicts with STREAMINFO"})}
}
impl std::error::Error for FlacFrameHeaderError {}
/// Parses one FLAC frame header, validates its CRC-8, and checks STREAMINFO.
/// Does not decode subframes or validate frame CRC-16.
/// # Errors
/// Returns errors for malformed codes, truncated data, CRC mismatch or STREAMINFO conflicts.
pub fn parse_frame_header(b:&[u8],s:FlacStreamInfo)->Result<FlacFrameHeader,FlacFrameHeaderError>{
 if b.len()<6{return Err(FlacFrameHeaderError::TruncatedHeader)}
 if b[0]!=0xff||b[1]&0xfc!=0xf8{return Err(FlacFrameHeaderError::InvalidSync)}
 if b[1]&2!=0||b[3]&1!=0{return Err(FlacFrameHeaderError::ReservedField)}
 let strategy=if b[1]&1==0{FlacBlockingStrategy::Fixed}else{FlacBlockingStrategy::Variable};
 let bc=b[2]>>4;let rc=b[2]&15;let cc=b[3]>>4;let sc=(b[3]>>1)&7;
 let (number,mut o)=utf8_number(b,4)?;
 let block=match bc{1=>192,2..=5=>576u32<<(bc-2),6=>{let x=*b.get(o).ok_or(FlacFrameHeaderError::TruncatedHeader)?;o+=1;u32::from(x)+1},7=>{let x=b.get(o..o+2).ok_or(FlacFrameHeaderError::TruncatedHeader)?;o+=2;u32::from(u16::from_be_bytes([x[0],x[1]]))+1},8..=15=>256u32<<(bc-8),_=>return Err(FlacFrameHeaderError::InvalidBlockOrRate)};
 let rate=match rc{0=>s.sample_rate(),1=>88200,2=>176400,3=>192000,4=>8000,5=>16000,6=>22050,7=>24000,8=>32000,9=>44100,10=>48000,11=>96000,12=>{let x=*b.get(o).ok_or(FlacFrameHeaderError::TruncatedHeader)?;o+=1;u32::from(x)*1000},13|14=>{let x=b.get(o..o+2).ok_or(FlacFrameHeaderError::TruncatedHeader)?;o+=2;let v=u32::from(u16::from_be_bytes([x[0],x[1]]));if rc==14{v*10}else{v}},_=>return Err(FlacFrameHeaderError::InvalidBlockOrRate)};
 let channels=match cc{0..=7=>cc+1,8..=10=>2,_=>return Err(FlacFrameHeaderError::InvalidChannelOrSampleSize)};
 let bits=match sc{0=>s.bits_per_sample(),1=>8,2=>12,4=>16,5=>20,6=>24,7=>32,_=>return Err(FlacFrameHeaderError::InvalidChannelOrSampleSize)};
 if rate==0||rate>655350{return Err(FlacFrameHeaderError::InvalidBlockOrRate)}
 if channels!=s.channels()||bits!=s.bits_per_sample()||rate!=s.sample_rate()||block<u32::from(s.min_block_size())||block>u32::from(s.max_block_size()){return Err(FlacFrameHeaderError::StreamInfoMismatch)}
 let crc=*b.get(o).ok_or(FlacFrameHeaderError::TruncatedHeader)?;
 if crc8(&b[..o])!=crc{return Err(FlacFrameHeaderError::CrcMismatch)}
 Ok(FlacFrameHeader{strategy,number,block,rate,channels,bits,size:o+1})
}
fn utf8_number(b:&[u8],o:usize)->Result<(u64,usize),FlacFrameHeaderError>{
 let x=*b.get(o).ok_or(FlacFrameHeaderError::TruncatedHeader)?;if x<128{return Ok((u64::from(x),o+1))}
 let n=x.leading_ones() as usize;if !(2..=7).contains(&n){return Err(FlacFrameHeaderError::InvalidNumber)}
 let mut v=u64::from(x&(0x7f>>n));let end=o.checked_add(n).ok_or(FlacFrameHeaderError::InvalidNumber)?;
 for x in b.get(o+1..end).ok_or(FlacFrameHeaderError::TruncatedHeader)?{if x&0xc0!=0x80{return Err(FlacFrameHeaderError::InvalidNumber)}v=(v<<6)|u64::from(x&63)}
 let min=match n{2=>0x80,3=>0x800,4=>0x10000,5=>0x200000,6=>0x4000000,_=>0x80000000};
 if v<min||v>0xfffffffff{return Err(FlacFrameHeaderError::InvalidNumber)}Ok((v,end))
}
fn crc8(b:&[u8])->u8{let mut c=0;for x in b{c^=*x;for _ in 0..8{c=if c&128!=0{(c<<1)^7}else{c<<1}}}c}
#[cfg(test)] mod tests{
 use super::*;use crate::parse_metadata;
 fn info()->FlacStreamInfo{let mut v=b"fLaC".to_vec();v.extend_from_slice(&[0x80,0,0,34]);let mut d=[0u8;34];d[..2].copy_from_slice(&16u16.to_be_bytes());d[2..4].copy_from_slice(&4096u16.to_be_bytes());let p=(48000u64<<44)|(1u64<<41)|(15u64<<36);d[10..18].copy_from_slice(&p.to_be_bytes());v.extend_from_slice(&d);parse_metadata(&v).unwrap().0.stream_info()}
 fn header()->Vec<u8>{let mut b=vec![0xff,0xf8,0x90,0x18,0];let c=crc8(&b);b.push(c);b}
 #[test]fn parses_header(){let h=parse_frame_header(&header(),info()).unwrap();assert_eq!(h.block_size(),4096);assert_eq!(h.sample_rate(),48000);assert_eq!(h.channels(),2);assert_eq!(h.bits_per_sample(),16);assert_eq!(h.header_size(),6);}
 #[test]fn rejects_crc_and_reserved_bits(){let mut b=header();b[5]^=1;assert_eq!(parse_frame_header(&b,info()).err(),Some(FlacFrameHeaderError::CrcMismatch));let mut b=header();b[3]|=1;assert_eq!(parse_frame_header(&b,info()).err(),Some(FlacFrameHeaderError::ReservedField));}
}
