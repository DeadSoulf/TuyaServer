// Link instead of libhcnetsdk. No network or hardware access.
#include "HCNetSDK.h"
#include <cassert>
#include <cstdlib>
#include <cstdio>
BOOL NET_DVR_Init(){return 1;}
BOOL NET_DVR_Cleanup(){return 1;}
BOOL NET_DVR_SetConnectTime(DWORD,DWORD){return 1;}
BOOL NET_DVR_SetReconnect(DWORD,BOOL){return 1;}
DWORD NET_DVR_GetLastError(){return 1;}
BOOL NET_DVR_Logout(LONG id){assert(id==7);return 1;}
LONG NET_DVR_Login_V40(LPNET_DVR_USER_LOGIN_INFO p,LPNET_DVR_DEVICEINFO_V40 d){
 assert(p->wPort==8000 && !p->byLoginMode);
 d->struDeviceV30.byStartChan=getenv("BAD_CHANNEL")?2:1;
 d->struDeviceV30.byChanNum=1;
 return getenv("BAD_LOGIN")?-1:7;
}
BOOL NET_DVR_PTZControlWithSpeed_Other(LONG id,LONG channel,DWORD cmd,DWORD stop,DWORD speed){
 assert(id==7 && channel==1 && speed==2);
 printf("%u %u\n",unsigned(cmd),unsigned(stop));
 return !getenv(stop?"BAD_STOP":"BAD_START");
}
