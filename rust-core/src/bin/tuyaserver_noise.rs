//! Separate, opt-in Noise XK gateway for the existing authenticated HTTPS mobile API.
//! Android verifies the server static public key out of band. Existing HTTP ACLs
//! and authorization stay authoritative. This is NOT a general-purpose proxy.
use anyhow::{anyhow,bail,Context,Result};
use serde::{Deserialize,Serialize};
use snow::TransportState;
use std::{
    fs::{self,OpenOptions},io::{BufReader,Read,Write},net::{TcpListener,TcpStream},
    os::unix::fs::{DirBuilderExt,OpenOptionsExt,PermissionsExt},
    path::{Path,PathBuf},process::{Child,Command,Stdio},sync::{atomic::{AtomicUsize,Ordering},Arc},
    time::{Duration,Instant},
};
use tuyaserver_core::noise_pairing::{self,KEY_SIZE};

const MAX_FRAME:usize=32768;
const CHUNK:usize=16384;
const MAX_RESPONSE:usize=5*1024*1024;
const MAX_CLIENTS:usize=24;
const MAX_LIVE_CLIENTS:usize=5;
const DEFAULT_PORT:u16=8181;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    method:String,
    path:String,
    #[serde(default)]
    token:Option<String>,
    #[serde(default)]
    body:Option<serde_json::Value>,
    #[serde(default)]
    stream:bool,
}
#[derive(Serialize)]
struct Reply<'a> {status:u16, content_type:&'a str, length:usize, persistent:bool}

fn root()->Result<PathBuf>{
    let p=if let Some(path)=std::env::var_os("TUYA_NOISE_DIR"){PathBuf::from(path)}
    else{PathBuf::from(std::env::var_os("HOME").context("HOME missing")?).join(".local/share/tuyaserver-noise")};
    Ok(p)
}
fn ensure_private_dir(dir:&Path)->Result<()>{
    if !dir.is_dir(){fs::create_dir_all(dir)?;fs::set_permissions(dir,fs::Permissions::from_mode(0o700))?;}
    let m=fs::symlink_metadata(dir)?;
    if !m.is_dir()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0{
        bail!("Noise state directory must be a real private 0700 directory");
    }
    Ok(())
}
fn safe_read(file:&Path,max:usize)->Result<String>{
    let m=fs::symlink_metadata(file)?;
    if !m.is_file()||m.file_type().is_symlink()||m.permissions().mode()&0o077!=0||m.len() as usize>max{
        bail!("Noise state file is not a private regular file");
    }
    Ok(fs::read_to_string(file)?)
}
fn safe_write_new(file:&Path,data:&str)->Result<()>{
    let mut out=OpenOptions::new().write(true).create_new(true).mode(0o600).open(file)?;
    out.write_all(data.as_bytes())?;out.sync_all()?;Ok(())
}
fn safe_replace(file:&Path,data:&str)->Result<()>{
    let tmp=file.with_extension("tmp");
    let _=fs::remove_file(&tmp);
    safe_write_new(&tmp,data)?;
    fs::rename(&tmp,file)?;Ok(())
}
fn decode(key:&str)->Result<[u8;KEY_SIZE]> {
    let b=hex::decode(key.trim())?;
    Ok(b.try_into().map_err(|_|anyhow!("Expected 32-byte hexadecimal key"))?)
}
fn load_secret(dir:&Path)->Result<[u8;KEY_SIZE]>{decode(&safe_read(&dir.join("server.key"),256)?)}
fn load_public(dir:&Path)->Result<[u8;KEY_SIZE]>{decode(&safe_read(&dir.join("server.pub"),256)?)}
fn load_clients(dir:&Path)->Result<Vec<[u8;KEY_SIZE]>>{
    let path=dir.join("clients.txt");
    if !path.exists(){return Ok(vec![])}
    let raw=safe_read(&path,32*1024)?;
    let mut keys=vec![];
    for line in raw.lines(){
        let key=decode(line)?;
        if keys.contains(&key){bail!("Duplicate Noise client key")}
        keys.push(key);
        if keys.len()>128{bail!("Too many enrolled clients")}
    }
    Ok(keys)
}
fn change_client(dir:&Path,key:[u8;KEY_SIZE],add:bool)->Result<()>{
    let mut keys=load_clients(dir)?;
    if add {
        if !keys.contains(&key){keys.push(key);}
        if keys.len()>128{bail!("Too many enrolled clients")}
    }else{
        if !keys.contains(&key){bail!("Device public key not enrolled")}
        keys.retain(|k|k!=&key);
    }
    let out=keys.iter().map(hex::encode).collect::<Vec<_>>().join("\n");
    safe_replace(&dir.join("clients.txt"), &if out.is_empty(){String::new()}else{out+"\n"})?;
    println!("Enrolled devices: {}",keys.len());Ok(())
}
fn domain_valid(s:&str)->bool{
    !s.is_empty()&&s.len()<=253&&!s.starts_with('-')&&!s.ends_with('-')
    && !s.contains("..")&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'.'||b==b'-')
}
fn show_qr(dir:&Path,host:&str,port:u16)->Result<()>{
    if !domain_valid(host)||port==0{bail!("Invalid public hostname/port")}
    let pk=load_public(dir)?;
    let uri=format!("tuya-noise://pair?host={host}&port={port}&key={}",hex::encode(pk));
    let qr=qrcode::QrCode::new(uri.as_bytes()).map_err(|e|anyhow!("Invalid pairing QR: {e:?}"))?;
    println!("Server public key (safe to share): {}",hex::encode(pk));
    println!("Pairing URI: {uri}");
    let w=qr.width();
    for y in 0..w{
        print!("  ");
        for x in 0..w{
            print!("{}",if qr[(x,y)]==qrcode::Color::Dark {"██"}else{"  "});
        }
        println!();
    }
    Ok(())
}
// One monotonic deadline per phase, not a new timeout for every partial read/write.
fn remaining(deadline:Instant)->Result<Duration>{
    let left=deadline.saturating_duration_since(Instant::now());
    if left.is_zero(){bail!("Noise I/O deadline exceeded")}
    Ok(left)
}
fn read_until(stream:&mut TcpStream,mut bytes:&mut [u8],deadline:Instant)->Result<()>{
    while !bytes.is_empty(){
        stream.set_read_timeout(Some(remaining(deadline)?))?;
        match stream.read(bytes){
            Ok(0)=>bail!("Noise peer closed connection"),
            Ok(n)=>bytes=&mut bytes[n..],
            Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,
            Err(e)=>return Err(e.into()),
        }
    }
    Ok(())
}
fn write_until(stream:&mut TcpStream,mut bytes:&[u8],deadline:Instant)->Result<()>{
    while !bytes.is_empty(){
        stream.set_write_timeout(Some(remaining(deadline)?))?;
        match stream.write(bytes){
            Ok(0)=>bail!("Noise peer closed connection"),
            Ok(n)=>bytes=&bytes[n..],
            Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,
            Err(e)=>return Err(e.into()),
        }
    }
    Ok(())
}
fn put(stream:&mut TcpStream,data:&[u8],deadline:Instant)->Result<()>{
    if data.is_empty()||data.len()>MAX_FRAME{bail!("Frame length invalid")}
    // Keep the length prefix and payload in a single TCP write buffer.
    let mut frame=Vec::with_capacity(data.len()+2);
    frame.extend_from_slice(&(data.len() as u16).to_be_bytes());
    frame.extend_from_slice(data);
    write_until(stream,&frame,deadline)
}
fn get(stream:&mut TcpStream,deadline:Instant)->Result<Vec<u8>>{
    let mut head=[0u8;2];read_until(stream,&mut head,deadline)?;
    let n=u16::from_be_bytes(head) as usize;
    if n==0||n>MAX_FRAME{bail!("Invalid frame size")}
    let mut result=vec![0;n];read_until(stream,&mut result,deadline)?;Ok(result)
}
fn send_encrypted(sock:&mut TcpStream,noise:&mut TransportState,data:&[u8],deadline:Instant)->Result<()>{
    if data.len()>CHUNK{bail!("Too much encrypted data")}
    let mut ciphertext=vec![0u8;data.len()+16];
    let n=noise.write_message(data,&mut ciphertext)?;
    put(sock,&ciphertext[..n],deadline)
}
fn receive_encrypted(sock:&mut TcpStream,noise:&mut TransportState,deadline:Instant)->Result<Vec<u8>>{
    let frame=get(sock,deadline)?;
    let mut decoded=vec![0u8;frame.len()];
    let n=noise.read_message(&frame,&mut decoded)?;
    decoded.truncate(n);Ok(decoded)
}
#[cfg(test)]
mod io_tests{
    use super::*;
    #[test]
    fn noise_path_limits_and_private_response_directory()->Result<()>{
        let call=|path:&str|Call{method:"GET".into(),path:path.into(),token:None,body:None,stream:false};
        for path in ["/api/v1/event-feed?alert=0&compound=1&zigbee=2","/api/v1/climate/history?id=zigbee%3Agateway%2Fchild","/api/v1/site-plans/42"]{assert!(valid_call(&call(path)).is_ok(),"{path}");}
        for path in ["/api/v1/%2e%2e/devices","/api/v1/%252e%252e/devices","/api/v1/../devices","/api/v1//devices","/api/v1/devices?x=%0","/api/v1/devices?x=%zz","/api/v1/devices?x=#foo","/api/login","https://example.test/api/v1/devices"]{assert!(valid_call(&call(path)).is_err(),"{path}");}
        let mut bad=call("/api/v1/devices");bad.body=Some(serde_json::json!({}));assert!(valid_call(&bad).is_err());
        let p=response_directory()?;assert_eq!(fs::metadata(&p.0)?.permissions().mode()&0o777,0o700);
        Ok(())
    }
    #[test]
    fn streaming_scope_and_slots(){
        let call=|path:&str|Call{method:"GET".into(),path:path.into(),token:Some("A".repeat(43)),body:None,stream:true};
        assert!(valid_call(&call("/api/v1/video/cam_123/live?stream=sub&hevc=true")).is_ok());
        for path in ["/api/v1/health","/api/v1/video/cam_123/live-clip?stream=sub&hevc=true","/api/v1/video/cam_123/live?stream=main&hevc=false&extra=1","/api/v1/video/../live?stream=main&hevc=false"]{assert!(valid_call(&call(path)).is_err())}
        let mut bad=call("/api/v1/video/cam_123/live?stream=main&hevc=false");bad.token=None;assert!(valid_call(&bad).is_err());
        let count=AtomicUsize::new(0);let permits=(0..MAX_LIVE_CLIENTS).map(|_|live_permit(&count).unwrap()).collect::<Vec<_>>();
        assert!(live_permit(&count).is_none());drop(permits);assert_eq!(count.load(Ordering::Acquire),0);
    }
    #[test]
    fn bounded_frame_io_and_expired_deadline()->Result<()>{
        let listener=TcpListener::bind("127.0.0.1:0")?;
        let mut peer=TcpStream::connect(listener.local_addr()?)?;
        let (mut server,_)=listener.accept()?;
        let deadline=Instant::now()+Duration::from_secs(2);
        put(&mut peer,b"valid",deadline)?;
        assert_eq!(get(&mut server,deadline)?,b"valid");
        peer.write_all(&[0,4,1])?;
        let short=Instant::now()+Duration::from_millis(100);
        assert!(get(&mut server,short).is_err());
        assert!(get(&mut server,Instant::now()).is_err());
        assert!(put(&mut peer,b"x",Instant::now()).is_err());
        Ok(())
    }
}
fn valid_call(c:&Call)->Result<()>{
    if c.method!="GET"&&c.method!="POST"{bail!("Unsupported method")}
    let (path,query)=c.path.split_once('?').unwrap_or((&c.path,""));
    // Route components are plain slugs/decimal IDs. Encoded separators are
    // allowed only in query values, where the authenticated backend validates
    // them (e.g. climate history's zigbee:gateway/child source).
    if c.path.len()>2048||!path.starts_with("/api/v1/")||path.ends_with('/')||
        path.contains("//")||!path.bytes().all(|b|b.is_ascii_alphanumeric()||b"/_-".contains(&b))||
        !query.bytes().all(|b|b.is_ascii_alphanumeric()||b"=&_%:.-+".contains(&b)){
        bail!("Invalid API path")
    }
    let b=query.as_bytes();
    for (i,x) in b.iter().enumerate(){
        if *x==b'%'&&!b.get(i+1..i+3).is_some_and(|h|h.iter().all(u8::is_ascii_hexdigit)){bail!("Invalid query escape")}
    }
    if c.method=="GET"&&c.body.is_some(){bail!("Unexpected GET body")}
    if let Some(t)=&c.token{
        if t.len()!=43||!t.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'){
            bail!("Invalid bearer token")
        }
    }
    if c.stream&&!live_call(c){bail!("Streaming is restricted to authenticated camera live video")}
    // No tunneled web cookies, no user-supplied HTTP host, URL, headers or redirects.
    Ok(())
}
fn live_call(c:&Call)->bool{
    if c.method!="GET"||c.token.is_none()||c.body.is_some(){return false}
    let Some((path,q))=c.path.split_once('?')else{return false};
    let Some(id)=path.strip_prefix("/api/v1/video/").and_then(|v|v.strip_suffix("/live"))else{return false};
    !id.is_empty()&&id.len()<=128&&id.bytes().all(|b|b.is_ascii_alphanumeric()||b"_-".contains(&b))&&
        matches!(q,"stream=main&hevc=false"|"stream=sub&hevc=false"|"stream=main&hevc=true"|"stream=sub&hevc=true")
}
struct LivePermit<'a>(&'a AtomicUsize);
impl Drop for LivePermit<'_>{fn drop(&mut self){self.0.fetch_sub(1,Ordering::AcqRel);}}
fn live_permit(active:&AtomicUsize)->Option<LivePermit<'_>>{
    if active.fetch_add(1,Ordering::AcqRel)>=MAX_LIVE_CLIENTS{
        active.fetch_sub(1,Ordering::AcqRel);None
    }else{Some(LivePermit(active))}
}
struct LiveChild(Child);
impl Drop for LiveChild{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
fn streaming_reply(sock:&mut TcpStream,transport:&mut TransportState,status:u16,kind:&str,length:i64)->Result<()>{
    let meta=serde_json::to_vec(&serde_json::json!({"status":status,"content_type":kind,"length":length,"stream":true}))?;
    send_encrypted(sock,transport,&meta,Instant::now()+Duration::from_secs(8))
}
// Curl verifies the same pinned local certificate as ordinary Noise requests.
// The media body goes directly from a bounded pipe into authenticated frames.
fn execute_live(c:Call,cert:&Path,port:u16,sock:&mut TcpStream,transport:&mut TransportState,active:&AtomicUsize)->Result<()>{
    valid_call(&c)?;
    let Some(_permit)=live_permit(active)else{return streaming_reply(sock,transport,429,"application/json",0)};
    let work=response_directory()?;
    let auth_file=work.0.join("auth-header");
    safe_write_new(&auth_file,&format!("Authorization: Bearer {}\n",c.token.as_deref().context("Missing token")?))?;
    let url=format!("https://127.0.0.1:{port}{}",c.path);
    let mut child=LiveChild(Command::new("/usr/bin/curl")
        .args(["-q","--silent","--globoff","--noproxy","*","--proxy","","--proto","=https","--http1.1","--no-buffer","--include","--connect-timeout","3","--max-time","300","--speed-time","15","--speed-limit","1"])
        .arg("--cacert").arg(cert).arg("--header").arg(format!("@{}",auth_file.display())).arg(&url)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?);
    let mut output=BufReader::new(child.0.stdout.take().context("Missing media pipe")?);
    let mut headers=Vec::new();
    // Read exactly through the header delimiter, with an explicit size limit.
    while !headers.ends_with(b"\r\n\r\n"){
        let mut b=[0];output.read_exact(&mut b)?;headers.push(b[0]);
        if headers.len()>8192{bail!("Media headers exceed limit")}
    }
    let text=std::str::from_utf8(&headers)?;
    let mut lines=text.lines();
    let status:u16=lines.next().context("Missing HTTP status")?.split_whitespace().nth(1).context("Missing status")?.parse()?;
    if !(100..=599).contains(&status){bail!("Invalid HTTP status")}
    if status!=200{return streaming_reply(sock,transport,status,"application/json",0)}
    let kind=lines.filter_map(|l|l.split_once(':')).find(|(k,_)|k.eq_ignore_ascii_case("content-type")).map(|(_,v)|v.trim()).context("Missing video content type")?;
    if kind!="video/mp4"{return streaming_reply(sock,transport,502,"application/json",0)}
    streaming_reply(sock,transport,200,"video/mp4",-1)?;
    let deadline=Instant::now()+Duration::from_secs(300);
    let mut buf=zeroize::Zeroizing::new(vec![0u8;CHUNK]);
    loop{
        let n=output.read(&mut buf[..])?;
        if n==0{break}
        if Instant::now()>=deadline{bail!("Live video deadline")}
        send_encrypted(sock,transport,&buf[..n],deadline.min(Instant::now()+Duration::from_secs(8)))?;
    }
    if !child.0.wait()?.success(){bail!("Local live stream ended unexpectedly")}
    // Authenticated empty frame is normal EOF. Socket loss is not normal EOF.
    send_encrypted(sock,transport,&[],Instant::now()+Duration::from_secs(8))
}
struct PrivateResponse(PathBuf);
impl Drop for PrivateResponse {
    fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}
}
fn response_directory()->Result<PrivateResponse>{
    let mut nonce=[0u8;16];getrandom::getrandom(&mut nonce)?;
    let dir=std::env::temp_dir().join(format!("tuya-noise-{}",hex::encode(nonce)));
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    Ok(PrivateResponse(dir))
}
fn execute(c:Call,cert:&Path,port:u16)->Result<(u16,String,Vec<u8>)>{
    valid_call(&c)?;
    // Existing TuyaServer uses an older self-signed local CA:TRUE leaf.
    // Curl's pinned --cacert validation supports that deployment. The
    // request target is fixed at 127.0.0.1 and never comes from the client.
    let work=response_directory()?;
    let headers=work.0.join("headers");
    let reply=work.0.join("reply");
    let url=format!("https://127.0.0.1:{port}{}",c.path);
    let mut cmd=Command::new("/usr/bin/curl");
    cmd.arg("-q").arg("--silent").arg("--show-error").arg("--globoff")
        .arg("--noproxy").arg("*").arg("--proxy").arg("")
        .arg("--proto").arg("=https").arg("--http1.1")
        .arg("--cacert").arg(cert)
        .arg("--connect-timeout").arg("3").arg("--max-time").arg("35")
        .arg("--max-filesize").arg(MAX_RESPONSE.to_string())
        .arg("--request").arg(&c.method)
        .arg("--dump-header").arg(&headers)
        .arg("--output").arg(&reply)
        .arg("--write-out").arg("%{http_code}");
    if let Some(token)=c.token {
        // Never expose bearer tokens in /proc/<pid>/cmdline.
        let auth_file=work.0.join("auth-header");
        safe_write_new(&auth_file,&format!("Authorization: Bearer {token}\n"))?;
        cmd.arg("--header").arg(format!("@{}",auth_file.display()));
    }
    let body=if c.method=="POST"{
        let body=c.body.unwrap_or(serde_json::json!({})).to_string();
        if body.len()>8192{bail!("Request body too large")}
        cmd.arg("--header").arg("X-Tuya-Request: 1")
            .arg("--header").arg("Content-Type: application/json")
            .arg("--data-binary").arg("@-");
        Some(body)
    }else{None};
    cmd.arg(&url).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if body.is_some(){Stdio::piped()}else{Stdio::null()});
    let mut child=cmd.spawn().context("Cannot spawn HTTPS verifier")?;
    if let Some(bytes)=body {
        let mut stdin=child.stdin.take().context("Missing verifier input pipe")?;
        stdin.write_all(bytes.as_bytes())?;
        drop(stdin);
    }
    let result=child.wait_with_output()?;
    if !result.status.success(){
        bail!("Cannot reach authenticated local TuyaServer API");
    }
    let status: u16=std::str::from_utf8(&result.stdout)?.trim().parse()?;
    if !(100..=599).contains(&status){bail!("Invalid API status code")}
    let contents=fs::read(&reply)?;
    if contents.len()>MAX_RESPONSE{bail!("API response exceeds limit")}
    let mut ty="application/octet-stream".to_string();
    for line in String::from_utf8_lossy(&fs::read(&headers)?).lines(){
        if let Some((name,value))=line.split_once(':'){
            if name.eq_ignore_ascii_case("content-type"){
                ty=value.trim().to_string();
            }
        }
    }
    if ty.len()>120{bail!("Invalid API content type")}
    Ok((status,ty,contents))
}
fn handle(mut sock:TcpStream,secret:&[u8;KEY_SIZE],clients:&[[u8;KEY_SIZE]],cert:&Path,backend:u16,live:&AtomicUsize,dir:&Path)->Result<()>{
    sock.set_nodelay(true)?;
    let handshake_deadline=Instant::now()+Duration::from_secs(40);
    let mut hs=noise_pairing::responder(secret)?;
    let mut plain=vec![0u8;MAX_FRAME];
    let msg=get(&mut sock,handshake_deadline)?;if hs.read_message(&msg,&mut plain)?!=0{bail!("Unexpected handshake data")}
    let mut ciphertext=vec![0u8;MAX_FRAME];
    let n=hs.write_message(&[],&mut ciphertext)?;
    put(&mut sock,&ciphertext[..n],handshake_deadline)?;
    let msg=get(&mut sock,handshake_deadline)?;if hs.read_message(&msg,&mut plain)?!=0{bail!("Unexpected handshake data")}
    let peer=hs.get_remote_static().ok_or_else(||anyhow!("Missing peer identity"))?.to_vec();
    let mut transport=noise_pairing::complete_authenticated(hs,clients)?;
    for index in 0..64 {
    if index>0 && !load_clients(dir)?.iter().any(|key|key.as_slice()==peer.as_slice()){bail!("Client enrollment revoked")}

    let request=match receive_encrypted(&mut sock,&mut transport,Instant::now()+Duration::from_secs(if index==0{40}else{15})){Ok(r)=>r,Err(_) if index>0=>return Ok(()),Err(e)=>return Err(e)};
    if !load_clients(dir)?.iter().any(|key|key.as_slice()==peer.as_slice()){bail!("Client enrollment revoked")}
    if request.len()>8192{bail!("Request exceeds limit")}
    let c:Call=serde_json::from_slice(&request)?;
    if c.stream{return execute_live(c,cert,backend,&mut sock,&mut transport,live)}
    let ptz_phase=if c.path=="/api/v1/cameras/ptz" { Some(c.body.as_ref().and_then(|b|b.get("phase")).and_then(|v|v.as_str()).map(|v|match v{"start"=>"start","keep"=>"keep","stop"=>"stop",_=>"step"}).unwrap_or("step")) } else {None};
    let started=Instant::now();
    let (status,content_type,body)=execute(c,cert,backend)?;
    if let Some(phase)=ptz_phase {eprintln!("Noise PTZ phase={} status={} elapsed_ms={}",phase,status,started.elapsed().as_millis());}
    let backend_ms=started.elapsed().as_millis();
    let header=serde_json::to_vec(&Reply{status,content_type:&content_type,length:body.len(),persistent:index<63})?;
    let response_deadline=Instant::now()+Duration::from_secs(40);
    send_encrypted(&mut sock,&mut transport,&header,response_deadline)?;
    for bytes in body.chunks(CHUNK){send_encrypted(&mut sock,&mut transport,bytes,response_deadline)?;}
    eprintln!("Noise API status={} bytes={} backend_ms={} total_ms={} session_request={}",status,body.len(),backend_ms,started.elapsed().as_millis(),index+1);
    }
    Ok(())
}
fn serve(dir:&Path,port:u16,backend:u16,cert:&Path)->Result<()>{
    if port==0||port==backend||backend==0{bail!("Port configuration invalid")}
    let secret=load_secret(dir)?;let _=load_public(dir)?;
    let clients=load_clients(dir)?;
    // An empty allowlist is safe: every handshake is rejected until enrollment.
    if !cert.is_file(){bail!("Local HTTPS certificate missing")}
    // Expose only encrypted Noise handshakes. The HTTP API stays on localhost HTTPS.
    let address=format!("0.0.0.0:{port}");
    let listener=TcpListener::bind(&address)?;
    println!("Noise gateway serving on {address} with {} enrolled device(s)",clients.len());
    let active=Arc::new(AtomicUsize::new(0));
    let live=Arc::new(AtomicUsize::new(0));
    for incoming in listener.incoming(){
        let sock=match incoming{Ok(s)=>s,Err(_)=>continue};
        if active.fetch_add(1,Ordering::AcqRel)>=MAX_CLIENTS{
            active.fetch_sub(1,Ordering::AcqRel);
            drop(sock);continue
        }
        let dir=dir.to_path_buf();
        let cert=cert.to_path_buf();
        let state=active.clone();let live=live.clone();
        let id=secret;
        std::thread::spawn(move||{
            let result=load_clients(&dir).and_then(|keys|handle(sock,&id,&keys,&cert,backend,&live,&dir));
            if let Err(err)=result{eprintln!("Noise connection rejected: {}",err);}
            state.fetch_sub(1,Ordering::AcqRel);
        });
    }
    Ok(())
}
fn run()->Result<()>{
    let args=std::env::args().collect::<Vec<_>>();
    if args.len()==2&&args[1]=="--version"{println!("{}",env!("CARGO_PKG_VERSION"));return Ok(())}
    let dir=root()?;
    match args.get(1).map(|s|s.as_str()){
        Some("init") if args.len()==2=>{
            ensure_private_dir(&dir)?;
            if dir.join("server.key").exists()||dir.join("server.pub").exists(){bail!("Identity exists; refusing overwrite")}
            let id=noise_pairing::generate_identity()?;
            safe_write_new(&dir.join("server.key"),&format!("{}\n",hex::encode(id.private)))?;
            safe_write_new(&dir.join("server.pub"),&format!("{}\n",hex::encode(id.public)))?;
            println!("New Noise identity created locally; server public key available via show")
        }
        Some("show") if args.len()==3||args.len()==4=>{
            ensure_private_dir(&dir)?;
            let port=args.get(3).map(|s|s.parse()).transpose()?.unwrap_or(DEFAULT_PORT);
            show_qr(&dir,&args[2],port)?
        }
        Some("enroll") if args.len()==3=>{
            ensure_private_dir(&dir)?;let _=load_secret(&dir)?;
            change_client(&dir,decode(&args[2])?,true)?
        }
        Some("revoke") if args.len()==3=>{
            ensure_private_dir(&dir)?;change_client(&dir,decode(&args[2])?,false)?
        }
        Some("list") if args.len()==2=>{
            ensure_private_dir(&dir)?;
            for key in load_clients(&dir)?{println!("{}",hex::encode(key))}
        }
        Some("serve") if (2..=3).contains(&args.len())=>{
            ensure_private_dir(&dir)?;
            let port=args.get(2).map(|s|s.parse()).transpose()?.unwrap_or(DEFAULT_PORT);
            let backend=std::env::var("TUYA_NOISE_BACKEND_PORT").unwrap_or_else(|_|"8080".into()).parse()?;
            let cert=std::env::var_os("TUYA_NOISE_LOCAL_CERT").map(PathBuf::from)
                .unwrap_or(PathBuf::from(std::env::var_os("HOME").context("HOME missing")?)
                .join(".local/share/tuyaserver-rust-production/cert.pem"));
            serve(&dir,port,backend,&cert)?
        }
        _=>bail!("Usage: tuyaserver_noise init | show <hostname> [port] | enroll <client-public-hex> | revoke <client-public-hex> | list | serve [port] | --version")
    }
    Ok(())
}
fn main(){if let Err(e)=run(){eprintln!("TuyaServer Noise: {e:#}");std::process::exit(1)}}

#[test]
fn ptz_is_an_authenticated_non_streaming_post() {
    let mut call=Call{method:"POST".into(),path:"/api/v1/cameras/ptz".into(),
        token:Some("A".repeat(43)),body:Some(serde_json::json!({"direction":"left","confirmed":true})),stream:false};
    assert!(valid_call(&call).is_ok());
    call.stream=true;
    assert!(valid_call(&call).is_err());
    call.stream=false;
    call.path="/api/cameras/ptz".into();
    assert!(valid_call(&call).is_err());
}
