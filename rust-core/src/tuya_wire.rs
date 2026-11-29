//! Tuya 3.4 (55aa/HMAC + AES-ECB) and 3.5 (6699/AES-GCM) wire primitives.
//! Synthetic interoperability vectors from installed TinyTuya. No sockets opened.
use aes::{Aes128,cipher::{BlockEncrypt,BlockDecrypt,KeyInit,generic_array::GenericArray}};
use anyhow::{bail,Result};
use ring::{aead,hmac};
const MAX:usize=1440;
const P34:u32=0x55aa;const S34:u32=0xaa55;
const P35:u32=0x6699;const S35:u32=0x9966;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Version{V34,V35}
#[derive(Debug,PartialEq,Eq)]
pub struct Frame{pub sequence:u32,pub command:u32,pub retcode:Option<u32>,pub payload:Vec<u8>}
fn be(v:u32)->[u8;4]{v.to_be_bytes()}
fn word(v:&[u8])->Result<u32>{Ok(u32::from_be_bytes(v.try_into()?))}
fn sign(key:&[u8;16],data:&[u8])->[u8;32]{
    let sig=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,key),data);
    sig.as_ref().try_into().expect("SHA256 length")
}
fn gcm(key:&[u8;16])->Result<aead::LessSafeKey>{
    Ok(aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,key).map_err(|_|anyhow::anyhow!("invalid key"))?))
}
fn encode_iv(version:Version,key:&[u8;16],f:&Frame,iv:[u8;12])->Result<Vec<u8>>{
    let mut raw=Vec::new();if let Some(r)=f.retcode{raw.extend(be(r))}raw.extend(&f.payload);
    let overhead=if version==Version::V34{36}else{28};
    let length=raw.len().checked_add(overhead).ok_or_else(||anyhow::anyhow!("invalid length"))?;
    if length>MAX{bail!("frame too large")}
    let mut out=Vec::new();
    match version{
        Version::V34=>{
            out.extend(be(P34));out.extend(be(f.sequence));out.extend(be(f.command));out.extend(be(length as u32));out.extend(raw);
            let sig=sign(key,&out);out.extend(sig);out.extend(be(S34));
        }
        Version::V35=>{
            out.extend(be(P35));out.extend([0,0]);out.extend(be(f.sequence));out.extend(be(f.command));out.extend(be(length as u32));
            gcm(key)?.seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(iv),aead::Aad::from(&out[4..]),&mut raw).map_err(|_|anyhow::anyhow!("GCM encrypt failed"))?;
            out.extend(iv);out.extend(raw);out.extend(be(S35));
        }
    }
    Ok(out)
}
/// A fresh OS random GCM nonce for every outgoing frame.
pub fn encode(version:Version,key:&[u8;16],f:&Frame)->Result<Vec<u8>>{
    let mut iv=[0;12];if version==Version::V35{getrandom::getrandom(&mut iv).map_err(|_|anyhow::anyhow!("random source unavailable"))?}
    encode_iv(version,key,f,iv)
}
pub fn decode(version:Version,key:&[u8;16],data:&[u8],has_retcode:bool)->Result<Frame>{
    let (header,offset,overhead,prefix,suffix,tail)=match version{Version::V34=>(16,4,36,P34,S34,0),Version::V35=>(18,6,28,P35,S35,4)};
    if data.len()<header+overhead+tail || word(&data[..4])?!=prefix || word(&data[data.len()-4..])?!=suffix {bail!("invalid framing")}
    if version==Version::V35&&data[4..6]!=[0,0]{bail!("invalid reserved header")}
    let seq=word(&data[offset..offset+4])?;let cmd=word(&data[offset+4..offset+8])?;let len=word(&data[offset+8..header])? as usize;
    if !(overhead..=MAX).contains(&len)||data.len()!=header+len+tail{bail!("invalid frame length")}
    let mut raw=match version{
        Version::V34=>{
            let end=data.len()-36;
            hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,key),&data[..end],&data[end..end+32]).map_err(|_|anyhow::anyhow!("invalid HMAC"))?;
            data[header..end].to_vec()
        }
        Version::V35=>{
            let iv:[u8;12]=data[header..header+12].try_into()?;
            let mut buf=data[header+12..data.len()-4].to_vec();
            gcm(key)?.open_in_place(aead::Nonce::assume_unique_for_key(iv),aead::Aad::from(&data[4..header]),&mut buf).map_err(|_|anyhow::anyhow!("invalid GCM tag"))?.to_vec()
        }
    };
    let retcode=if has_retcode{if raw.len()<4{bail!("missing return code")}let r=word(&raw[..4])?;raw.drain(..4);Some(r)}else{None};
    Ok(Frame{sequence:seq,command:cmd,retcode,payload:raw})
}
pub fn encrypt34(key:&[u8;16],data:&[u8])->Result<Vec<u8>>{
    if data.len()>MAX-64{bail!("payload too large")}
    let mut buf=data.to_vec();let pad=16-buf.len()%16;buf.resize(buf.len()+pad,pad as u8);
    let cipher=Aes128::new(GenericArray::from_slice(key));
    for b in buf.chunks_exact_mut(16){cipher.encrypt_block(GenericArray::from_mut_slice(b))}
    Ok(buf)
}
pub fn decrypt34(key:&[u8;16],data:&[u8])->Result<Vec<u8>>{
    if data.is_empty()||data.len()%16!=0||data.len()>MAX{bail!("invalid ciphertext length")}
    let mut buf=data.to_vec();let cipher=Aes128::new(GenericArray::from_slice(key));
    for b in buf.chunks_exact_mut(16){cipher.decrypt_block(GenericArray::from_mut_slice(b))}
    let pad=*buf.last().unwrap() as usize;
    if pad==0||pad>16||!buf[buf.len()-pad..].iter().all(|x|*x==pad as u8){bail!("invalid padding")}
    buf.truncate(buf.len()-pad);Ok(buf)
}
pub struct Negotiation{client:[u8;16]}
impl Negotiation{
    pub fn start()->Result<Self>{let mut client=[0;16];getrandom::getrandom(&mut client).map_err(|_|anyhow::anyhow!("random source unavailable"))?;Ok(Self{client})}
    pub fn client_nonce(&self)->[u8;16]{self.client}
    /// Caller must first authenticate/decode the response and decrypt 3.4 payload.
    /// Returns finish HMAC and derived session key; do not use session key until finish sent.
    pub fn finish(self,version:Version,key:&[u8;16],response:&Frame)->Result<([u8;32],[u8;16])>{
        if response.command!=4||response.retcode!=Some(0)||response.payload.len()!=48{bail!("invalid negotiation response")}
        hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,key),&self.client,&response.payload[16..]).map_err(|_|anyhow::anyhow!("invalid negotiation HMAC"))?;
        let remote=&response.payload[..16];let proof=sign(key,remote);let mut session=[0;16];
        for i in 0..16{session[i]=self.client[i]^remote[i]}
        match version{
            Version::V34=>Aes128::new(GenericArray::from_slice(key)).encrypt_block(GenericArray::from_mut_slice(&mut session)),
            Version::V35=>{
                let iv=self.client[..12].try_into()?;
                let _tag = gcm(key)?.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(iv),aead::Aad::empty(),&mut session).map_err(|_|anyhow::anyhow!("session derivation failed"))?;
            }
        }
        Ok((proof,session))
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    const KEY:&[u8;16]=b"0123456789abcdef";
    #[test]fn tinytuya_vectors(){
        for (v,ret,expected) in [
            (Version::V34,None,"000055aa000000070000000a000000367b22647073223a7b2231223a747275657d7d80389593de64b36e814eb13b15fb36e27e6e21fbd4cbfed41b450e669d0deb130000aa55"),
            (Version::V34,Some(0),"000055aa000000070000000a0000003a000000007b22647073223a7b2231223a747275657d7d5fdea4aa9d05782465ad6178534e1b49d719018346c22e7f009d510ee72b91db0000aa55"),
            (Version::V35,None,"000066990000000000070000000a0000002e000102030405060708090a0b861da06d6d56014dca172520b4e9c5487daa9e1e4f2b9e9aa224aaee4cbfd5c0858300009966"),
            (Version::V35,Some(0),"000066990000000000070000000a00000032000102030405060708090a0bfd3fc41d65565f469b043d61e2aa921774a5229f7acee6ee6ef4951e47c17114fdb843c433e500009966"),
        ]{
            let f=Frame{sequence:7,command:10,retcode:ret,payload:br#"{"dps":{"1":true}}"#.to_vec()};
            let wire=encode_iv(v,KEY,&f,[0,1,2,3,4,5,6,7,8,9,10,11]).unwrap();assert_eq!(hex::encode(&wire),expected);assert_eq!(decode(v,KEY,&wire,ret.is_some()).unwrap(),f);
            let mut bad=wire.clone();bad[25]^=1;assert!(decode(v,KEY,&bad,ret.is_some()).is_err());assert!(decode(v,KEY,&wire[..wire.len()-1],ret.is_some()).is_err());
        }
    }
    #[test]fn ecb_and_negotiation(){
        let p=b"synthetic test";let enc=encrypt34(KEY,p).unwrap();assert_eq!(decrypt34(KEY,&enc).unwrap(),p);
        let client=[1;16];let remote=[2;16];let mut payload=remote.to_vec();payload.extend(sign(KEY,&client));let response=Frame{sequence:1,command:4,retcode:Some(0),payload};
        for version in [Version::V34,Version::V35]{let (proof,k)=Negotiation{client}.finish(version,KEY,&response).unwrap();assert_eq!(hex::encode(proof),"145a6e9d98fb4aa11ddd5da2c62f14f2bbf12909e4d19c52017683a55c6062dd");assert_eq!(hex::encode(k),if version==Version::V34{"bc264f3f987bbc37422bdc899692f232"}else{"304b0fe1a86b5802d0019d631a5b4655"});}
        let mut bad=response;bad.payload[20]^=1;assert!(Negotiation{client}.finish(Version::V35,KEY,&bad).is_err());
    }
}
