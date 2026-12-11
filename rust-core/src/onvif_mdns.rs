//! Bounded legacy-unicast DNS-SD browse for advertised RTSP services.
use super::*;
const SERVICE:&[u8]=b"\x05_rtsp\x04_tcp\x05local\x00";
const MAX:usize=4096;
fn u16_at(p:&[u8],i:usize)->Option<u16>{Some(u16::from_be_bytes(p.get(i..i+2)?.try_into().ok()?))}
fn u32_at(p:&[u8],i:usize)->Option<u32>{Some(u32::from_be_bytes(p.get(i..i+4)?.try_into().ok()?))}
fn name(p:&[u8],at:usize)->Option<(Vec<Vec<u8>>,usize)>{
 let mut cursor=at;let mut next=None;let mut labels=vec![];let mut expanded=1usize;let mut jumps=0;
 loop{
  let n=*p.get(cursor)?;
  if n==0{return Some((labels,next.unwrap_or(cursor+1)))}
  if n&0xc0==0xc0{
   let target=(usize::from(n&0x3f)<<8)|usize::from(*p.get(cursor+1)?);
   if target<12||target>=cursor||jumps>=16{return None}
   if next.is_none(){next=Some(cursor+2)}cursor=target;jumps+=1;continue
  }
  if n>63{return None}
  let n=usize::from(n);expanded+=n+1;if expanded>255{return None}
  let value=p.get(cursor+1..cursor+1+n)?.iter().map(u8::to_ascii_lowercase).collect();
  labels.push(value);cursor+=1+n;
 }
}
fn service(labels:&[Vec<u8>])->bool{
 labels.len()==3&&labels[0]==b"_rtsp"&&labels[1]==b"_tcp"&&labels[2]==b"local"
}
fn query(id:u16)->Vec<u8>{
 let mut q=vec![];q.extend(id.to_be_bytes());q.extend([0,0,0,1,0,0,0,0,0,0]);
 q.extend(SERVICE);q.extend([0,12,0,1]);q
}
fn reply(p:&[u8],id:u16)->bool{
 if p.len()>MAX||p.len()<12||u16_at(p,0)!=Some(id){return false}
 let flags=u16_at(p,2).unwrap();if flags&0xfa0f!=0x8000{return false}
 let q=usize::from(u16_at(p,4).unwrap());
 let answers=usize::from(u16_at(p,6).unwrap());
 let total=answers+usize::from(u16_at(p,8).unwrap())+usize::from(u16_at(p,10).unwrap());
 if q>4||answers==0||total>64{return false}
 let mut pos=12;let mut found=false;
 for _ in 0..q{
  let Some((_,end))=name(p,pos)else{return false};
  if p.get(end..end+4).is_none(){return false}pos=end+4;
 }
 for i in 0..total{
  let Some((owner,end))=name(p,pos)else{return false};
  let Some(ty)=u16_at(p,end)else{return false};let Some(class)=u16_at(p,end+2)else{return false};
  let Some(ttl)=u32_at(p,end+4)else{return false};let Some(len)=u16_at(p,end+8)else{return false};
  let start=end+10;let end=start+usize::from(len);if p.get(start..end).is_none(){return false}
  if i<answers&&ty==12&&class&0x7fff==1&&ttl>0&&service(&owner){
   let Some((target,used))=name(p,start)else{return false};
   if used!=end{return false}
   if target.len()==4&&service(&target[1..])&&!target[0].is_empty(){found=true}
  }
  pos=end;
 }
 found&&pos==p.len()
}
pub(super) fn discover(nets:&[Network])->anyhow::Result<Vec<Value>>{
 let mut random=[0;2];getrandom::getrandom(&mut random).map_err(|_|anyhow::anyhow!("random unavailable"))?;
 let id=u16::from_be_bytes(random).max(1);
 let socket=UdpSocket::bind("0.0.0.0:0")?;socket.set_multicast_ttl_v4(1)?;
 socket.send_to(&query(id),("224.0.0.251",5353))?;
 let end=Instant::now()+Duration::from_secs(4);let mut packet=[0;MAX+1];let mut found=BTreeMap::new();
 for _ in 0..128{
  let left=end.saturating_duration_since(Instant::now());if left.is_zero(){break}
  socket.set_read_timeout(Some(left))?;
  let(n,src)=match socket.recv_from(&mut packet){Ok(v)=>v,Err(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut)=>break,Err(e)=>return Err(e.into())};
  let SocketAddr::V4(src)=src else{continue};let ip=*src.ip();
  if src.port()==5353&&allowed(ip,nets)&&reply(&packet[..n],id){found.insert(ip,());}
 }
 Ok(found.into_keys().map(|ip|json!({"address":ip.to_string(),"protocol":"mdns","mdns":true,"verified":false})).collect())
}
#[cfg(test)]mod tests{
 use super::*;
 fn fixture(id:u16)->Vec<u8>{
  let mut p=query(id);p[2]=0x84;p[7]=1;
  p.extend([0xc0,12,0,12,0,1,0,0,0,30,0,6,3,b'c',b'a',b'm',0xc0,12]);p
 }
 #[test]fn correlated_ptr_only(){
  let p=fixture(42);assert!(reply(&p,42));assert!(!reply(&p,43));assert!(!reply(&p[..p.len()-1],42));
  let mut wrong=p.clone();wrong[13]=b'x';assert!(!reply(&wrong,42));
  let mut zero=p.clone();let i=zero.len()-9;zero[i]=0;assert!(!reply(&zero,42));
  let mut selfptr=p.clone();let i=selfptr.len()-2;selfptr[i]=0xc0;selfptr[i+1]=i as u8;assert!(!reply(&selfptr,42));
  assert!(!reply(&vec![0;MAX+1],42));
 }
}
