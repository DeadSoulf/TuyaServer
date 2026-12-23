// Link instead of libhcnetsdk. No network or hardware access.
#include "HCNetSDK.h"
#include <cassert>
#include <cstdlib>
#include <cstdio>
#include <unistd.h>
#include <atomic>
static bool live=false;
static std::atomic<int> stops{0};
BOOL NET_DVR_Init(){return 1;}
BOOL NET_DVR_Cleanup(){return 1;}
BOOL NET_DVR_SetConnectTime(DWORD,DWORD){return 1;}
BOOL NET_DVR_SetReconnect(DWORD,BOOL){return 1;}
DWORD NET_DVR_GetLastError(){return 1;}
BOOL NET_DVR_Logout(LONG id){assert((id==7 && !live) || id==8);return 1;}
LONG NET_DVR_Login_V40(LPNET_DVR_USER_LOGIN_INFO p,LPNET_DVR_DEVICEINFO_V40 d){
 assert(p->wPort==8000 && !p->byLoginMode);
 d->struDeviceV30.byStartChan=getenv("BAD_CHANNEL")?2:1;
 d->struDeviceV30.byChanNum=1;
 static LONG next=7;return getenv("BAD_LOGIN")?-1:next++;
}

LONG NET_DVR_RealPlay_V40(LONG id,LPNET_DVR_PREVIEWINFO p,REALDATACALLBACK cb,void*){
 assert(id==7 && p->lChannel==1 && p->bBlocked && p->dwLinkMode==0 && !p->hPlayWnd && cb);
 if(getenv("BAD_PREVIEW"))return -1;
 live=true;
 return 0; // Zero is a valid preview handle.
}
BOOL NET_DVR_StopRealPlay(LONG h){
 assert(h==0 && live);
 live=false;
 return !getenv("BAD_CLOSE");
}
BOOL NET_DVR_PTZControlWithSpeed_Other(LONG id,LONG channel,DWORD cmd,DWORD stop,DWORD speed){
 assert(id==8 && stop==1 && channel==1 && speed==2 && live);
 ++stops;
 printf("%u 1\n",unsigned(cmd));
 return !getenv("BAD_STOP");
}
BOOL NET_DVR_PTZControl(LONG h,DWORD cmd,DWORD stop){
 assert(h==0 && live);
 printf("%u %u\n",unsigned(cmd),unsigned(stop));
 if(stop && ++stops==1 && getenv("LOSE_FIRST"))return 0;
 if(!stop && getenv("DELAY_START")){usleep(600000);assert(stops.load()>0);}
 return !getenv(stop?"BAD_STOP":"BAD_START");
}
