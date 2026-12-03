//! Test-only Noise XK TCP peer. Never exposed in production.
use anyhow::{bail,Result};
use std::{io::{Read,Write},net::TcpListener,time::Duration};
use tuyaserver_core::noise_pairing::{responder,complete_authenticated,KEY_SIZE};
fn decode(s:&str)->Result<[u8;KEY_SIZE]>{Ok(hex::decode(s)?.try_into().map_err(|_|anyhow::anyhow!("32-byte key required"))?)}
fn get(r:&mut impl Read)->Result<Vec<u8>>{
 let mut head=[0;2];r.read_exact(&mut head)?;
 let n=u16::from_be_bytes(head) as usize;
 if n==0||n>4096{bail!("invalid frame")}
 let mut buf=vec![0;n];r.read_exact(&mut buf)?;Ok(buf)
}
fn put(w:&mut impl Write,b:&[u8])->Result<()>{
 if b.len()==0||b.len()>4096{bail!("invalid frame size")}
 w.write_all(&(b.len() as u16).to_be_bytes())?;w.write_all(b)?;w.flush()?;Ok(())
}
fn run()->Result<()>{
 let args:Vec<_>=std::env::args().collect();
 if args.len()!=3{bail!("test-only <server-private-hex> <client-public-hex>")}
 let secret=decode(&args[1])?;let client=decode(&args[2])?;
 let listener=TcpListener::bind("127.0.0.1:19986")?;
 println!("LISTEN");std::io::stdout().flush()?;
 let (mut sock,_)=listener.accept()?;
 sock.set_read_timeout(Some(Duration::from_secs(10)))?;
 sock.set_write_timeout(Some(Duration::from_secs(10)))?;
 let mut hs=responder(&secret)?;
 let mut buf=[0u8;4096];let mut plain=[0u8;4096];
 let msg=get(&mut sock)?;hs.read_message(&msg,&mut plain)?;
 let n=hs.write_message(&[],&mut buf)?;put(&mut sock,&buf[..n])?;
 let msg=get(&mut sock)?;hs.read_message(&msg,&mut plain)?;
 let mut state=complete_authenticated(hs,&[client])?;
 let msg=get(&mut sock)?;let n=state.read_message(&msg,&mut plain)?;
 if &plain[..n]!=b"interop-ping"{bail!("message mismatch")}
 let n=state.write_message(b"interop-pong",&mut buf)?;put(&mut sock,&buf[..n])?;
 println!("PASS");
 Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("FAIL: {e:#}");std::process::exit(1)}}
