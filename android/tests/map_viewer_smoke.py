"""Source-level regression: Android moves individual markers only on capable writable servers."""
from pathlib import Path
import re
root = Path(__file__).resolve().parents[1]
src = root / "src/org/tuyaserver/mobile"
main = (src / "MainActivity.java").read_text(encoding="utf-8")
canvas = (src / "MapCanvas.java").read_text(encoding="utf-8")
editors = (src / "MobileEditors.java").read_text(encoding="utf-8")
all_java = "\n".join(p.read_text(encoding="utf-8") for p in src.rglob("*.java"))
assert "MAP_EDIT" not in all_java
assert "/site-plans/save" not in all_java and "/site-plans/remove" not in all_java
assert 'client.post("/site-plans/move",auth,body)' in main
move = main.split(" boolean canMoveMarker(){",1)[1].split(" void renderMap(){",1)[0]
for guard in ('admin()', 'extra.optBoolean("writable")','extra.optBoolean("marker_move")','mapData.optLong("id")==planId','view!=mapView','status==409'):
    assert guard in move, guard
assert re.findall(r'\.put\("([^"]+)"',move)==["id","revision","marker","x","y"]
assert 'if(g!=generation||!visible||tab!=MAP||busy||extra!=before||mapData!=plan' in main
assert 'handler.removeCallbacks(planPoll)' in main and 'client.get("/site-plans",auth)' in main
assert 'choice=0;' in main and 'if(choice>0)openPlan(choice);' in main
assert 'initial+delta/scale' in canvas
assert 'ACTION_CANCEL:dragging=null' in canvas and 'ACTION_POINTER_DOWN:dragging=null' in canvas
assert 'marker!=null&&moved&&!multi' in canvas and 'mover.move(marker.optString("id"),dragX,dragY)' in canvas
assert "graphicPlan(" not in all_java and "mapObject(" not in all_java
assert "tab=admin()?MAP:HOME;" in main
assert 'a.get("/site-plans/"+id,t)' in main
assert 'optional(a,t,"/site-plans",err)' in main
assert "int[] sections={0,1,5,2,4};" in main
assert "item.setOnClickListener(v->selectPage(primaryPage(section)));" in main
assert "showMenu" not in main and "showSection" not in main
assert "additionalSections()" in main
assert "mapView.updateDevices(mapSources())" in main
assert "view.fit()" in main and "showDevice(d)" in main
assert "openCameraVideo(source.substring(7)" in main
camera_tap=main.split(" void openMapCameraMarker(",1)[1].split(" boolean mapPopupVisible",1)[0]
assert 'tab!=MAP||!admin()||token==null||!visible' in camera_tap
assert 'source.equals(row.optString("id"))&&row.optBoolean("enabled")' in camera_tap
assert 'openCameraVideo(source.substring(7),row.optString("name","Камера"),true,false)' in camera_tap
assert 'JSONArray rows=videoRows();' in camera_tap and 'openCameraVideo(id,name,true,false)' in camera_tap
assert 'cameraDialog!=dialog||g!=generation||tab!=MAP||planId!=plan' in camera_tap
assert '!auth.equals(token)||!canViewVideo(id)' in camera_tap
assert 'dialog.dismiss()' in camera_tap and 'Для постоянной привязки используйте редактор плана в Web.' in camera_tap
assert '/site-plans/' not in camera_tap and 'client.post' not in camera_tap
assert 'this::openMapCameraMarker' in main and 'cameraAction.open(marker)' in canvas
assert 'if(tap)openTap(e.getX(),e.getY(),true)' in canvas and 'if(tap)openTap(e.getX(),e.getY(),false)' in canvas
assert 'getScaledTouchSlop()' in canvas and 'Math.hypot(e.getX()-downX,e.getY()-downY)<=touchSlop' in canvas
assert 'MapTapTarget.nearest' in canvas and '· без привязки' in canvas
print("ANDROID MAP CAMERA PASS: direct authorized live stream, explicit unbound choice, no link guessing/writes, gesture isolation")
assert "if(tab!=MAP||!admin())return false;" in main and "!canViewVideo(id)" in main
assert "boolean cameraPage(){return tab==CAMERAS||tab==INTEGRATIONS;}" in main
archive=(src/"CameraVideo.java").read_text()
assert "a.canViewVideo(id)" in archive and "client.videoClip(id,from,until,auth)" in archive
assert "cancelSave();closed=true" in archive and "resolver.delete(pendingFile" in archive
assert archive.index("IS_PENDING,1") < archive.index("out.write(bytes)") < archive.index("IS_PENDING,0")
assert "gate.compareAndSet(true,false)" in archive and "saveOpen.compareAndSet(true,false)" in archive
assert "catchup[2].gap" in main and "account.equals(eventAccount))replayEvents(false)" in main
assert "ScaleGestureDetector" in canvas and "ox+=x-lastX" in canvas
assert not re.search(r"\.put\s*\(|\.remove\s*\(", canvas.replace("artwork.put(", ""))
assert "TileTemperature" in canvas
print("ANDROID MAP VIEWER PASS: no full-plan writes, direct navigation, plan and live sensor viewer preserved")

# Device discovery/registration belongs to Settings; normal device grid remains usable.
settings_tools = main.split(" void renderDeviceSettings(){", 1)[1].split(" void renderDevices(){", 1)[0]
device_page = main.split(" void renderDevices(){", 1)[1].split(" void refreshZigbee(){", 1)[0]
settings_page = main.split(" void renderSettings(){", 1)[1].split(" void writeMetadata(", 1)[0]
assert "if(!admin())return;" in settings_tools
assert 'card("Устройства и карточки")' in settings_tools
for action in ("scanDevices()", "addDevice(null)", "refreshZigbee()", "scanEspHome()", "addEspHome(null)"):
    assert action in settings_tools and action not in device_page, action
assert "renderDeviceSettings();" in settings_page and "renderDeviceSettings();" not in device_page
assert "query.addTextChangedListener" in device_page and "renderDeviceList();" in device_page
assert 'setTitle("Фильтр")' in device_page
assert 'home.grid(results,visibleDevices,' in main
print("ANDROID DEVICE SETTINGS PASS: discovery and registration only in admin Settings; search, filter and device grid preserved")

# Compact dashboard header: retain full connection and error messages and auth brand.
auth=(src / "AuthScreens.java").read_text(encoding="utf-8")
base=main.split(" void base(){",1)[1].split(" EditText field(",1)[0]
header=main.split(" LinearLayout compactHeader(",1)[1].split(" void base(){",1)[0]
dash=main.split(" void dashboard(){",1)[1].split(" int navSection(",1)[0]
assert 'text("HomeAiServer",' not in base and 'a.text("HomeAiServer",' in auth
assert 'compactHeader(sectionTitle,status)' in base and 'root.addView(status)' not in base and 'root.addView(sectionTitle)' not in dash
assert 'heading.getVisibility()!=View.GONE' in header and 'info.getVisibility()!=View.GONE' in header and 'desiredTextWidth(heading)+dp(12)+messageWidth<=available' in header
assert 'h.width=inline?0:-1;h.weight=inline?1:0' in header and 's.width=inline?-2:-1' in header and 'inline?HORIZONTAL:VERTICAL' in header
assert 'setMaxLines' not in header and 'setSingleLine' not in header and 'setEllipsize' not in header
assert 'tab==HOME||tab==CAMERAS?View.GONE:View.VISIBLE' in base and 'status.setVisibility(View.GONE);' in dash
assert 'if(tab==CAMERAS)status.setVisibility(View.VISIBLE);' in main and 'status.setVisibility(View.GONE);status.setText("●  На связи · "+user)' in main
print("ANDROID COMPACT HEADER PASS: dashboard brand hidden, adaptive header and full status messages, auth/camera behavior retained")

# Rounded bottom navigation uses the same surface as the content cards.
assert 'bottom.setBackground(surface(false));bottom.setClipToOutline(true);' in dash
assert 'bottom.setBackgroundColor(CARD)' not in dash
assert 'bottomParams.topMargin=dp(6)' in dash
assert 'item.setMinimumHeight(dp(64))' in dash
assert 'bottom.addView(item,new LinearLayout.LayoutParams(0,-2,1))' in dash
assert 'item.setOnClickListener(v->selectPage(primaryPage(section)));' in dash
assert 'LinearLayout bottom=new LinearLayout(this);bottomNav=bottom;' in dash
print("ANDROID ROUNDED NAV PASS: shared rounded surface, touch targets, swipe origin and direct navigation preserved")

# Backgrounding preserves the in-memory session; destruction and explicit lock do not.
stop=main.split("void onStop(){",1)[1].split("\n",1)[0]
resume=main.split("void onResume(){",1)[1].split("\n",1)[0]
assert "token=null" not in stop and "recreate()" not in resume and "needsUnlock" not in main
assert "token=null" in main.split("void onDestroy(){",1)[1].split("\n",1)[0]
assert "entryScreen(" in main.split("void lockNow(){",1)[1].split("\n",1)[0]
print("ANDROID SESSION LIFECYCLE PASS")

# The launch gate must precede PIN/login, deep links and background polls.
update=(src/"UpdateScreen.java").read_text()
create=main.split("void onCreate(Bundle state){",1)[1].split("\n",1)[0]
assert "updateScreen.prepare()" in create and "entryScreen(" not in create and "applyNoiseIntent(" not in create
assert "if(updateScreen.entryAllowed())resumeMain()" in resume
assert "if(updateScreen.entryAllowed())applyNoiseIntent(intent)" in main
assert "a.startAfterUpdateCheck(message)" in update and "if(started||!required.isEmpty()||!alive())return" in update
assert 'putString("required-version",required).commit()' in update
assert '.setCancelable(false)' in update and '.setCanceledOnTouchOutside(false)' in update
assert '"Позже"' not in update and 'a.startActivity(i);downloaded=null' not in update
assert 'AppUpdate.download(a,r' in update and 'if(!required.isEmpty())blocked' in update
assert 'if(AppUpdate.file(a).isFile()){if(dialog==null)showReady();return;}' in update
print("ANDROID MANDATORY UPDATE LIFECYCLE PASS: launch, deep link, persistent gate, cancellation, package installer")

# Pre-auth screens contain no redundant manual update action.
for preauth in (auth.split(" void pin(",1)[1].split(" void login(",1)[0],auth.split(" void login(",1)[1].split(" void setupPin(",1)[0]):
    assert "checkUpdate(" not in preauth and "Проверить обновления" not in preauth
assert 'settingsButton("Проверить обновление приложения"' in main
assert 'if(!started)check(true)' in update and 'check(false)' in update
assert 'button(gate,"Повторить проверку",true,()->check(true))' in update
print("ANDROID LOGIN UPDATE BUTTON PASS: PIN/password clean, settings and mandatory gate retained")
