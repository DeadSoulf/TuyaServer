package org.tuyaserver.mobile;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.BitmapDrawable;
import android.content.Context;
import android.text.TextUtils;
import android.view.*;
import android.widget.*;
import org.json.*;
import java.util.*;
import java.text.SimpleDateFormat;

/** Compact two-column native home screen, inspired by the supplied reference.
 * UI status is never used as hardware authorization. */
final class HomePanel{
 static final int PANEL=MainActivity.CARD, GREEN=0xff8ee3b5, WHITE=MainActivity.TEXT, GRAY=MainActivity.MUTED, GOLD=MainActivity.GOLD;
 final MainActivity a;String selected="all",expanded="";int tabScroll=0;
 HorizontalScrollView tabs; JSONObject detailHistory;String detailKey="",detailMetric="",detailPeriod="day",detailError="";long detailAt=0;boolean detailLoading=false;
 HomePanel(MainActivity a){this.a=a;}
 void reset(){cancelDrag();serverOrder=null;moveTiles.clear();selected="all";expanded="";tabScroll=0;clearDetail();}
 void clearDetail(){detailKey="";detailMetric="";detailHistory=null;detailError="";detailPeriod="day";detailLoading=false;detailAt=0;}
 int dp(float x){return a.dp(x);}
 GradientDrawable bg(int color,float radius){GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(dp(radius));return d;}
 TextView label(String t,int size,int color,boolean bold){TextView v=a.text(t,size,color);if(bold)v.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));return v;}
 String room(JSONObject d){String r=d.optString("location","").trim();return r.isEmpty()?"Без помещения":r;}
 boolean online(JSONObject d){return d.optBoolean("online")&&d.optBoolean("fresh");}
 boolean relay(JSONObject d){return d.opt("relay") instanceof Boolean;}
 boolean allowed(JSONObject d){JSONObject actions=d.optJSONObject("actions");return online(d)&&relay(d)&&actions!=null&&actions.optBoolean("switch");}
 String driverStatus(JSONObject driver){
  switch(driver.optString("state")){
   case "active":return "активен";case "candidate_read_only":return "предварительный профиль, только чтение";
   case "credentials_required":return "нужен локальный ключ";case "awaiting_read":return "ожидает чтения";case "awaiting_capabilities":return "нет подтверждённых функций";
   case "event_mapping_required":return "требуется привязка событий кнопок";case "diagnostic_only":return "только диагностика";
   default:return "не определён";
  }
 }
 String switchReason(JSONObject d){
  JSONObject actions=d.optJSONObject("actions");String reason=actions==null?"":actions.optString("switch_reason","");
  switch(reason){
   case "view_only":return "Для вашей учётной записи разрешён только просмотр.";
   case "credentials_required":return "Не задан ключ устройства или шлюза.";
   case "awaiting_read":return "Нет подтверждённого текущего состояния.";
   case "disabled":return "Управление отключено в настройках сервера.";
   case "policy_or_allowlist":return "Управление не разрешено политикой или списком устройств.";
   case "unsupported_profile":return "Управление не предусмотрено подтверждённым профилем.";
   default:return !a.mobileControl?"Мобильное управление выключено или нет прав":!online(d)?"Нет свежего состояния":"Управление не разрешено для этого устройства";
  }
 }
 void render(){
  tabs=new HorizontalScrollView(a);tabs.setHorizontalScrollBarEnabled(false);LinearLayout row=new LinearLayout(a);row.setGravity(Gravity.CENTER_VERTICAL);tabs.addView(row);
  addTab(row,"Все","all");addTab(row,"Избранное","favorites");
  TreeSet<String> rooms=new TreeSet<>(String.CASE_INSENSITIVE_ORDER);
  for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d!=null)rooms.add(room(d));}
  for(String r:rooms)addTab(row,r,"room:"+r);
  JSONArray groups=a.arr(a.obj(a.preferences,"prefs"),"groups");for(int i=0;i<groups.length();i++){JSONObject g=groups.optJSONObject(i);if(g!=null)addTab(row,g.optString("name"),"group:"+g.optString("id"));}
  a.content.addView(tabs,new LinearLayout.LayoutParams(-1,-2));tabs.post(()->tabs.scrollTo(tabScroll,0));
  energy();
  ArrayList<JSONObject> items=new ArrayList<>();
  for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d==null)continue;String id=d.optString("id");
   if("all".equals(selected)||"favorites".equals(selected)&&a.favorite(id)||selected.equals("room:"+room(d))||selected.startsWith("group:")&&a.editors.inGroup(selected.substring(6),id))items.add(d);
  }
  grid(a.content,items,"favorites".equals(selected)?"В избранном пока нет устройств. Откройте «Все» и добавьте нужные.":"В этом разделе нет устройств.");
 }
 void addTab(LinearLayout row,String title,String key){
  TextView t=label(title,14,selected.equals(key)?GOLD:GRAY,selected.equals(key));t.setSelected(selected.equals(key));if(selected.equals(key))t.setBackground(bg(0xff30291f,10));t.setGravity(Gravity.CENTER);t.setPadding(dp(12),0,dp(12),0);t.setSingleLine(true);t.setMinHeight(dp(48));
  t.setOnClickListener(v->{if(dragging())return;tabScroll=tabs.getScrollX();selected=key;expanded="";clearDetail();a.render();});row.addView(t,new LinearLayout.LayoutParams(-2,-2));
 }
 void energy(){
  LinearLayout c=a.vertical();c.setBackground(a.surface(false));c.setPadding(dp(16),dp(16),dp(16),dp(16));LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(-1,-2);cp.bottomMargin=dp(12);a.content.addView(c,cp);
  TextView title=label("Домашнее энергопотребление",17,WHITE,true);c.addView(title);
  JSONObject usage=a.weekUsage;
  if(usage==null){a.caption(c,a.energy==null?"Загрузка показаний…":a.energy.isNull("root_id")?"Основной счётчик не настроен или недоступен.":"Не удалось получить недельную историю. Нажмите для просмотра энергии.");c.setOnClickListener(v->a.selectPage(MainActivity.ENERGY));return;}
  try{
   WeekUsage week=new WeekUsage(usage.getLong("start"),usage.getLong("end"),usage.getLong("bucket"));
   JSONArray points=a.arr(usage,"points");for(int i=0;i<points.length();i++){JSONObject p=points.optJSONObject(i);if(p!=null)week.add(p.optLong("bucket",-1),p.optDouble("value",Double.NaN),p.optLong("count"));}
   JSONObject sum=a.obj(usage,"summary");
   LinearLayout row=new LinearLayout(a);row.setGravity(Gravity.CENTER_VERTICAL);LinearLayout left=a.vertical();
   left.addView(label("Последние 7 суток",13,GOLD,true));Object total=sum.opt("total");TextView amount=label(a.number(total),28,WHITE,true);amount.setMaxLines(1);amount.setEllipsize(TextUtils.TruncateAt.END);left.addView(amount);left.addView(label("кВт·ч",13,GRAY,false));
   row.addView(left,new LinearLayout.LayoutParams(0,-2,1));String timezone=a.energy.optString("timezone","UTC");
   c.addView(row);LinearLayout.LayoutParams chart=new LinearLayout.LayoutParams(-1,dp(144));chart.topMargin=dp(8);c.addView(new Bars(a,week,timezone),chart);
   long coverage=sum.optLong("covered_seconds",0);a.caption(c,"Основной ввод · учтено "+Math.min(100,Math.max(0,Math.round(100.0*coverage/604800)))+"% времени");
   c.setOnClickListener(v->a.selectPage(MainActivity.ENERGY));
  }catch(Exception e){a.caption(c,"История пока недоступна.");}
 }
 // Shared Web order for supported sources, local preferences for ESPHome / old servers.
 JSONObject serverOrder;
 void acceptOrder(JSONObject value){serverOrder=value;}
 boolean shared(String id){return TileOrder.shared(id);}
 String orderKey(){return "tile_order_v1:"+android.net.Uri.encode(a.api.base)+":"+android.net.Uri.encode(a.user);}
 List<String> ids(List<JSONObject> items){List<String> out=new ArrayList<>();for(JSONObject d:items){String id=d.optString("id");if(!id.isEmpty())out.add(id);}return out;}
 List<String> globalIds(){List<String> out=new ArrayList<>();for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d!=null&&!d.optString("id").isEmpty())out.add(d.optString("id"));}return out;}
 List<String> globalOrder(){
  List<String> saved=new ArrayList<>();
  if(a.api!=null&&!a.user.isEmpty()){
   try{JSONArray raw=new JSONArray(a.getPreferences(0).getString(orderKey(),"[]"));for(int i=0;i<raw.length();i++)saved.add(raw.optString(i));}catch(Exception ignored){}
  }
  List<String> current=globalIds();List<String> local=TileOrder.merge(saved,current);
  if(serverOrder==null)return local;
  List<String> remote=new ArrayList<>();JSONArray arr=serverOrder.optJSONArray("order");
  if(arr!=null)for(int i=0;i<arr.length();i++)remote.add(arr.optString(i));
  return TileOrder.combineRemote(local,current,remote);
 }
 void saveOrder(List<String> order){
  if(a.api==null||a.token==null||a.busy){notice("Дождитесь обновления списка и повторите перенос.");a.render();return;}
  List<String> current=globalIds(),local=TileOrder.visible(order,current);
  if(serverOrder!=null&&!a.admin()){notice("Общий порядок меняет администратор");a.render();return;}
  if(serverOrder==null){
   a.getPreferences(0).edit().putString(orderKey(),new JSONArray(local).toString()).apply();
   a.status.setText("Порядок сохранён на телефоне");a.render();return;
  }
  List<String> shared=TileOrder.sharedOrder(local);
  JSONArray prev=serverOrder.optJSONArray("order");
  if(prev!=null)for(int i=0;i<prev.length();i++){String id=prev.optString(i);if(shared(id)&&!shared.contains(id)){notice("Не все устройства доступны. Общий порядок не изменён.");a.render();return;}}
  final Api api=a.api;final String token=a.token,key=orderKey();final long revision=serverOrder.optLong("revision");final int gen=a.generation;
  final JSONObject[] result=new JSONObject[1];final String[] failure={""};
  a.request(()->{
   try{result[0]=api.post("/device-order",token,new JSONObject().put("order",new JSONArray(shared)).put("revision",revision));}
   catch(Api.Failure e){if(e.status==401)throw e;failure[0]=e.status==409?"Порядок изменён в Web. Обновите и повторите перенос.":"Общий порядок не сохранён. Проверьте доступ.";result[0]=api.get("/device-order",token);}
   catch(Exception e){failure[0]="Результат сохранения не подтверждён. Обновите список."; }
  },()->{
   if(a.generation!=gen||!key.equals(orderKey()))return;
   if(result[0]!=null)acceptOrder(result[0]);
   if(failure[0].isEmpty()&&result[0]==null)failure[0]="Результат сохранения не подтверждён. Обновите список.";
   if(failure[0].isEmpty()){
    a.getPreferences(0).edit().putString(key,new JSONArray(local).toString()).apply();
    a.status.setText("Порядок синхронизирован с Web");
   }else a.status.setText(failure[0]);
   a.render();
  },false);
 }
 // The activity captures the pointer after a long press. No platform DragEvent
 // routing through nested ScrollView/LinearLayout children is needed.
 static final class Move {
  final String source,key;final List<String> shown;final int generation,page;
  final LinearLayout tile;final Map<String,LinearLayout> targets;
  final float offsetX,offsetY;final int pointer;
  String target="";float x,y;boolean moved;
  Bitmap bitmap;BitmapDrawable ghost;
  Move(String source,String key,List<String> shown,int generation,int page,LinearLayout tile,Map<String,LinearLayout> targets,int pointer,float x,float y){
   this.source=source;this.key=key;this.shown=new ArrayList<>(shown);this.generation=generation;this.page=page;this.tile=tile;this.targets=new LinkedHashMap<>(targets);this.pointer=pointer;this.x=x;this.y=y;
   int[] loc=new int[2];tile.getLocationOnScreen(loc);offsetX=x-loc[0];offsetY=y-loc[1];
  }
 }
 Move moving;
 final Map<String,LinearLayout> moveTiles=new LinkedHashMap<>();
 boolean dragging(){return moving!=null;}
 void notice(String text){if(a.status!=null)a.status.setText(text);Toast.makeText(a,text,Toast.LENGTH_SHORT).show();}
 boolean valid(Move m){return moving==m&&a.token!=null&&a.api!=null&&a.generation==m.generation&&a.tab==m.page&&m.key.equals(orderKey())&&m.tile.isAttachedToWindow();}
 void restore(LinearLayout tile,String id){GradientDrawable b=bg(PANEL,16);b.setStroke(dp(1),expanded.equals(id)?GOLD:0xff353538);tile.setBackground(b);tile.setAlpha(1f);}
 void cancelDrag(){
  Move m=moving;moving=null;a.handler.removeCallbacks(autoScroll);
  if(m==null)return;
  if(m.ghost!=null&&a.root!=null)a.root.getOverlay().remove(m.ghost);
  if(m.ghost!=null)m.ghost.setCallback(null);m.ghost=null;m.bitmap=null;
  restore(m.tile,m.source);
  LinearLayout target=m.targets.get(m.target);if(target!=null&&target!=m.tile)restore(target,m.target);
  if(a.scroll!=null)a.scroll.requestDisallowInterceptTouchEvent(false);
 }
 boolean canMove(String id,List<String> shown){
  if(a.token==null||a.api==null||a.user.isEmpty()||id.isEmpty()||shown.size()<2)return false;
  if(a.busy){notice("Дождитесь обновления списка и повторите перенос.");return false;}
  if(serverOrder!=null&&!a.admin()){notice("Общий порядок меняет администратор");return false;}
  return true;
 }
 boolean beginDrag(View source,LinearLayout tile,String id,List<String> shown){
  if(dragging()||!canMove(id,shown))return true;
  if(a.touchPointer<0){chooseDestination(id,shown);return true;}
  Move m=new Move(id,orderKey(),shown,a.generation,a.tab,tile,moveTiles,a.touchPointer,a.touchX,a.touchY);moving=m;
  if(a.scroll!=null)a.scroll.requestDisallowInterceptTouchEvent(true);
  // A bounded local bitmap is only a visual shadow of the existing tile.
  int w=tile.getWidth(),h=tile.getHeight();
  if(w>0&&h>0&&(long)w*h<=4_000_000L&&a.root!=null){
   try{m.bitmap=Bitmap.createBitmap(w,h,Bitmap.Config.ARGB_8888);tile.draw(new Canvas(m.bitmap));m.ghost=new BitmapDrawable(a.getResources(),m.bitmap);m.ghost.setAlpha(225);a.root.getOverlay().add(m.ghost);}catch(RuntimeException ignored){m.bitmap=null;m.ghost=null;}
  }
  tile.setAlpha(.45f);tile.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS);tile.announceForAccessibility("Перемещение плитки. Перетащите на другую плитку.");
  updateDrag(m,a.touchX,a.touchY);a.handler.postDelayed(autoScroll,40);return true;
 }
 boolean inside(View v,float x,float y){Rect r=new Rect();if(!v.isShown()||!v.getLocalVisibleRect(r))return false;int[] loc=new int[2];v.getLocationOnScreen(loc);return r.contains((int)(x-loc[0]),(int)(y-loc[1]));}
 void updateDrag(Move m,float x,float y){
  if(!valid(m))return;
  if(Math.abs(x-m.x)>dp(2)||Math.abs(y-m.y)>dp(2))m.moved=true;
  m.x=x;m.y=y;
  if(m.ghost!=null&&a.root!=null){int[] loc=new int[2];a.root.getLocationOnScreen(loc);int l=Math.round(x-m.offsetX-loc[0]),t=Math.round(y-m.offsetY-loc[1]);m.ghost.setBounds(l,t,l+m.tile.getWidth(),t+m.tile.getHeight());}
  String next="";
  if(a.scroll!=null&&inside(a.scroll,x,y))for(Map.Entry<String,LinearLayout> e:m.targets.entrySet()){
   if(!e.getKey().equals(m.source)&&m.shown.contains(e.getKey())&&inside(e.getValue(),x,y)){next=e.getKey();break;}
  }
  if(!m.target.equals(next)){
   LinearLayout old=m.targets.get(m.target);if(old!=null)restore(old,m.target);m.target=next;
   LinearLayout dest=m.targets.get(next);if(dest!=null){GradientDrawable b=bg(PANEL,16);b.setStroke(dp(3),GOLD);dest.setBackground(b);dest.setAlpha(.9f);}
  }
 }
 final Runnable autoScroll=new Runnable(){public void run(){
  Move m=moving;if(m==null)return;if(!valid(m)){cancelDrag();return;}
  if(a.scroll!=null){int[] loc=new int[2];a.scroll.getLocationOnScreen(loc);float y=m.y-loc[1];int margin=dp(52),h=a.scroll.getHeight(),dy=0;
   if(y>=0&&y<margin)dy=-dp(14);else if(y<=h&&y>h-margin)dy=dp(14);
   if(dy!=0){int before=a.scroll.getScrollY();a.scroll.scrollBy(0,dy);if(before!=a.scroll.getScrollY())updateDrag(m,m.x,m.y);}
  }a.handler.postDelayed(this,40);
 }};
 // Return true to consume the rest of the original touch gesture.
 boolean handleDrag(MotionEvent event){
  Move m=moving;if(m==null)return false;
  if(!valid(m)){cancelDrag();return true;}
  int action=event.getActionMasked(),i=event.findPointerIndex(m.pointer);
  if(action==MotionEvent.ACTION_CANCEL||action==MotionEvent.ACTION_POINTER_DOWN||i<0){cancelDrag();return true;}
  if(action==MotionEvent.ACTION_MOVE||action==MotionEvent.ACTION_UP){
   float x=event.getRawX()+event.getX(i)-event.getX(),y=event.getRawY()+event.getY(i)-event.getY();updateDrag(m,x,y);
   if(action==MotionEvent.ACTION_UP){
    String target=m.target;boolean choose=!m.moved&&target.isEmpty();
    cancelDrag();
    if(!target.isEmpty()){expanded="";clearDetail();saveOrder(TileOrder.move(globalOrder(),m.shown,m.source,target));}
    else if(choose)chooseDestination(m.source,m.shown);
    else a.render();
   }
  }
  return true;
 }
 void chooseDestination(String source,List<String> shown){
  if(!canMove(source,shown))return;
  List<String> targets=new ArrayList<>();List<String> names=new ArrayList<>();
  Map<String,String> labels=new HashMap<>();for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d!=null)labels.put(d.optString("id"),d.optString("name","Устройство"));}
  for(int i=0;i<shown.size();i++){String id=shown.get(i);if(!id.equals(source)){targets.add(id);names.add((i+1)+". "+labels.getOrDefault(id,"Устройство"));}}
  int gen=a.generation,page=a.tab;String key=orderKey();
  new android.app.AlertDialog.Builder(a).setTitle("Переместить плитку на место…").setItems(names.toArray(new String[0]),(dialog,index)->{
   if(a.generation!=gen||a.tab!=page||a.api==null||!key.equals(orderKey())||!canMove(source,shown))return;
   if(!globalIds().containsAll(shown)){notice("Список устройств изменился. Повторите перенос.");return;}
   expanded="";clearDetail();saveOrder(TileOrder.move(globalOrder(),shown,source,targets.get(index)));
  }).setNegativeButton("Отмена",null).show();
 }
 void installMove(LinearLayout tile,String id,List<String> shown){
  moveTiles.put(id,tile);tile.setOnLongClickListener(v->beginDrag(v,tile,id,shown));
 }
 void grid(LinearLayout parent,List<JSONObject> devices,String empty){
  moveTiles.clear();
  if(devices.isEmpty()){a.caption(parent,empty);return;}
  List<String> shown=TileOrder.visible(globalOrder(),ids(devices));
  Map<String,JSONObject> byId=new LinkedHashMap<>();for(JSONObject d:devices)byId.put(d.optString("id"),d);
  List<JSONObject> ordered=new ArrayList<>();for(String id:shown)if(byId.containsKey(id))ordered.add(byId.get(id));
  // Keep details directly below the row of the expanded device.
  int columns=UiLayout.columns(a.getResources().getConfiguration().screenWidthDp,a.getResources().getConfiguration().fontScale);
  for(int i=0;i<ordered.size();i+=columns){
   LinearLayout row=new LinearLayout(a);row.setOrientation(LinearLayout.HORIZONTAL);row.setGravity(Gravity.TOP);JSONObject detail=null;
   for(int j=i;j<Math.min(i+columns,ordered.size());j++){
    JSONObject d=ordered.get(j);LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(0,-2,1);p.setMargins(j==i?0:dp(6),0,j==i?dp(6):0,dp(12));row.addView(tile(d,shown),p);if(expanded.equals(d.optString("id")))detail=d;
   }
   for(int k=Math.min(columns,ordered.size()-i);k<columns;k++)row.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));
   parent.addView(row);if(detail!=null)details(parent,detail);
  }
 }
 LinearLayout tile(JSONObject d,List<String> shown){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean open=expanded.equals(id);
  LinearLayout c=a.vertical();GradientDrawable surface=bg(PANEL,16);surface.setStroke(dp(1),open?GOLD:0xff353538);c.setMinimumHeight(dp(168));c.setBackground(surface);c.setPadding(dp(12),dp(12),dp(12),dp(12));
  c.setContentDescription(name+". "+(online(d)?"В сети":"Нет свежих данных")+". "+(open?"Свернуть":"Развернуть")+". Долгое нажатие — перемещение");
  c.setOnClickListener(v->{if(dragging())return;expanded=open?"":id;clearDetail();tabScroll=tabs==null?tabScroll:tabs.getScrollX();a.render();ensureDetail();});
  installMove(c,id,shown);
  LinearLayout top=new LinearLayout(a);top.setGravity(Gravity.CENTER_VERTICAL);
  ImageView icon=DeviceArtwork.view(a,d);icon.setBackground(bg(0xff262629,10));icon.setPadding(dp(4),dp(4),dp(4),dp(4));top.addView(icon,new LinearLayout.LayoutParams(dp(48),dp(48)));
  top.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));
  if(relay(d)){
   boolean current=d.optBoolean("relay"),live=online(d);Power power=new Power(a,current,live,allowed(d));power.setContentDescription((current?"Выключить ":"Включить ")+name+(allowed(d)?"":". Управление недоступно"));power.setEnabled(allowed(d));power.setOnClickListener(v->{if(!dragging()&&allowed(d))a.confirmSwitch(id,name,current);});power.setOnLongClickListener(v->beginDrag(v,c,id,shown));top.addView(power,new LinearLayout.LayoutParams(dp(48),dp(48)));
  }else{TextView dot=label("●",18,online(d)?GREEN:GRAY,false);top.addView(dot);}
  c.addView(top);c.addView(new View(a),new LinearLayout.LayoutParams(1,dp(8)));
  TextView n=label(name,16,WHITE,true);n.setMaxLines(3);n.setEllipsize(TextUtils.TruncateAt.END);c.addView(n);
  // Use the same device metrics as the expanded details; never send an extra request.
  JSONObject temperature=null;JSONArray readings=a.arr(d,"metrics");
  for(int i=0;i<readings.length();i++){
   JSONObject m=readings.optJSONObject(i);if(m==null)continue;
   if(TileTemperature.isActualTemperature(d.optString("transport"),m.optString("id"),m.optString("dp"),m.optString("unit"),m.optString("kind"),m.optString("class"))){temperature=m;break;}
  }
  String kind=d.optString("kind").toLowerCase(Locale.ROOT);
  if(temperature!=null||kind.equals("climate")||kind.equals("esphome_climate")||kind.contains("temperature")){
   Object value=temperature==null?null:temperature.opt("value");
   String reading=TileTemperature.display(TileTemperature.measurementFresh(online(d),d.optString("transport"),temperature==null?null:temperature.opt("age_seconds")),value);
   TextView degrees=label(reading,26,reading.startsWith("—")?GRAY:WHITE,true);
   degrees.setMaxLines(1);degrees.setEllipsize(TextUtils.TruncateAt.END);degrees.setPadding(0,dp(4),0,dp(2));c.addView(degrees);
   c.setContentDescription(c.getContentDescription()+". Температура: "+reading);
  }

  LinearLayout bottom=new LinearLayout(a);bottom.setGravity(Gravity.CENTER_VERTICAL);
  TextView location=label(room(d),12,GRAY,false);location.setSingleLine(true);location.setEllipsize(TextUtils.TruncateAt.END);bottom.addView(location,new LinearLayout.LayoutParams(0,-2,1));
  TextView arrow=label(open?"⌃":"⌄",22,GRAY,true);arrow.setGravity(Gravity.CENTER);bottom.addView(arrow,new LinearLayout.LayoutParams(dp(28),dp(30)));c.addView(bottom);
  if(kind.equals("smoke")||kind.equals("water")){c.addView(label("Состояние тревоги неизвестно",12,GOLD,true));c.setContentDescription(c.getContentDescription()+". Состояние тревоги неизвестно");}
  String state=online(d)?(relay(d)?(d.optBoolean("relay")?"Включено":"Выключено"):"В сети"):"Нет свежих данных";c.addView(label(state,12,online(d)?(relay(d)&&!d.optBoolean("relay")?GRAY:GREEN):GRAY,true));
  return c;
 }
 void details(LinearLayout parent,JSONObject d){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean fresh=d.optBoolean("fresh");
  LinearLayout c=a.vertical();c.setBackground(a.surface(false));c.setPadding(dp(16),dp(16),dp(16),dp(16));LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.bottomMargin=dp(10);parent.addView(c,p);
  LinearLayout title=new LinearLayout(a);title.setGravity(Gravity.CENTER_VERTICAL);ImageView art=DeviceArtwork.view(a,d);art.setBackground(bg(0xff262629,10));LinearLayout.LayoutParams ap=new LinearLayout.LayoutParams(dp(56),dp(56));ap.rightMargin=dp(12);title.addView(art,ap);title.addView(label(name,20,WHITE,true),new LinearLayout.LayoutParams(0,-2,1));title.addView(a.button("⌃",()->{expanded="";a.render();}),new LinearLayout.LayoutParams(dp(48),dp(48)));c.addView(title);
  c.addView(label((online(d)?"● В сети":"● Нет свежих данных")+" · "+d.optString("transport"),13,online(d)?GREEN:GRAY,false));
  a.caption(c,room(d)+" · "+d.optString("kind",""));a.caption(c,"Обновлено: "+a.val(d,"updated_at"));JSONObject driver=d.optJSONObject("driver");if(driver!=null)a.caption(c,driver.optString("title","Драйвер")+" · "+driverStatus(driver));
  if("smoke".equals(d.optString("kind"))||"water".equals(d.optString("kind")))a.caption(c,"Состояние тревоги неизвестно: наличие связи не подтверждает отсутствие опасности.");
  JSONArray metrics=a.arr(d,"metrics");
  if(metrics.length()==0)a.caption(c,"Нет доступных измерений.");
  else for(int i=0;i<metrics.length();i+=2){
   LinearLayout row=new LinearLayout(a);for(int j=i;j<Math.min(i+2,metrics.length());j++){JSONObject m=metrics.optJSONObject(j);if(m==null)continue;LinearLayout cell=a.vertical();cell.setBackground(a.surface(true));cell.setPadding(dp(12),dp(12),dp(12),dp(12));TextView key=label(m.optString("label"),12,GRAY,false);cell.addView(key);cell.addView(label(TileTemperature.measurementFresh(fresh,d.optString("transport"),m.opt("age_seconds"))?a.number(m.opt("value"))+" "+m.optString("unit"):"—",18,WHITE,true));LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(0,-2,1);cp.setMargins(j==i?0:dp(5),dp(6),j==i?dp(5):0,0);row.addView(cell,cp);}
   if(i+1>=metrics.length())row.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));c.addView(row);
  }
  if(relay(d)){boolean current=d.optBoolean("relay");a.caption(c,fresh?(current?"Реле включено":"Реле выключено"):"Состояние реле устарело");if(allowed(d))c.addView(a.button(current?"Выключить устройство":"Включить устройство",()->a.confirmSwitch(id,name,current)));else a.caption(c,switchReason(d));}
  if(historyDomain(d)!=null){inlineHistory(c,d);c.addView(a.button("Все графики и история",()->a.openDeviceHistory(d)));}
  if(a.owner&&id.startsWith("yandex:"))c.addView(a.button("Управление через Яндекс",()->a.yandexDeviceControl(id.substring(7),name)));
  LinearLayout actions=new LinearLayout(a);
  if(!id.startsWith("esphome:"))actions.addView(a.button(a.favorite(id)?"★ Убрать":"☆ В избранное",()->a.changeFavorite(id)),new LinearLayout.LayoutParams(0,dp(48),1));
  if(a.admin()&&(id.startsWith("wifi:")||id.startsWith("zigbee:")||id.startsWith("yandex:"))&&a.preferences!=null&&a.preferences.optBoolean("writable"))actions.addView(a.button("Настройки",()->a.editors.label(d)),new LinearLayout.LayoutParams(0,dp(48),1));
  if(actions.getChildCount()>0)c.addView(actions);
 }
 static final class Power extends View{
  final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);final boolean on,live,allowed;
  Power(Context c,boolean on,boolean live,boolean allowed){super(c);this.on=on;this.live=live;this.allowed=allowed;setClickable(allowed);}
  @Override protected void onDraw(Canvas c){float w=getWidth(),h=getHeight(),r=Math.min(w,h)/2;p.setStyle(Paint.Style.FILL);p.setColor(!live?0xff262629:on?0xff203a2e:0xff262629);c.drawRoundRect(new RectF(2,2,w-2,h-2),r*.48f,r*.48f,p);p.setColor(!live?GRAY:on?GREEN:WHITE);p.setStrokeWidth(r*.16f);p.setStrokeCap(Paint.Cap.ROUND);p.setStyle(Paint.Style.STROKE);float x=w/2,y=h/2,k=r*.46f;c.drawArc(new RectF(x-k,y-k,x+k,y+k),-50,280,false,p);c.drawLine(x,y-r*.58f,x,y-r*.10f,p);p.setStyle(Paint.Style.FILL);if(!allowed){p.setColor(0xffa5a5a5);c.drawCircle(w*.79f,h*.8f,r*.14f,p);}}
 }
 String historyDomain(JSONObject d){
  String kind=d.optString("kind"),id=d.optString("id");
  if(id.startsWith("wifi:")&&Arrays.asList("metering_breaker","smart_meter","three_phase_meter").contains(kind))return "energy";
  if((id.startsWith("zigbee:")||id.startsWith("yandex:"))&&"climate".equals(kind))return "climate";return null;
 }
 JSONObject expandedDevice(){for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d!=null&&expanded.equals(d.optString("id")))return d;}return null;}
 String defaultMetric(JSONObject d){String kind=d.optString("kind");if("climate".equals(kind))return "temperature";if("three_phase_meter".equals(kind))return "135";if("smart_meter".equals(kind))return "6.power";return "19";}
 String metricLabel(String m){if("usage".equals(m))return "Расход";if("temperature".equals(m))return "Температура";if("humidity".equals(m))return "Влажность";return "Мощность";}
 void inlineHistory(LinearLayout c,JSONObject d){
  c.addView(label("История показаний",16,WHITE,true));String domain=historyDomain(d);
  if(detailMetric.isEmpty())detailMetric=defaultMetric(d);
  LinearLayout buttons=new LinearLayout(a);String[] values="energy".equals(domain)?new String[]{defaultMetric(d),"usage"}:new String[]{"temperature","humidity"};
  for(String m:values){Button b=a.button((m.equals(detailMetric)?"● ":"")+metricLabel(m),()->{detailMetric=m;detailHistory=null;detailError="";detailKey="";a.render();ensureDetail();});buttons.addView(b,new LinearLayout.LayoutParams(0,-2,1));}c.addView(buttons);
  LinearLayout periods=new LinearLayout(a);for(String p:new String[]{"day","week","month"}){String title=p.equals("day")?"24 ч":p.equals("week")?"7 дней":"30 дней";Button b=a.button((p.equals(detailPeriod)?"● ":"")+title,()->{detailPeriod=p;detailHistory=null;detailError="";detailKey="";a.render();ensureDetail();});periods.addView(b,new LinearLayout.LayoutParams(0,-2,1));}c.addView(periods);
  String key=d.optString("id")+"|"+detailMetric+"|"+detailPeriod;
  if(key.equals(detailKey)&&detailHistory!=null){JSONObject summary=a.obj(detailHistory,"summary"),metric=a.obj(detailHistory,"metric");String unit=metric.optString("unit");if(summary.optInt("count")==0)a.caption(c,"За выбранный период нет измерений.");else{
   c.addView(new HistoryPlot(a,detailHistory,unit),new LinearLayout.LayoutParams(-1,dp(205)));a.caption(c,"Мин. "+a.number(summary.opt("min"))+" · макс. "+a.number(summary.opt("max"))+" "+unit);
  }}else if(key.equals(detailKey)&&!detailError.isEmpty())a.caption(c,detailError);
  else a.caption(c,"Загрузка истории…");
 }
 void ensureDetail(){
  if(dragging()||a.token==null||a.busy||detailLoading||expanded.isEmpty()||!(a.tab==MainActivity.HOME||a.tab==MainActivity.DEVICES||a.tab==MainActivity.FAVORITES||a.tab==MainActivity.YANDEX))return;
  JSONObject d=expandedDevice();if(d==null)return;String domain=historyDomain(d);if(domain==null)return;
  if(detailMetric.isEmpty())detailMetric=defaultMetric(d);
  String source=d.optString("id"),key=source+"|"+detailMetric+"|"+detailPeriod;
  if(key.equals(detailKey)&&(detailHistory!=null||!detailError.isEmpty())&&android.os.SystemClock.elapsedRealtime()-detailAt<120000)return;
  String id=source.startsWith("wifi:")?source.substring(5):source;
  String endpoint="/"+domain+"/history?did="+android.net.Uri.encode(id)+"&metric="+android.net.Uri.encode(detailMetric)+"&period="+detailPeriod;
  Api api=a.api;String token=a.token;JSONObject[] result={null};String[] error={""};detailLoading=true;
  a.request(()->{try{result[0]=api.get(endpoint,token);}catch(Api.Failure e){if(e.status==401)throw e;error[0]="История этого показателя недоступна.";}catch(Exception e){error[0]="Не удалось загрузить историю.";}},()->{
   detailLoading=false;String current=expanded+"|"+detailMetric+"|"+detailPeriod;if(current.equals(key)){detailKey=key;detailHistory=result[0];detailError=error[0];detailAt=android.os.SystemClock.elapsedRealtime();}
   a.status.setText("● На связи · "+a.user);a.render();if(!current.equals(key))ensureDetail();
  },false);
 }
 static final class Bars extends View{
  final WeekUsage week;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);final SimpleDateFormat date=new SimpleDateFormat("dd.MM",Locale.ROOT);
  Bars(Context c,WeekUsage w,String zone){super(c);week=w;date.setTimeZone(TimeZone.getTimeZone(zone));setContentDescription("График расхода за семь последовательных суток");}
  @Override protected void onDraw(Canvas c){float w=getWidth(),h=getHeight(),d=getResources().getDisplayMetrics().density;if(w<7*d||h<20*d)return;float step=w/7,base=h-23*d,top=9*d;double max=week.maximum();p.setStrokeWidth(d);p.setColor(0xff353538);for(int line=0;line<=3;line++){float y=base-(base-top)*line/3;c.drawLine(0,y,w,y,p);}p.setStrokeWidth(Math.max(2*d,Math.min(20*d,step*.58f)));p.setStrokeCap(Paint.Cap.BUTT);
   for(int i=0;i<7;i++){float x=step*(i+.5f);p.setColor(week.seen[i]?(i==6?GOLD:0xff5e574c):0xff626268);float height=week.seen[i]&&max>0?(float)(week.sums[i]/max)*(base-top):0;c.drawLine(x,base,x,base-Math.max(week.seen[i]?2*d:0,height),p);p.setTextSize(Math.min(11*d,step*.27f));p.setTextAlign(Paint.Align.CENTER);p.setColor(GRAY);c.drawText(date.format(new Date(week.slotEnd(i)*1000L)),x,h-6*d,p);}
  }
 }
}
