// Optional point-to-point Tuya TCP transport over the existing private mTLS
// Hub. The only local ingress is a private Unix socket, and the only agent
// destination is a separately approved, freshly observed MAC/IP on TCP 6668.
// It does not interpret Tuya commands, store local keys, or grant control.
package main

import (
 "bufio"
 "bytes"
 "context"
 "crypto/rand"
 "crypto/sha256"
 "crypto/tls"
 "crypto/x509"
 "encoding/hex"
 "encoding/json"
 "errors"
 "fmt"
 "io"
 "net"
 "net/http"
 "net/netip"
 "net/url"
 "os"
 "path/filepath"
 "strings"
 "sync"
 "time"
)

const (
 tuyaPollPath = "/v1/tuya/poll"
 tuyaStreamPath = "/v1/tuya/stream"
 tuyaUpgrade = "tuya-edge-stream-v1"
 tuyaSessionHeader = "X-Edge-Session"
 tuyaPort = "6668"
 tuyaMaxSessions = 8
 tuyaSessionBytes = 1 << 20
 tuyaSessionLifetime = 25 * time.Second
 tuyaClaimLifetime = 6 * time.Second
)

type AgentBinding struct {
 ID string `json:"id"`
 MAC string `json:"mac"`
 IP string `json:"ip"`
}
type HubBinding struct {
 AgentBinding
 Node string `json:"node"`
 Site string `json:"site"`
}
type hubBindings struct { Bindings []HubBinding `json:"bindings"` }
type agentBindings struct { Bindings []AgentBinding `json:"bindings"` }

func strictTransportFile(path string, private bool, v any) error {
 b, err := readBoundedRegular(path, 32<<10, private)
 if err != nil { return err }
 d := json.NewDecoder(bytes.NewReader(b))
 d.DisallowUnknownFields()
 if err = d.Decode(v); err != nil { return err }
 if d.Decode(new(any)) != io.EOF { return errors.New("trailing transport configuration") }
 return nil
}
func validAgentBinding(b AgentBinding) bool {
 ip, err := netip.ParseAddr(b.IP)
 mac, me := net.ParseMAC(b.MAC)
 return validID(b.ID) && err==nil && ip.Is4() && ip.IsPrivate() && ip.String()==b.IP &&
  me==nil && len(mac)==6 && mac[0]&1==0 && mac.String()!="00:00:00:00:00:00" &&
  strings.ToUpper(mac.String())==b.MAC
}
func validateAgentBindings(rows []AgentBinding) (map[string]AgentBinding,error) {
 if len(rows)==0 || len(rows)>128 { return nil, errors.New("invalid transport registry size") }
 out:=make(map[string]AgentBinding); seenIP:=make(map[string]bool); seenMAC:=make(map[string]bool)
 for _, b:=range rows {
  if !validAgentBinding(b) || out[b.ID].ID!="" || seenIP[b.IP] || seenMAC[b.MAC] { return nil, errors.New("invalid or conflicting local device binding") }
  out[b.ID]=b; seenIP[b.IP]=true; seenMAC[b.MAC]=true
 }
 return out,nil
}
func validateHubBindings(rows []HubBinding) (map[string]HubBinding,error) {
 if len(rows)==0 || len(rows)>128 {return nil,errors.New("invalid hub binding registry")}
 out:=make(map[string]HubBinding); seenMAC:=make(map[string]bool); seenIP:=make(map[string]bool)
 for _,b:=range rows {
  if !validAgentBinding(b.AgentBinding)||!validID(b.Node)||!validID(b.Site)||out[b.ID].ID!=""||
   seenMAC[b.Site+"/"+b.MAC]||seenIP[b.Site+"/"+b.IP] {return nil,errors.New("conflicting hub binding")}
  out[b.ID]=b;seenMAC[b.Site+"/"+b.MAC]=true;seenIP[b.Site+"/"+b.IP]=true
 }
 return out,nil
}
// Inventory is a route constraint, not authentication of a Tuya identity.
func exactObservation(rows []observation,b AgentBinding) bool {
 match:=false
 for _,r:=range rows {
  if r.MAC!=b.MAC && r.IP!=b.IP {continue}
  if r.MAC!=b.MAC || r.IP!=b.IP {return false}
  match=true
 }
 return match
}
type tuyaJob struct {
 id string
 binding HubBinding
 local net.Conn
 deadline, claimUntil time.Time
 fingerprint [32]byte
 claimed,active bool
 done chan struct{}
 once sync.Once
}
func (j *tuyaJob) stop(){j.once.Do(func(){close(j.done);_ = j.local.Close()})}
type tuyaBroker struct {
 dir string
 bindings map[string]HubBinding
 mu sync.Mutex
 jobs map[string]*tuyaJob
 listener *net.UnixListener
}
func approvedRegistration(dir,node,site string,fingerprint *[32]byte) bool {
 ok:=false
 if !validID(node)||!validID(site){return false}
 err:=withHubLock(dir,func()error{
  var row hubRegistration
  if err:=readHubRegistration(dir,node,&row);err!=nil{return err}
  age:=time.Now().Unix()-row.Seen
  ok=!row.Revoked && row.Node==node && row.Site==site && age>=0 && age<=180 &&
   (fingerprint==nil||row.Fingerprint==*fingerprint)
  return nil
 })
 return err==nil&&ok
}
func (b *tuyaBroker) catalogApproved(binding HubBinding) bool {
 ok:=false
 err:=withHubLock(b.dir,func()error{
  inv:=filepath.Join(b.dir,"inventory")
  if !privateDir(inv){return errors.New("invalid inventory")}
  raw,e:=readBoundedRegular(filepath.Join(inv,binding.Site+".json"),maxInventory,true);if e!=nil{return e}
  var rows map[string]struct{MAC,IP,Node,Site,State string}
  if json.Unmarshal(raw,&rows)!=nil{return errors.New("invalid inventory")}
  row,exists:=rows[binding.MAC]
  if !exists||row.MAC!=binding.MAC||row.IP!=binding.IP||row.Node!=binding.Node||row.Site!=binding.Site||row.State!="added"{return nil}
  for _,other:=range rows{if other.IP==binding.IP&&other.MAC!=binding.MAC&&other.State=="added"{return nil}}
  ok=true;return nil
 })
 return err==nil&&ok
}
func newTuyaBroker(dir string)(*tuyaBroker,error){
 var c hubBindings
 if err:=strictTransportFile(filepath.Join(dir,"transport-hub.json"),true,&c);err!=nil{
  if os.IsNotExist(err){return nil,nil};return nil,err
 }
 bindings,err:=validateHubBindings(c.Bindings);if err!=nil{return nil,err}
 if !privateDir(dir){return nil,errors.New("private hub directory required")}
 p:=filepath.Join(dir,"tuya-session.sock")
 if _,err=os.Lstat(p);!os.IsNotExist(err){return nil,errors.New("transport socket already exists")}
 l,err:=net.ListenUnix("unix",&net.UnixAddr{Name:p,Net:"unix"});if err!=nil{return nil,err}
 l.SetUnlinkOnClose(true)
 if err=os.Chmod(p,0600);err!=nil{l.Close();return nil,err}
 b:=&tuyaBroker{dir:dir,bindings:bindings,jobs:make(map[string]*tuyaJob),listener:l}
 go b.accept()
 return b,nil
}
func (b *tuyaBroker) close(){
 b.listener.Close()
 b.mu.Lock();for _,j:=range b.jobs{j.stop()};b.mu.Unlock()
}
func (b *tuyaBroker) accept(){
 // Bound even malformed local clients waiting on the private socket.
 slots:=make(chan struct{},tuyaMaxSessions)
 for{c,err:=b.listener.AcceptUnix();if err!=nil{return}
  select{case slots<-struct{}{}:go func(){defer func(){<-slots}();b.handleLocal(c)}();default:c.Close()}
 }
}
func (b *tuyaBroker) handleLocal(c net.Conn){
 defer c.Close()
 _=c.SetReadDeadline(time.Now().Add(3*time.Second))
 r:=bufio.NewReaderSize(c,128);line,err:=r.ReadSlice('\n')
 if err!=nil||r.Buffered()!=0{return}
 id:=strings.TrimSuffix(string(line),"\n");binding,ok:=b.bindings[id]
 if !ok||!b.catalogApproved(binding)||!approvedRegistration(b.dir,binding.Node,binding.Site,nil){return}
 var nonce [16]byte;if _,err=rand.Read(nonce[:]);err!=nil{return}
 now:=time.Now();j:=&tuyaJob{id:hex.EncodeToString(nonce[:]),binding:binding,local:c,deadline:now.Add(tuyaSessionLifetime),claimUntil:now.Add(tuyaClaimLifetime),done:make(chan struct{})}
 _=c.SetDeadline(j.deadline)
 b.mu.Lock()
 if len(b.jobs)>=tuyaMaxSessions{b.mu.Unlock();return}
 for _,old:=range b.jobs{if old.binding.ID==id{b.mu.Unlock();return}}
 b.jobs[j.id]=j;b.mu.Unlock()
 defer func(){j.stop();b.mu.Lock();delete(b.jobs,j.id);b.mu.Unlock()}()
 select{case <-j.done:return;case <-time.After(time.Until(j.claimUntil)):}
 b.mu.Lock();active:=j.active;b.mu.Unlock()
 if !active{return}
 select{case <-j.done:return;case <-time.After(time.Until(j.deadline)):return}
}
type tuyaClaim struct {ID string `json:"id"`; Binding string `json:"binding"` }
func (b *tuyaBroker) claim(node string,fp [32]byte)(tuyaClaim,bool){
 b.mu.Lock();defer b.mu.Unlock()
 for _,j:=range b.jobs{
  if j.binding.Node!=node||j.claimed||!time.Now().Before(j.claimUntil){continue}
  if !approvedRegistration(b.dir,node,j.binding.Site,&fp){continue}
  j.claimed=true;j.fingerprint=fp
  return tuyaClaim{j.id,j.binding.ID},true
 }
 return tuyaClaim{},false
}
func (b *tuyaBroker) take(id,node string,fp [32]byte)*tuyaJob{
 b.mu.Lock();defer b.mu.Unlock()
 j:=b.jobs[id]
 if j==nil||!j.claimed||j.active||j.binding.Node!=node||j.fingerprint!=fp||!time.Now().Before(j.claimUntil)||
  !approvedRegistration(b.dir,node,j.binding.Site,&fp){return nil}
 j.active=true;return j
}
func (b *tuyaBroker) handler(fallback http.Handler) http.Handler {
 return http.HandlerFunc(func(w http.ResponseWriter,r *http.Request){
  if r.URL.Path!=tuyaPollPath&&r.URL.Path!=tuyaStreamPath{fallback.ServeHTTP(w,r);return}
  if r.Method!="POST"||r.URL.RawQuery!=""||r.ContentLength!=0{http.Error(w,"invalid transport request",400);return}
  cert:=currentHubClient(r)
  if cert==nil||!validID(cert.Subject.CommonName){w.WriteHeader(403);return}
  node,fp:=cert.Subject.CommonName,sha256.Sum256(cert.Raw)
  if r.URL.Path==tuyaPollPath {
   var row hubRegistration
   err:=withHubLock(b.dir,func()error{return readHubRegistration(b.dir,node,&row)})
   if err!=nil||row.Node!=node||row.Revoked||row.Fingerprint!=fp||!approvedRegistration(b.dir,node,row.Site,&fp){w.WriteHeader(403);return}
   claim,ok:=b.claim(node,fp);if !ok{w.WriteHeader(204);return}
   w.Header().Set("Content-Type","application/json");_ = json.NewEncoder(w).Encode(claim);return
  }
  id:=r.Header.Get(tuyaSessionHeader)
  if !inventoryID.MatchString(id)||r.ProtoMajor!=1||len(r.Header.Values(tuyaSessionHeader))!=1||!strings.EqualFold(r.Header.Get("Connection"),"Upgrade")||!strings.EqualFold(r.Header.Get("Upgrade"),tuyaUpgrade){w.WriteHeader(400);return}
  j:=b.take(id,node,fp);if j==nil{w.WriteHeader(403);return}
  defer j.stop()
  hijack,ok:=w.(http.Hijacker);if !ok{w.WriteHeader(500);return}
  conn,rw,err:=hijack.Hijack();if err!=nil{return};defer conn.Close()
  _=conn.SetDeadline(j.deadline)
  if rw.Reader.Buffered()!=0{return}
  if _,err=rw.WriteString("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: "+tuyaUpgrade+"\r\n\r\n");err!=nil||rw.Flush()!=nil{return}
  if _,err=j.local.Write([]byte("OK\n"));err!=nil{return}
  ctx,cancel:=context.WithCancel(context.Background());defer cancel()
  go func(cert *x509.Certificate){tick:=time.NewTicker(time.Second);defer tick.Stop()
   for{select{case <-ctx.Done():return;case <-j.done:return;case <-tick.C:
    if time.Now().After(cert.NotAfter)||!approvedRegistration(b.dir,node,j.binding.Site,&fp){j.stop();_ = conn.Close();return}
   }}
  }(cert)
  boundedDuplex(ctx,j.local,j.local,conn,rw.Reader)
 })
}
// No automatic replay. EOF, timeout, cancellation or the byte cap terminates
// both directions and the Core receives a transport failure if no readback.
func boundedDuplex(ctx context.Context,a net.Conn,ar io.Reader,b net.Conn,br io.Reader){
 done:=make(chan struct{},2)
 go func(){_,_ = io.CopyN(a,br,tuyaSessionBytes);done<-struct{}{}}()
 go func(){_,_ = io.CopyN(b,ar,tuyaSessionBytes);done<-struct{}{}}()
 remaining:=2
 select{case <-ctx.Done():case <-done:remaining--}
 _=a.Close();_=b.Close()
 // Both copies are necessarily interrupted by closing their connections.
 // Drain both completions before the session's owner returns.
 for i:=0;i<remaining;i++{<-done}
}
func loadAgentTransport(dir string)(map[string]AgentBinding,error){
 var c agentBindings
 if err:=strictTransportFile(filepath.Join(dir,"transport-agent.json"),false,&c);err!=nil{
  if os.IsNotExist(err){return nil,nil};return nil,err
 }
 return validateAgentBindings(c.Bindings)
}
func pollTuya(ctx context.Context,cl *http.Client,endpoint string)(tuyaClaim,error){
 req,e:=http.NewRequestWithContext(ctx,http.MethodPost,endpoint+tuyaPollPath,nil);if e!=nil{return tuyaClaim{},e}
 r,e:=cl.Do(req);if e!=nil{return tuyaClaim{},e};defer r.Body.Close()
 if r.StatusCode==204{return tuyaClaim{},nil}
 if r.StatusCode!=200{return tuyaClaim{},errors.New("transport poll denied")}
 body,e:=io.ReadAll(io.LimitReader(r.Body,1025));if e!=nil||len(body)>1024{return tuyaClaim{},errors.New("invalid claim")}
 var c tuyaClaim;d:=json.NewDecoder(bytes.NewReader(body));d.DisallowUnknownFields()
 if d.Decode(&c)!=nil||d.Decode(new(any))!=io.EOF||!inventoryID.MatchString(c.ID)||!validID(c.Binding){return tuyaClaim{},errors.New("invalid claim")}
 return c,nil
}
func runAgentTransport(ctx context.Context,cl *http.Client,c Config,bindings map[string]AgentBinding) {
 delay:=time.Second
 for {
  call,cancel:=context.WithTimeout(ctx,5*time.Second);claim,err:=pollTuya(call,cl,c.Endpoint);cancel()
  if err!=nil{delay=min(delay*2,15*time.Second)}else{
   delay=time.Second
   if claim.ID!=""{
    if b,ok:=bindings[claim.Binding];ok{
     obs,reason:=readSnapshot("/inventory/devices.json")
     if reason==""&&exactObservation(obs,b){_ = agentStream(ctx,cl,c,claim,b)}
    }
   }
  }
  select{case <-ctx.Done():return;case <-time.After(delay):}
 }
}
func agentStream(ctx context.Context,cl *http.Client,c Config,claim tuyaClaim,b AgentBinding)error{
 d:=net.Dialer{Timeout:3*time.Second}
 return agentStreamWithDial(ctx,cl,c,claim,b,d.DialContext)
}
func agentStreamWithDial(ctx context.Context,cl *http.Client,c Config,claim tuyaClaim,b AgentBinding,dial func(context.Context,string,string)(net.Conn,error))error{
 if !validAgentBinding(b)||claim.Binding!=b.ID||!inventoryID.MatchString(claim.ID){return errors.New("invalid session")}
 call,cancel:=context.WithTimeout(ctx,tuyaSessionLifetime);defer cancel()
 d:=net.Dialer{Timeout:3*time.Second}
 local,e:=dial(call,"tcp4",net.JoinHostPort(b.IP,tuyaPort));if e!=nil{return errors.New("approved device unavailable")};defer local.Close()
 u,e:=url.Parse(c.Endpoint);if e!=nil{return e}
 tr,ok:=cl.Transport.(*http.Transport);if !ok||tr.TLSClientConfig==nil{return errors.New("invalid transport client")}
 config:=tr.TLSClientConfig.Clone();config.ServerName=u.Hostname();config.NextProtos=[]string{"http/1.1"}
 td:=tls.Dialer{NetDialer:&d,Config:config}
 remote,e:=td.DialContext(call,"tcp",u.Host);if e!=nil{return errors.New("authenticated stream unavailable")};defer remote.Close()
 deadline,_:=call.Deadline();_=local.SetDeadline(deadline);_=remote.SetDeadline(deadline)
 _,e=fmt.Fprintf(remote,"POST %s HTTP/1.1\r\nHost: %s\r\nConnection: Upgrade\r\nUpgrade: %s\r\n%s: %s\r\nContent-Length: 0\r\n\r\n",tuyaStreamPath,u.Host,tuyaUpgrade,tuyaSessionHeader,claim.ID)
 if e!=nil{return e}
 rd:=bufio.NewReaderSize(remote,8192)
 var header bytes.Buffer
 for {
  line,err:=rd.ReadSlice('\n')
  if err!=nil||header.Len()+len(line)>8192{return errors.New("invalid stream header")}
  header.Write(line)
  if bytes.Equal(line,[]byte("\r\n")){break}
 }
 reply,e:=http.ReadResponse(bufio.NewReader(bytes.NewReader(header.Bytes())),&http.Request{Method:"POST"})
 if e!=nil||reply.StatusCode!=101||!strings.EqualFold(reply.Header.Get("Upgrade"),tuyaUpgrade){return errors.New("session denied")}
 boundedDuplex(call,local,local,remote,rd);return nil
}
