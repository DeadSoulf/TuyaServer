#include "HCNetSDK.h"
#include <arpa/inet.h>
#include <chrono>
#include <atomic>
#include <syslog.h>
#ifdef PTZ_MOCK
#define syslog(...) ((void)0)
#endif
#include <cstring>
#include <iostream>
#include <string>
#include <thread>
#include <sys/resource.h>
#include <signal.h>
#include <unistd.h>
#include <poll.h>
#include <cerrno>
static bool read_line(char* dst,size_t cap){
 size_t n=0; char c;
 while(n+1<cap){ssize_t r=read(STDIN_FILENO,&c,1);if(r<0&&errno==EINTR)continue;if(r!=1||c==0||c==13)return false;if(c==10){dst[n]=0;return true;}dst[n++]=c;}return false;
}
static volatile sig_atomic_t stopping=0;
static void stop_signal(int){stopping=1;}
static void wipe(void* p,size_t n){explicit_bzero(p,n);}
// Headless equivalent of QtDemo/src/RealPlay/realplay.cpp. No rendering,
// recording or forwarding. A valid preview handle is required for PTZ.
static void CALLBACK discard(LONG,DWORD,BYTE*,DWORD,void*) {}
static bool control(LONG preview,DWORD command,DWORD stop){
  if(NET_DVR_PTZControl(preview,command,stop))return true;
  auto code=NET_DVR_GetLastError();
  syslog(LOG_WARNING,"stage=%s sdk_error=%u",stop?"stop":"start",unsigned(code));
  return false;
}
int main(int argc,char** argv){
  // Credentials are supplied over private stdin, never argv or environment.
  struct rlimit lim{0,0}; setrlimit(RLIMIT_CORE,&lim);
  if(argc==2 && std::string(argv[1])=="--capabilities"){std::cout<<"ptz-hold-v1\n";return 0;}
  if(argc!=3 && argc!=4)return 2;
  const bool hold=argc==4 && std::string(argv[3])=="hold";
  if(argc==4&&!hold)return 2;
  in_addr addr{}; if(inet_pton(AF_INET,argv[1],&addr)!=1)return 2;
  std::string action=argv[2]; DWORD cmd=0;
  if(action=="left")cmd=PAN_LEFT; else if(action=="right")cmd=PAN_RIGHT;
  else if(action=="up")cmd=TILT_UP; else if(action=="down")cmd=TILT_DOWN;
  else if(action=="up_left")cmd=UP_LEFT; else if(action=="up_right")cmd=UP_RIGHT;
  else if(action=="down_left")cmd=DOWN_LEFT; else if(action=="down_right")cmd=DOWN_RIGHT;
  else if(action=="zoom_in")cmd=ZOOM_IN; else if(action=="zoom_out")cmd=ZOOM_OUT;
  else if(action!="probe"||hold)return 2;
  openlog("tuya-hik-ptz",LOG_PID,LOG_USER);
  syslog(LOG_INFO,"stage=entry mode=%s",hold?"hold":cmd?"step":"probe");
  NET_DVR_USER_LOGIN_INFO login{}; NET_DVR_DEVICEINFO_V40 info{};
  if(!read_line(login.sUserName,sizeof login.sUserName)||!read_line(login.sPassword,sizeof login.sPassword)||!login.sUserName[0]){wipe(&login,sizeof login);return 2;}
  std::strncpy(login.sDeviceAddress,argv[1],sizeof login.sDeviceAddress-1); login.wPort=8000; login.byLoginMode=0;
  if(!NET_DVR_Init()){syslog(LOG_WARNING,"stage=init sdk_error=%u",unsigned(NET_DVR_GetLastError()));wipe(&login,sizeof login);return 3;}
  NET_DVR_SetConnectTime(2000,1); NET_DVR_SetReconnect(0,0);
  LONG id=NET_DVR_Login_V40(&login,&info);
  if(id<0){auto error=NET_DVR_GetLastError();syslog(LOG_WARNING,"stage=login sdk_error=%u",unsigned(error));wipe(&login,sizeof login);std::cerr<<"login error "<<error<<'\n';NET_DVR_Cleanup();return 4;}
  int result=0; LONG channel=info.struDeviceV30.byStartChan;
  if(channel!=1||info.struDeviceV30.byChanNum<1){std::cerr<<"channel not verified\n";result=5;}
  LONG preview=-1;
  if(!result){
    NET_DVR_PREVIEWINFO options{};
    options.lChannel=channel;
    options.dwLinkMode=0; // TCP
    options.bBlocked=1;
    options.dwDisplayBufNum=1;
    preview=NET_DVR_RealPlay_V40(id,&options,discard,nullptr);
    if(preview>=0)syslog(LOG_INFO,"stage=preview ready");
    if(preview<0){
      auto error=NET_DVR_GetLastError();
      syslog(LOG_WARNING,"stage=preview sdk_error=%u",unsigned(error));
      result=8;
    }
  }
  if(!result && cmd){
    struct sigaction sa{}; sa.sa_handler=stop_signal; sigemptyset(&sa.sa_mask); sigaction(SIGTERM,&sa,nullptr);sigaction(SIGINT,&sa,nullptr);
    // Reserve a second SDK session before starting. Its Stop must never
    // wait for a response on the session that sent Start.
    NET_DVR_DEVICEINFO_V40 guardInfo{};
    LONG guard=NET_DVR_Login_V40(&login,&guardInfo);
    if(guard<0)syslog(LOG_WARNING,"stage=guard_login sdk_error=%u",unsigned(NET_DVR_GetLastError()));
    wipe(&login,sizeof login);
    if(guard<0 || guard==id || guardInfo.struDeviceV30.byStartChan!=1 ||
       !guardInfo.struDeviceV30.byChanNum || stopping) result=6;
    else {
      using namespace std::chrono;
      std::atomic<bool> armed{false},finished{false},failed{false},released{false};
      steady_clock::time_point deadline;
      std::thread watchdog([&]{
        while(!armed.load())std::this_thread::yield();
        if(hold){
          auto lease=steady_clock::now()+milliseconds(1500);
          while(!finished.load()&&!failed.load()&&!stopping&&steady_clock::now()<lease&&steady_clock::now()<deadline){
            pollfd fd{STDIN_FILENO,POLLIN,0}; int ready=poll(&fd,1,20);
            if(ready<0&&errno==EINTR)continue;
            if(ready<0)break;
            if(ready>0){char c; if(read(STDIN_FILENO,&c,1)!=1||c!='H')break;lease=steady_clock::now()+milliseconds(1500);}
          }
          released.store(true);
          for(int i=0;i<15&&!finished.load()&&!failed.load();++i)std::this_thread::sleep_for(milliseconds(2));
        }else while(!finished.load() && !failed.load() && !stopping &&
              steady_clock::now()<deadline+milliseconds(30))
          std::this_thread::sleep_for(milliseconds(2));
        if(finished.load())return;
        // Never start movement through another API. This session can only stop.
        for(int i=0;i<3 && !finished.load();++i){
          if(NET_DVR_PTZControlWithSpeed_Other(guard,channel,cmd,1,2)){
            syslog(LOG_WARNING,"stage=backup_stop acknowledged");
            break;
          }
          syslog(LOG_WARNING,"stage=backup_stop sdk_error=%u",unsigned(NET_DVR_GetLastError()));
        }
      });
      if(hold){
        // Drain queued heartbeats and reject EOF before any physical Start.
        pollfd fd{STDIN_FILENO,POLLIN,0};bool fresh=false;
        for(int i=0;i<512&&poll(&fd,1,0)>0;++i){char c;if(read(STDIN_FILENO,&c,1)!=1||c!='H'){stopping=1;break;}fresh=true;}
        if(!fresh)stopping=1;
      }
      deadline=steady_clock::now()+milliseconds(hold?30000:200);
      armed.store(true);
      bool started=!stopping && control(preview,cmd,0);
      bool late=steady_clock::now()>=deadline||released.load();
      while(started && !stopping && !released.load() && steady_clock::now()<deadline)
        std::this_thread::sleep_for(milliseconds(2));
      bool stopped=control(preview,cmd,1);
      if(stopped)finished.store(true);
      else failed.store(true);
      watchdog.join();
      if(!stopped)stopped=control(preview,cmd,1);
      syslog(LOG_INFO,"stage=step start_ack=%d stop_ack=%d late=%d",int(started),int(stopped),int(late));
      if(!started||!stopped||late)result=6;
    }
    if(guard>=0 && guard!=id && !NET_DVR_Logout(guard))result=7;
  }
  wipe(&login,sizeof login);
  if(preview>=0 && !NET_DVR_StopRealPlay(preview) && !result)result=9;
  if(!NET_DVR_Logout(id)&&!result)result=7;
  if(!NET_DVR_Cleanup()&&!result)result=7;
  if(!result)std::cout<<"OK channel=1\n";
  syslog(result?LOG_WARNING:LOG_INFO,"stage=complete exit=%d",result);
  return result;
}
