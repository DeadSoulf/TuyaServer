package main

import (
 "bufio"
 "context"
 "crypto/tls"
 "crypto/x509"
 "encoding/json"
 "io"
 "net"
 "net/http"
 "net/http/httptest"
 "os"
 "path/filepath"
 "testing"
 "time"
)

func fixtureBinding() AgentBinding {return AgentBinding{ID:"relay-test",MAC:"02:00:00:00:00:01",IP:"10.33.90.4"}}
func TestTransportBindings(t *testing.T){
 b:=fixtureBinding()
 if _,e:=validateAgentBindings([]AgentBinding{b});e!=nil{t.Fatal(e)}
 for _,invalid:=range []AgentBinding{{ID:"../../path",MAC:b.MAC,IP:b.IP},{ID:b.ID,MAC:b.MAC,IP:"127.0.0.1"},{ID:b.ID,MAC:b.MAC,IP:"8.8.8.8"},{ID:b.ID,MAC:"01:00:00:00:00:01",IP:b.IP}}{
  if _,e:=validateAgentBindings([]AgentBinding{invalid});e==nil{t.Fatal("accepted invalid binding")}
 }
 if _,e:=validateAgentBindings([]AgentBinding{b,b});e==nil{t.Fatal("accepted duplicate binding")}
 if !exactObservation([]observation{{MAC:b.MAC,IP:b.IP}},b){t.Fatal("exact observation rejected")}
 if exactObservation([]observation{{MAC:b.MAC,IP:b.IP},{MAC:"02:00:00:00:00:02",IP:b.IP}},b){t.Fatal("conflicting address accepted")}
 if exactObservation([]observation{{MAC:b.MAC,IP:"10.33.90.5"}},b){t.Fatal("moved address accepted")}
 rows:=[]HubBinding{{AgentBinding:b,Node:"node01",Site:"site01"}}
 if _,e:=validateHubBindings(rows);e!=nil{t.Fatal(e)}
 if _,e:=validateHubBindings(append(rows,rows[0]));e==nil{t.Fatal("duplicate hub binding")}
}

func TestTransportDisabledWithoutConfig(t *testing.T){
 dir:=t.TempDir()
 b,e:=newTuyaBroker(dir)
 if e!=nil||b!=nil{t.Fatal("unexpected broker")}
 if a,e:=loadAgentTransport(dir);e!=nil||a!=nil{t.Fatal("unexpected agent transport")}
}

func TestTuyaTransportMutualTLSAndNoReplay(t *testing.T){
 dir,err:=os.MkdirTemp("","edge-tuya-test-");if err!=nil{t.Fatal(err)};defer os.RemoveAll(dir)
 if err=initHub(dir,"127.0.0.1");err!=nil{t.Fatal(err)}
 // Temporary credentials for two independent nodes. All network operations
 // remain inside loopback and the synthetic device uses net.Pipe.
 if err=enroll(dir,"node01","site01","https://127.0.0.1:9443");err!=nil{t.Fatal(err)}
 if err=enroll(dir,"node02","site02","https://127.0.0.1:9443");err!=nil{t.Fatal(err)}
 b:=fixtureBinding()
 if err=writeJSON(filepath.Join(dir,"transport-hub.json"),hubBindings{Bindings:[]HubBinding{{AgentBinding:b,Node:"node01",Site:"site01"}}});err!=nil{t.Fatal(err)}
 if err=os.Mkdir(filepath.Join(dir,"inventory"),0700);err!=nil&&!os.IsExist(err){t.Fatal(err)}
 if err=writeJSON(filepath.Join(dir,"inventory","site01.json"),map[string]any{b.MAC:map[string]string{"mac":b.MAC,"ip":b.IP,"node":"node01","site":"site01","state":"added"}});err!=nil{t.Fatal(err)}
 broker,err:=newTuyaBroker(dir);if err!=nil{t.Fatal(err)};defer broker.close()
 var hub hubIdentity;if err=readHubFile(filepath.Join(dir,"hub.json"),&hub);err!=nil{t.Fatal(err)}
 pair,err:=tls.X509KeyPair([]byte(hub.Cert),[]byte(hub.Key));if err!=nil{t.Fatal(err)}
 pool:=x509.NewCertPool();if !pool.AppendCertsFromPEM([]byte(hub.CA)){t.Fatal("CA")}
 server:=httptest.NewUnstartedServer(broker.handler(hubReportHandler(dir)))
 server.TLS=&tls.Config{MinVersion:tls.VersionTLS13,Certificates:[]tls.Certificate{pair},ClientAuth:tls.RequireAndVerifyClientCert,ClientCAs:pool}
 server.StartTLS();defer server.Close()
 readConfig:=func(node string)(Config,*http.Client){
  raw,e:=os.ReadFile(filepath.Join(dir,"nodes",node+".json"));if e!=nil{t.Fatal(e)}
  var c Config;if e=json.Unmarshal(raw,&c);e!=nil{t.Fatal(e)}
  c.Endpoint=server.URL;cl,e:=transport(c);if e!=nil{t.Fatal(e)};return c,cl
 }
 c,cl:=readConfig("node01");defer cl.CloseIdleConnections()
 other,ocl:=readConfig("node02");defer ocl.CloseIdleConnections()
 ctx,cancel:=context.WithTimeout(context.Background(),15*time.Second);defer cancel()
 for _,x:=range []struct{c Config;cl *http.Client}{{c,cl},{other,ocl}}{
  raw,_:=json.Marshal(Report{Node:x.c.Node,Site:x.c.Site,Seq:1,Started:time.Now().Unix(),Time:time.Now().Unix(),Version:"test",Arch:"amd64"})
  if _,e:=sendReport(ctx,x.cl,x.c.Endpoint,raw);e!=nil{t.Fatal(e)}
 }
 // Unknown binding fails before any remote connection is offered.
 bad,e:=net.Dial("unix",filepath.Join(dir,"tuya-session.sock"));if e!=nil{t.Fatal(e)}
 _,_=bad.Write([]byte("unknown\n"));_=bad.SetReadDeadline(time.Now().Add(time.Second))
 if n,_:=bad.Read(make([]byte,8));n!=0{t.Fatal("unknown binding received access")};bad.Close()
 local,e:=net.Dial("unix",filepath.Join(dir,"tuya-session.sock"));if e!=nil{t.Fatal(e)};defer local.Close()
 _=local.SetDeadline(time.Now().Add(10*time.Second))
 _,_=local.Write([]byte(b.ID+"\n"))
 if wrong,e:=pollTuya(ctx,ocl,other.Endpoint);e!=nil||wrong.ID!=""{t.Fatal("other node claimed session",e)}
 var claim tuyaClaim
 for i:=0;i<20;i++{claim,e=pollTuya(ctx,cl,c.Endpoint);if e!=nil{t.Fatal(e)};if claim.ID!=""{break};time.Sleep(50*time.Millisecond)}
 if claim.Binding!=b.ID||claim.ID==""{t.Fatal("no session")}
 if replay,e:=pollTuya(ctx,cl,c.Endpoint);e!=nil||replay.ID!=""{t.Fatal("duplicate claim")}
 results:=make(chan error,1)
 go func(){
  results<-agentStreamWithDial(ctx,cl,c,claim,b,func(_ context.Context,network,addr string)(net.Conn,error){
   if network!="tcp4"||addr!=net.JoinHostPort(b.IP,"6668"){return nil,io.ErrUnexpectedEOF}
   a,z:=net.Pipe()
   go func(){defer z.Close();buf:=make([]byte,4);if _,e:=io.ReadFull(z,buf);e==nil{_,_=z.Write(buf)}}()
   return a,nil
  })
 }()
 rd:=bufio.NewReader(local);line,e:=rd.ReadString('\n');if e!=nil||line!="OK\n"{t.Fatalf("local ack %q %v",line,e)}
 _,_=local.Write([]byte("test"));echo:=make([]byte,4);if _,e=io.ReadFull(rd,echo);e!=nil||string(echo)!="test"{t.Fatalf("relay %q %v",echo,e)}
 local.Close()
 select{case e=<-results:if e!=nil{t.Fatal(e)};case <-time.After(5*time.Second):t.Fatal("session leaked")}
 // A previously claimed nonce is not accepted a second time.
 var row hubRegistration
 if e=readHubRegistration(dir,"node01",&row);e!=nil{t.Fatal(e)}
 if broker.take(claim.ID,"node01",row.Fingerprint)!=nil{t.Fatal("replayed transport nonce")}
 if e=revoke(dir,"node01");e!=nil{t.Fatal(e)}
 if _,e=pollTuya(ctx,cl,c.Endpoint);e==nil{t.Fatal("revoked agent could poll transport")}
}
