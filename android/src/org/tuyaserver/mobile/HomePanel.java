package org.tuyaserver.mobile;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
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
 void reset(){selected="all";expanded="";tabScroll=0;clearDetail();}
 void clearDetail(){detailKey="";detailMetric="";detailHistory=null;detailError="";detailPeriod="day";detailLoading=false;detailAt=0;}
 int dp(float x){return a.dp(x);}
 GradientDrawable bg(int color,float radius){GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(dp(radius));return d;}
 TextView label(String t,int size,int color,boolean bold){TextView v=a.text(t,size,color);if(bold)v.setTypeface(Typeface.create("sans-serif-medium",Typeface.NORMAL));return v;}
 String room(JSONObject d){String r=d.optString("location","").trim();return r.isEmpty()?"Без помещения":r;}
 boolean online(JSONObject d){return d.optBoolean("online")&&d.optBoolean("fresh");}
 boolean relay(JSONObject d){return d.opt("relay") instanceof Boolean;}
 boolean allowed(JSONObject d){JSONObject actions=d.optJSONObject("actions");return online(d)&&relay(d)&&actions!=null&&actions.optBoolean("switch");}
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
  t.setOnClickListener(v->{tabScroll=tabs.getScrollX();selected=key;expanded="";clearDetail();a.render();});row.addView(t,new LinearLayout.LayoutParams(-2,-2));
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
 void grid(LinearLayout parent,List<JSONObject> devices,String empty){
  if(devices.isEmpty()){a.caption(parent,empty);return;}
  // A detail card spans both columns directly below its original row.
  int columns=UiLayout.columns(a.getResources().getConfiguration().screenWidthDp,a.getResources().getConfiguration().fontScale);
  for(int i=0;i<devices.size();i+=columns){
   LinearLayout row=new LinearLayout(a);row.setOrientation(LinearLayout.HORIZONTAL);row.setGravity(Gravity.TOP);JSONObject detail=null;
   for(int j=i;j<Math.min(i+columns,devices.size());j++){
    JSONObject d=devices.get(j);LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(0,-2,1);p.setMargins(j==i?0:dp(6),0,j==i?dp(6):0,dp(12));row.addView(tile(d),p);if(expanded.equals(d.optString("id")))detail=d;
   }
   for(int k=Math.min(columns,devices.size()-i);k<columns;k++)row.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));
   parent.addView(row);if(detail!=null)details(parent,detail);
  }
 }
 LinearLayout tile(JSONObject d){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean open=expanded.equals(id);
  LinearLayout c=a.vertical();GradientDrawable surface=bg(PANEL,16);surface.setStroke(dp(1),open?GOLD:0xff353538);c.setMinimumHeight(dp(168));c.setBackground(surface);c.setPadding(dp(12),dp(12),dp(12),dp(12));
  c.setContentDescription(name+". "+(online(d)?"В сети":"Нет свежих данных")+". "+(open?"Свернуть":"Развернуть"));
  c.setOnClickListener(v->{expanded=open?"":id;clearDetail();tabScroll=tabs==null?tabScroll:tabs.getScrollX();a.render();ensureDetail();});
  LinearLayout top=new LinearLayout(a);top.setGravity(Gravity.CENTER_VERTICAL);
  ImageView icon=DeviceArtwork.view(a,d);icon.setBackground(bg(0xff262629,10));icon.setPadding(dp(4),dp(4),dp(4),dp(4));top.addView(icon,new LinearLayout.LayoutParams(dp(48),dp(48)));
  top.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));
  if(relay(d)){
   boolean current=d.optBoolean("relay"),live=online(d);Power power=new Power(a,current,live,allowed(d));power.setContentDescription((current?"Выключить ":"Включить ")+name+(allowed(d)?"":". Управление недоступно"));power.setEnabled(allowed(d));power.setOnClickListener(v->{if(allowed(d))a.confirmSwitch(id,name,current);});top.addView(power,new LinearLayout.LayoutParams(dp(48),dp(48)));
  }else{TextView dot=label("●",18,online(d)?GREEN:GRAY,false);top.addView(dot);}
  c.addView(top);c.addView(new View(a),new LinearLayout.LayoutParams(1,dp(8)));
  TextView n=label(name,16,WHITE,true);n.setMaxLines(3);n.setEllipsize(TextUtils.TruncateAt.END);c.addView(n);
  LinearLayout bottom=new LinearLayout(a);bottom.setGravity(Gravity.CENTER_VERTICAL);
  TextView location=label(room(d),12,GRAY,false);location.setSingleLine(true);location.setEllipsize(TextUtils.TruncateAt.END);bottom.addView(location,new LinearLayout.LayoutParams(0,-2,1));
  TextView arrow=label(open?"⌃":"⌄",22,GRAY,true);arrow.setGravity(Gravity.CENTER);bottom.addView(arrow,new LinearLayout.LayoutParams(dp(28),dp(30)));c.addView(bottom);
  String state=online(d)?(relay(d)?(d.optBoolean("relay")?"Включено":"Выключено"):"В сети"):"Нет свежих данных";c.addView(label(state,12,online(d)?(relay(d)&&!d.optBoolean("relay")?GRAY:GREEN):GRAY,true));
  return c;
 }
 void details(LinearLayout parent,JSONObject d){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean fresh=d.optBoolean("fresh");
  LinearLayout c=a.vertical();c.setBackground(a.surface(false));c.setPadding(dp(16),dp(16),dp(16),dp(16));LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.bottomMargin=dp(10);parent.addView(c,p);
  LinearLayout title=new LinearLayout(a);title.setGravity(Gravity.CENTER_VERTICAL);ImageView art=DeviceArtwork.view(a,d);art.setBackground(bg(0xff262629,10));LinearLayout.LayoutParams ap=new LinearLayout.LayoutParams(dp(56),dp(56));ap.rightMargin=dp(12);title.addView(art,ap);title.addView(label(name,20,WHITE,true),new LinearLayout.LayoutParams(0,-2,1));title.addView(a.button("⌃",()->{expanded="";a.render();}),new LinearLayout.LayoutParams(dp(48),dp(48)));c.addView(title);
  c.addView(label((online(d)?"● В сети":"● Нет свежих данных")+" · "+d.optString("transport"),13,online(d)?GREEN:GRAY,false));
  a.caption(c,room(d)+" · "+d.optString("kind",""));a.caption(c,"Обновлено: "+a.val(d,"updated_at"));
  JSONArray metrics=a.arr(d,"metrics");
  if(metrics.length()==0)a.caption(c,"Нет доступных измерений.");
  else for(int i=0;i<metrics.length();i+=2){
   LinearLayout row=new LinearLayout(a);for(int j=i;j<Math.min(i+2,metrics.length());j++){JSONObject m=metrics.optJSONObject(j);if(m==null)continue;LinearLayout cell=a.vertical();cell.setBackground(a.surface(true));cell.setPadding(dp(12),dp(12),dp(12),dp(12));TextView key=label(m.optString("label"),12,GRAY,false);cell.addView(key);cell.addView(label(fresh?a.number(m.opt("value"))+" "+m.optString("unit"):"—",18,WHITE,true));LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(0,-2,1);cp.setMargins(j==i?0:dp(5),dp(6),j==i?dp(5):0,0);row.addView(cell,cp);}
   if(i+1>=metrics.length())row.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));c.addView(row);
  }
  if(relay(d)){boolean current=d.optBoolean("relay");a.caption(c,fresh?(current?"Реле включено":"Реле выключено"):"Состояние реле устарело");if(allowed(d))c.addView(a.button(current?"Выключить устройство":"Включить устройство",()->a.confirmSwitch(id,name,current)));else a.caption(c,!a.mobileControl?"Мобильное управление выключено или нет прав":!online(d)?"Нет свежего состояния":"Управление не разрешено для этого устройства");}
  if(historyDomain(d)!=null){inlineHistory(c,d);c.addView(a.button("Все графики и история",()->a.openDeviceHistory(d)));}
  if(a.owner&&id.startsWith("yandex:"))c.addView(a.button("Управление через Яндекс",()->a.yandexDeviceControl(id.substring(7),name)));
  LinearLayout actions=new LinearLayout(a);
  if(!id.startsWith("esphome:"))actions.addView(a.button(a.favorite(id)?"★ Убрать":"☆ В избранное",()->a.changeFavorite(id)),new LinearLayout.LayoutParams(0,dp(48),1));
  if(a.admin()&&(id.startsWith("wifi:")||id.startsWith("zigbee:"))&&a.preferences!=null&&a.preferences.optBoolean("writable"))actions.addView(a.button("Настройки",()->a.editors.label(d)),new LinearLayout.LayoutParams(0,dp(48),1));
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
  if(a.token==null||a.busy||detailLoading||expanded.isEmpty()||!(a.tab==MainActivity.HOME||a.tab==MainActivity.DEVICES||a.tab==MainActivity.FAVORITES||a.tab==MainActivity.YANDEX))return;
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
