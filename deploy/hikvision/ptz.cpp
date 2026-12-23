#include "HCNetSDK.h"
#include <arpa/inet.h>
#include <chrono>
#include <atomic>
#include <cstring>
#include <iostream>
#include <string>
#include <thread>
#include <sys/resource.h>
#include <signal.h>
#include <unistd.h>
static volatile sig_atomic_t stopping=0;
static void stop_signal(int){stopping=1;}
static void wipe(void* p,size_t n){explicit_bzero(p,n);}
int main(int argc,char** argv){
  // Credentials are supplied over private stdin, never argv or environment.
  struct rlimit lim{0,0}; setrlimit(RLIMIT_CORE,&lim);
  if(argc!=3)return 2;
  in_addr addr{}; if(inet_pton(AF_INET,argv[1],&addr)!=1)return 2;
  std::string action=argv[2]; DWORD cmd=0;
  if(action=="left")cmd=PAN_LEFT; else if(action=="right")cmd=PAN_RIGHT;
  else if(action=="up")cmd=TILT_UP; else if(action=="down")cmd=TILT_DOWN;
  else if(action=="zoom_in")cmd=ZOOM_IN; else if(action=="zoom_out")cmd=ZOOM_OUT;
  else if(action!="probe")return 2;
  NET_DVR_USER_LOGIN_INFO login{}; NET_DVR_DEVICEINFO_V40 info{};
  if(!std::cin.getline(login.sUserName,sizeof login.sUserName)||!std::cin.getline(login.sPassword,sizeof login.sPassword)||!login.sUserName[0]){wipe(&login,sizeof login);return 2;}
  std::strncpy(login.sDeviceAddress,argv[1],sizeof login.sDeviceAddress-1); login.wPort=8000; login.byLoginMode=0;
  if(!NET_DVR_Init()){wipe(&login,sizeof login);return 3;}
  NET_DVR_SetConnectTime(2000,1); NET_DVR_SetReconnect(0,0);
  LONG id=NET_DVR_Login_V40(&login,&info);
  if(id<0){wipe(&login,sizeof login);std::cerr<<"login error "<<NET_DVR_GetLastError()<<'\n';NET_DVR_Cleanup();return 4;}
  int result=0; LONG channel=info.struDeviceV30.byStartChan;
  if(channel!=1||info.struDeviceV30.byChanNum<1){std::cerr<<"channel not verified\n";result=5;}
  else if(cmd){
    struct sigaction sa{}; sa.sa_handler=stop_signal; sigemptyset(&sa.sa_mask); sigaction(SIGTERM,&sa,nullptr);sigaction(SIGINT,&sa,nullptr);
    // Reserve a second SDK session before starting. Its Stop must never
    // wait for a response on the session that sent Start.
    NET_DVR_DEVICEINFO_V40 guardInfo{};
    LONG guard=NET_DVR_Login_V40(&login,&guardInfo);
    wipe(&login,sizeof login);
    if(guard<0 || guard==id || guardInfo.struDeviceV30.byStartChan!=1 ||
       !guardInfo.struDeviceV30.byChanNum || stopping) result=6;
    else {
      using namespace std::chrono;
      std::atomic<int> start{0};
      bool stopped=false;
      std::thread watchdog([&]{
        while(start.load()==0)std::this_thread::yield();
        auto end=steady_clock::now()+milliseconds(200);
        while(!stopping && start.load()!=-1 && steady_clock::now()<end)
          std::this_thread::sleep_for(milliseconds(2));
        for(int i=0;i<3 && !stopped;++i)
          stopped=NET_DVR_PTZControlWithSpeed_Other(guard,channel,cmd,1,2);
      });
      start.store(1);
      const auto before=steady_clock::now();
      bool started=!stopping && NET_DVR_PTZControlWithSpeed_Other(id,channel,cmd,0,2);
      bool late=steady_clock::now()-before>=milliseconds(200);
      start.store(started?2:-1);
      watchdog.join();
      if(late || !stopped){
        bool finalStop=NET_DVR_PTZControlWithSpeed_Other(id,channel,cmd,1,2);
        stopped=finalStop;
      }
      if(!started||!stopped||late){std::cerr<<"PTZ timing or response unconfirmed\n";result=6;}
    }
    if(guard>=0 && guard!=id && !NET_DVR_Logout(guard))result=7;
  }
  wipe(&login,sizeof login);
  if(!NET_DVR_Logout(id)&&!result)result=7;
  if(!NET_DVR_Cleanup()&&!result)result=7;
  if(!result)std::cout<<"OK channel=1\n";
  return result;
}
