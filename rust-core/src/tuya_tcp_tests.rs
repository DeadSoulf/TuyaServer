    use super::*;
    use std::{net::TcpListener,thread};
    use ring::hmac;
    const KEY:[u8;16]=*b"0123456789abcdef";
    fn receive_request(s:&mut impl Read,v:Version,key:&[u8;16])->Frame{
        let n=if v==Version::V34{16}else{18};let mut buf=vec![0;n];s.read_exact(&mut buf).unwrap();let len=u32::from_be_bytes(buf[n-4..].try_into().unwrap()) as usize;
        buf.resize(n+len+if v==Version::V35{4}else{0},0);s.read_exact(&mut buf[n..]).unwrap();
        let mut f=wire::decode(v,key,&buf,false).unwrap();
        if v==Version::V34{f.payload=wire::decrypt34(key,&f.payload).unwrap()}f
    }
    fn reply(s:&mut impl Write,v:Version,key:&[u8;16],seq:u32,cmd:u32,payload:&[u8]){
        let payload=if v==Version::V34{wire::encrypt34(key,payload).unwrap()}else{payload.to_vec()};
        let bytes=wire::encode(v,key,&Frame{sequence:seq,command:cmd,retcode:Some(0),payload}).unwrap();
        for c in bytes.chunks(7){s.write_all(c).unwrap()}
    }
    #[test]fn loopback_handshake_read_write_read(){
        for v in [Version::V34,Version::V35]{for edge in [false,true]{
            let (socket,server_socket)=if edge {
                let (a,b)=std::os::unix::net::UnixStream::pair().unwrap();
                (DeviceSocket::Edge{stream:a,prefetched:None},DeviceSocket::Edge{stream:b,prefetched:None})
            }else{
                let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
                let c=DeviceSocket::connect(addr,TIMEOUT).unwrap();let (s,_)=listener.accept().unwrap();(c,s.into())
            };
            let server=thread::spawn(move||{
                let mut s=server_socket;s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let start=receive_request(&mut s,v,&KEY);assert_eq!(start.command,3);assert_eq!(start.payload.len(),16);
                let remote=[9u8;16];let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&start.payload);
                let mut payload=remote.to_vec();payload.extend(mac.as_ref());
                reply(&mut s,v,&KEY,if v==Version::V34{0}else{start.sequence},4,&payload);
                let finish=receive_request(&mut s,v,&KEY);assert_eq!(finish.command,5);
                hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&remote,&finish.payload).unwrap();
                // Independent derivation using the documented AES operation.
                let mut session=[0;16];for i in 0..16{session[i]=remote[i]^start.payload[i]}
                if v==Version::V34{
                    use aes::{Aes128,cipher::{BlockEncrypt,KeyInit,generic_array::GenericArray}};
                    Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(GenericArray::from_mut_slice(&mut session));
                }else{
                    use ring::aead;
                    let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,&KEY).unwrap());
                    let _tag=k.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(start.payload[..12].try_into().unwrap()),aead::Aad::empty(),&mut session).unwrap();
                }
                let q=receive_request(&mut s,v,&session);assert_eq!(q.command,16);assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),json!({"cid":"child"}));
                reply(&mut s,v,&session,q.sequence,16,br#"{"data":{"cid":"child","dps":{"1":false}}}"#);
                let w=receive_request(&mut s,v,&session);assert_eq!(w.command,13);
                let body:Value=serde_json::from_slice(&w.payload[15..]).unwrap();assert_eq!(body["data"]["dps"]["1"],true);assert_eq!(body["data"]["cid"],"child");assert_eq!(body["cid"],"child");
                reply(&mut s,v,&session,w.sequence,13,b"{}");
                let q=receive_request(&mut s,v,&session);assert_eq!(q.command,16);
                reply(&mut s,v,&session,q.sequence,16,br#"{"cid":"child","dps":{"1":true}}"#);
            });
            let mut client=Session::connect_stream(socket,v,Zeroizing::new(KEY)).unwrap();
            let r=client.request(16,&query(Some("child")),false).unwrap();assert_eq!(parsed_dps(v,&r.payload,Some("child")).unwrap()["1"],false);
            client.request(13,&command(Some("child"),"1",true,123),true).unwrap();
            let r=client.request(16,&query(Some("child")),false).unwrap();assert_eq!(parsed_dps(v,&r.payload,Some("child")).unwrap()["1"],true);
            server.join().unwrap();
        }}
    }
    #[test]fn independent_sequence_only_in_single_read_probe(){
        for diagnostic in [true,false]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();
            let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let q=receive_request(&mut s,Version::V34,&KEY);
                assert_eq!(q.command,16);assert_eq!(q.sequence,3);
                reply(&mut s,Version::V34,&KEY,77,16,br#"{"dps":{"1":true}}"#);
            });
            let tcp=TcpStream::connect(addr).unwrap();
            let mut s=Session{tcp:tcp.into(),version:Version::V34,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            if diagnostic{assert!(s.single_probe(None).is_ok())}
            else{assert!(s.request(16,&query(None),false).is_err())}
            server.join().unwrap();
        }
    }
    #[test]fn gateway_empty_ack_and_header(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
        let server=thread::spawn(move||{
            let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
            let q=receive_request(&mut s,Version::V35,&KEY);assert_eq!(q.command,64);
            reply(&mut s,Version::V35,&KEY,q.sequence,64,b"");
            let mut data=b"3.5".to_vec();data.extend([0;12]);data.extend(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a"],"offline":[]}}"#);
            reply(&mut s,Version::V35,&KEY,q.sequence+1,64,&data);
        });
        let tcp=TcpStream::connect(addr).unwrap();
        let s=Session{tcp:tcp.into(),version:Version::V35,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
        let f=s.single_read_request(64,&json!({"reqType":"subdev_online_stat_query","data":{"cids":[]}})).unwrap();
        assert_eq!(parse_gateway(strip_header(Version::V35,&f.payload).unwrap()).unwrap()["a"],true);
        server.join().unwrap();
    }
    #[test]fn poll_reports_share_read_deadline_and_never_send_control(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let q=receive_request(&mut s,v,&KEY);assert_eq!(q.command,16);
                reply(&mut s,v,&KEY,4,8,br#"{"cid":"known","dps":{"10":24}}"#);
                reply(&mut s,v,&KEY,5,8,br#"{"cid":"unknown","dps":{"10":1}}"#);
                reply(&mut s,v,&KEY,6,16,br#"{"cid":"relay","dps":{"1":true}}"#);
                let mut next=[0;1];assert_eq!(s.read(&mut next).unwrap(),0);
            });
            let tcp=TcpStream::connect(addr).unwrap();let s=Session{tcp:tcp.into(),version:v,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            let known=std::collections::BTreeSet::from(["known".into()]);
            let (reply,reports)=s.read_with_reports(16,&query(Some("relay")),&known).unwrap();
            assert_eq!(parsed_dps(v,&reply.payload,Some("relay")).unwrap()["1"],true);
            assert_eq!(reports,vec![("known".into(),json!({"10":24}))]);server.join().unwrap();
        }
    }
    #[test]fn persistent_listener_retry_is_bounded_and_requires_healthy_interval(){
        let mut retry=probe::ListenerRetry::new();
        for seconds in [1,2,4,8,16,32,60,60]{assert_eq!(retry.failed(),Duration::from_secs(seconds));}
        retry.healthy(Duration::from_secs(1));assert_eq!(retry.failed(),Duration::from_secs(60));
        retry.healthy(Duration::from_secs(30));assert_eq!(retry.failed(),Duration::from_secs(1));
    }
    #[test]fn persistent_diagnostic_prototype_receives_between_heartbeats_and_closes_on_loss(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let q=receive_request(&mut s,v,&KEY);assert_eq!(q.command,9);
                reply(&mut s,v,&KEY,4,9,b"");
                reply(&mut s,v,&KEY,5,8,br#"{"cid":"known","dps":{"10":24}}"#);
                let q=receive_request(&mut s,v,&KEY);assert_eq!(q.command,9);
                reply(&mut s,v,&KEY,6,9,b"");
                reply(&mut s,v,&KEY,7,8,br#"{"cid":"known","dps":{"10":25}}"#);
                // Drop only this emulated connection; there is no physical command.
            });
            let tcp=TcpStream::connect(addr).unwrap();let mut s=Session{tcp:tcp.into(),version:v,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            let known=std::collections::BTreeSet::from(["known".into()]);let mut reports=vec![];
            assert!(probe::listen_window(&mut s,"fixture",&known,Instant::now()+Duration::from_secs(2),Duration::from_millis(100),|c,v|reports.push((c,v))).is_err());
            assert_eq!(reports,vec![("known".into(),json!({"10":24})),("known".into(),json!({"10":25}))]);
            server.join().unwrap();
        }
    }
    #[test]fn persistent_receiver_rejects_missing_heartbeat_ack(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
        let server=thread::spawn(move||{
            let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
            assert_eq!(receive_request(&mut s,Version::V35,&KEY).command,9);
            // An event is not an acknowledgement of heartbeat.
            reply(&mut s,Version::V35,&KEY,4,8,br#"{"cid":"known","dps":{"10":24}}"#);
            let mut b=[0;1];assert_eq!(s.read(&mut b).unwrap(),0);
        });
        let tcp=TcpStream::connect(addr).unwrap();let mut s=Session{tcp:tcp.into(),version:Version::V35,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
        let known=std::collections::BTreeSet::from(["known".into()]);let mut reports=vec![];
        let error=probe::listen_window(&mut s,"fixture",&known,Instant::now()+Duration::from_secs(2),Duration::from_millis(100),|c,v|reports.push((c,v))).unwrap_err();
        assert_eq!(error.to_string(),"heartbeat not acknowledged");assert_eq!(reports.len(),1);drop(s);server.join().unwrap();
    }
    #[test]fn listener_renegotiates_session_after_disconnection(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                for i in 0..2{
                    let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let start=receive_request(&mut s,v,&KEY);assert_eq!(start.command,3);
                    let remote=[9+i as u8;16];let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&start.payload);
                    let mut payload=remote.to_vec();payload.extend(mac.as_ref());
                    reply(&mut s,v,&KEY,if v==Version::V34{0}else{start.sequence},4,&payload);
                    let finish=receive_request(&mut s,v,&KEY);assert_eq!(finish.command,5);
                    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&remote,&finish.payload).unwrap();
                    let mut session=[0;16];for j in 0..16{session[j]=remote[j]^start.payload[j]}
                    if v==Version::V34{
                        use aes::{Aes128,cipher::{BlockEncrypt,KeyInit,generic_array::GenericArray}};
                        Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(GenericArray::from_mut_slice(&mut session));
                    }else{
                        use ring::aead;
                        let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,&KEY).unwrap());
                        let _tag=k.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(start.payload[..12].try_into().unwrap()),aead::Aad::empty(),&mut session).unwrap();
                    }
                    assert_eq!(receive_request(&mut s,v,&session).command,9);
                    reply(&mut s,v,&session,4,9,b"");
                    let value=json!({"cid":"known","dps":{"10":24+i}});
                    reply(&mut s,v,&session,5,8,&serde_json::to_vec(&value).unwrap());
                    // Deliberate emulator disconnect. No command 13 is accepted.
                }
            });
            let known=std::collections::BTreeSet::from(["known".into()]);let mut reports=vec![];
            for _ in 0..2{
                assert!(probe::listen_gateway_window(addr,if v==Version::V34{"3.4"}else{"3.5"},Zeroizing::new(KEY),"fixture",&known,||false,|c,p|reports.push((c,p))).is_err());
            }
            assert_eq!(reports,vec![("known".into(),json!({"10":24})),("known".into(),json!({"10":25}))]);server.join().unwrap();
        }
    }
    #[test]fn fresh_control_sends_once_and_accepts_authenticated_independent_ack(){
        for v in [Version::V34,Version::V35]{
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                let(mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                let w=receive_request(&mut s,v,&KEY);assert_eq!(w.command,13);assert_eq!(w.sequence,3);
                let body:Value=serde_json::from_slice(&w.payload[15..]).unwrap();
                assert_eq!(body["data"]["dps"]["1"],true);
                reply(&mut s,v,&KEY,99,13,b"");
                let mut next=[0u8;1];assert_eq!(s.read(&mut next).unwrap(),0);
            });
            let tcp=TcpStream::connect(addr).unwrap();
            let s=Session{tcp:tcp.into(),version:v,key:Zeroizing::new(KEY),seq:3,last_peer:None,poisoned:false};
            s.single_control(&command(None,"1",true,123)).unwrap();
            server.join().unwrap();
        }
    }
    fn simulated_handshake(s:&mut TcpStream,v:Version)->[u8;16]{
        let start=receive_request(s,v,&KEY);assert_eq!(start.command,3);
        let mut remote=[0u8;16];getrandom::getrandom(&mut remote).unwrap();
        let mac=hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&start.payload);
        let mut payload=remote.to_vec();payload.extend(mac.as_ref());reply(s,v,&KEY,0,4,&payload);
        let finish=receive_request(s,v,&KEY);assert_eq!(finish.command,5);
        hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256,&KEY),&remote,&finish.payload).unwrap();
        let mut session=[0;16];for i in 0..16{session[i]=remote[i]^start.payload[i]}
        if v==Version::V34{
            use aes::{Aes128,cipher::{BlockEncrypt,KeyInit,generic_array::GenericArray}};
            Aes128::new(GenericArray::from_slice(&KEY)).encrypt_block(GenericArray::from_mut_slice(&mut session));
        }else{
            use ring::aead;
            let k=aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM,&KEY).unwrap());
            let _tag=k.seal_in_place_separate_tag(aead::Nonce::assume_unique_for_key(start.payload[..12].try_into().unwrap()),aead::Aad::empty(),&mut session).unwrap();
        }
        session
    }
    #[test]fn authorized_control_over_three_fresh_tcp_sessions(){
        use crate::control::{authorize,execute,Command,Config,Network};
        use std::fs;
        for (v,zigbee,sys) in [(Version::V34,false,false),(Version::V34,false,true),(Version::V35,true,false)]{
            let dir=std::env::temp_dir().join(format!("tuya-control-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&dir).unwrap();
            let path=dir.join("db.sqlite");let db=rusqlite::Connection::open(&path).unwrap();
            db.execute_batch("PRAGMA user_version=22; CREATE TABLE admin(id INTEGER PRIMARY KEY,password TEXT); INSERT INTO admin VALUES(1,'test'); CREATE TABLE devices(id TEXT PRIMARY KEY,address TEXT,version TEXT,local_key BLOB,category TEXT,model TEXT,product TEXT,dps TEXT); CREATE TABLE zigbee_nodes(gateway_id TEXT,cid TEXT,category TEXT,product TEXT);").unwrap();
            let ver=if v==Version::V34{"3.4"}else{"3.5"};
            let (cat,model,product)=if zigbee{("wg2","","")}else if sys{("dlq","TO-Q-SYS-JWT","npz3qtdolailwnw3")}else{("dlq","TO-Q-SY1-JWT","jdj6ccklup7btq3a")};
            db.execute("INSERT INTO devices VALUES('test','192.0.2.4',?1,X'01',?2,?3,?4,?5)",rusqlite::params![ver,cat,model,product,r#"{"1":false,"16":false}"#]).unwrap();
            db.execute("INSERT INTO zigbee_nodes VALUES('test','child:1','kg','LnAjU2Xj3hTvIHQ1')",[]).unwrap();
            let storage=Storage::open(&path).unwrap();
            let mut cfg=Config{mobile_enabled:true,wifi_enabled:true,zigbee_enabled:true,..Default::default()};
            cfg.networks.push(Network::parse("192.0.2.0/24").unwrap());cfg.wifi_ids.insert("test".into());cfg.zigbee_ids.insert("test/child:1".into());
            let source=if zigbee{"zigbee:test/child:1"}else{"wifi:test"};
            let command=Command{source:source.into(),expected:false,value:true};
            let auth=authorize(&storage,"admin",&cfg,&command).unwrap().unwrap();
            let target=auth.target().clone();let dp=target.dp();
            let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
            let server=thread::spawn(move||{
                for step in 0..3{
                    let (mut s,_)=listener.accept().unwrap();s.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut s,v);
                    let q=receive_request(&mut s,v,&session);
                    assert_eq!(q.sequence,3);
                    if step==1{
                        assert_eq!(q.command,13);
                        let body:Value=serde_json::from_slice(strip_header(v,&q.payload).unwrap()).unwrap();
                        assert_eq!(body["data"]["dps"][dp],true);
                        assert_eq!(body["data"]["dps"].as_object().unwrap().len(),1);
                        if zigbee{assert_eq!(body["cid"],"child:1");assert_eq!(body["data"]["cid"],"child:1")}
                        reply(&mut s,v,&session,77,13,b"{}");
                    }else{
                        assert_eq!(q.command,16);
                        assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),if zigbee{json!({"cid":"child:1"})}else{json!({})});
                        let mut data=json!({"dps":{"108":"Remote_Mode","110":"Normal","11":false}});
                        data["dps"][dp]=json!(step==2);
                        if zigbee{data["cid"]=json!("child:1")}
                        reply(&mut s,v,&session,91,16,&serde_json::to_vec(&data).unwrap());
                    }
                    let mut extra=[0u8;1];assert_eq!(s.read(&mut extra).unwrap(),0);
                }
            });
            // Test-only address override; production always uses authorized IPv4 and port 6668.
            let mut transport=TcpTransport{key:Zeroizing::new(KEY),version:v,target,last:None,address:addr};
            assert_eq!(execute(&mut transport,auth,||Ok(true)),Ok(true));
            assert_eq!(transport.last_readback().unwrap()[dp],true);
            server.join().unwrap();
            drop(storage);drop(db);fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]fn sys_phase_report_is_fresh_and_bound_to_relay_state(){
        use base64ct::{Base64,Encoding};
        for v in [Version::V34,Version::V35]{
            for changed in [false,true]{
                let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
                let raw=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);let phase=raw.clone();
                let server=thread::spawn(move||{
                    let(mut tcp,_)=listener.accept().unwrap();tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut tcp,v);
                    let q=receive_request(&mut tcp,v,&session);assert_eq!(q.command,16);
                    reply(&mut tcp,v,&session,50,16,b"");
                    reply(&mut tcp,v,&session,51,16,br#"{"dps":{"16":true,"1":100}}"#);
                    let q=receive_request(&mut tcp,v,&session);assert_eq!(q.command,18);
                    assert_eq!(serde_json::from_slice::<Value>(&q.payload).unwrap(),json!({"dpId":[6]}));
                    reply(&mut tcp,v,&session,52,18,b"");
                    let report=json!({"dps":{"16":!changed,"6":phase}});
                    reply(&mut tcp,v,&session,53,8,&serde_json::to_vec(&report).unwrap());
                });
                let s=Session::connect(addr,v,Zeroizing::new(KEY)).unwrap();
                let got=read_sys_session(s,true).unwrap();
                assert_eq!(got["16"],true);
                if changed{assert!(got.get("6").is_none())}else{assert_eq!(got["6"],raw)}
                server.join().unwrap();
            }
        }
    }
    #[test]fn sys_without_optional_probe_keeps_status_and_accepts_direct_phase(){
        use base64ct::{Base64,Encoding};
        for v in [Version::V34,Version::V35]{
            for direct in [false,true]{
                let listener=TcpListener::bind("127.0.0.1:0").unwrap();let addr=listener.local_addr().unwrap();
                let raw=Base64::encode_string(&[0x08,0xfc,0,0x04,0xe2,0,0x01,0x1c]);let phase=raw.clone();
                let server=thread::spawn(move||{
                    let(mut tcp,_)=listener.accept().unwrap();tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
                    let session=simulated_handshake(&mut tcp,v);
                    assert_eq!(receive_request(&mut tcp,v,&session).command,16);
                    let mut body=json!({"dps":{"16":true,"1":100}});
                    if direct{body["dps"]["6"]=json!(phase);}
                    reply(&mut tcp,v,&session,50,16,&serde_json::to_vec(&body).unwrap());
                    let mut extra=[0u8;1];
                    assert_eq!(std::io::Read::read(&mut tcp,&mut extra).unwrap(),0,"must not send optional request");
                });
                let s=Session::connect(addr,v,Zeroizing::new(KEY)).unwrap();
                let got=read_sys_session(s,false).unwrap();
                assert_eq!(got["16"],true);
                if direct{assert_eq!(got["6"],raw)}else{assert!(got.get("6").is_none())}
                server.join().unwrap();
            }
        }
    }
    #[test]fn scene_report_rejects_wrong_conflicting_and_nested_values(){
        let known=std::collections::BTreeSet::from(["child:1".into()]);
        let good=br#"{"cid":"child:1","data":{"cid":"child:1","dps":{"1":"click","2":{"secret":"x"}}}}"#;
        let (cid,dp)=scene_report(Version::V35,good,&known).unwrap();assert_eq!(cid,"child:1");assert_eq!(dp,json!({"1":"click"}));
        for raw in [br#"{"cid":"child:2","dps":{"1":true}}"#.as_slice(),br#"{"cid":"child:1","data":{"cid":"child:2","dps":{"1":true}}}"#,br#"{"dps":{"1":true}}"#,br#"{"cid":"child:1","dps":{"1":true},"data":{"dps":{"1":false}}}"#]{assert!(scene_report(Version::V35,raw,&known).is_none());}
    }
    #[test]fn gateway_reply_validation(){
        let g=parse_gateway(br#"{"reqType":"subdev_online_stat_query","data":{"online":["a","b:c"],"offline":["d"]}}"#).unwrap();
        assert_eq!(g.len(),3);assert_eq!(g["a"],true);assert_eq!(g["d"],false);
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a"],"offline":["a"]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"wrong","data":{"online":[],"offline":[]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":["a/b"],"offline":[]}}"#).is_err());
        assert!(parse_gateway(br#"{"reqType":"subdev_online_stat_report","data":{"online":[]}}"#).is_err());
    }
    #[test]fn reject_wrong_child_and_ambiguous(){
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","data":{"cid":"other","dps":{"1":true}}}"#,Some("child")).is_err());
        assert!(parsed_dps(Version::V35,br#"{"dps":{"1":true},"data":{"dps":{"1":false}}}"#,None).is_err());
        assert!(parsed_dps(Version::V35,br#"{"cid":"child","dps":{"1":true}}"#,None).is_err());
    }
