//! Production-only HTTP upgrade hint on the existing TLS port.
//! Plaintext connections never reach the application, sessions or device APIs.
use axum_server::accept::Accept;
use std::{collections::BTreeSet,future::Future,io,pin::Pin,sync::Arc,time::Duration};
use tokio::{io::{AsyncReadExt,AsyncWriteExt},net::TcpStream,time::timeout};
#[derive(Clone)]
pub(super) struct HttpsOnly{hosts:Arc<BTreeSet<String>>}
impl HttpsOnly{pub(super) fn new(hosts:BTreeSet<String>)->Self{Self{hosts:Arc::new(hosts)}}}
fn response(bytes:&[u8],hosts:&BTreeSet<String>)->String{
    let mut headers=[httparse::EMPTY_HEADER;64];
    let mut req=httparse::Request::new(&mut headers);
    let result=req.parse(bytes);
    let mut location=None;
    let status=if !matches!(result,Ok(httparse::Status::Complete(_))){"400 Bad Request"}else{
        let mut h=req.headers.iter().filter(|h|h.name.eq_ignore_ascii_case("host"));
        let host=h.next().and_then(|h|std::str::from_utf8(h.value).ok()).map(str::to_ascii_lowercase);
        if h.next().is_some()||!host.as_ref().is_some_and(|h|hosts.contains(h))||!req.path.is_some_and(|p|p.starts_with('/')&&!p.starts_with("//")){
            "400 Bad Request"
        }else if !matches!(req.method,Some("GET"|"HEAD")){
            // Never redirect a plaintext command or login request.
            "426 Upgrade Required"
        }else{
            location=host.map(|h|format!("Location: https://{h}/\r\n"));
            "302 Found"
        }
    };
    format!("HTTP/1.1 {status}\r\n{}Connection: close\r\nCache-Control: no-store\r\nContent-Length: 0\r\n\r\n",location.unwrap_or_default())
}
async fn classify(mut stream:TcpStream,hosts:Arc<BTreeSet<String>>)->io::Result<TcpStream>{
    let mut first=[0u8;1];
    if stream.peek(&mut first).await?==0{return Err(io::ErrorKind::UnexpectedEof.into())}
    if first[0]==0x16{return Ok(stream)} // TLS ClientHello; original TLS acceptor handles it.
    if !first[0].is_ascii_uppercase(){return Err(io::ErrorKind::InvalidData.into())}
    let mut data=Vec::with_capacity(1024);let mut buf=[0u8;1024];
    while data.len()<8192{
        let n=stream.read(&mut buf).await?;
        if n==0{break}
        data.extend_from_slice(&buf[..n]);
        if data.windows(4).any(|w|w==b"\r\n\r\n"){break}
    }
    let reply=if data.len()<=8192{response(&data,&hosts)}else{response(b"",&hosts)};
    stream.write_all(reply.as_bytes()).await?;
    stream.shutdown().await?;
    Err(io::Error::new(io::ErrorKind::ConnectionAborted,"plaintext HTTP handled without application access"))
}
impl<S:Send+'static> Accept<TcpStream,S> for HttpsOnly{
    type Stream=TcpStream;
    type Service=S;
    type Future=Pin<Box<dyn Future<Output=io::Result<(TcpStream,S)>>+Send>>;
    fn accept(&self,stream:TcpStream,service:S)->Self::Future{
        let hosts=self.hosts.clone();
        Box::pin(async move{
            let stream=timeout(Duration::from_secs(5),classify(stream,hosts)).await.map_err(|_|io::Error::from(io::ErrorKind::TimedOut))??;
            Ok((stream,service))
        })
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn redirect_only_safe_methods_and_known_host(){
        let hosts=BTreeSet::from(["test.local:8080".into()]);
        let r=response(b"GET / HTTP/1.1\r\nHost: test.local:8080\r\n\r\n",&hosts);
        assert!(r.starts_with("HTTP/1.1 302"));assert!(r.contains("Location: https://test.local:8080/\r\n"));
        for bad in [b"GET / HTTP/1.1\r\nHost: bad.local:8080\r\n\r\n".as_slice(),b"GET / HTTP/1.1\r\nHost: test.local:8080\r\nHost: bad.local\r\n\r\n",b"GET http://bad.local/ HTTP/1.1\r\nHost: test.local:8080\r\n\r\n"]{assert!(response(bad,&hosts).starts_with("HTTP/1.1 400"));}
        let r=response(b"POST /api/login HTTP/1.1\r\nHost: test.local:8080\r\n\r\n",&hosts);
        assert!(r.starts_with("HTTP/1.1 426"));assert!(!r.contains("Location:"));
    }
}
