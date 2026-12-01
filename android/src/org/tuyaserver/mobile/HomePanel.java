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
 static final int PANEL=0xff1b1b1c, GREEN=0xff23c8a5, WHITE=0xfff5f5f5, GRAY=0xff999b9e, GOLD=0xfff0b65b;
 final MainActivity a;String selected="favorites",expanded="";int tabScroll=0;
 HorizontalScrollView tabs;
 HomePanel(MainActivity a){this.a=a;}
 void reset(){selected="favorites";expanded="";tabScroll=0;}
 int dp(float x){return a.dp(x);}
 GradientDrawable bg(int color,float radius){GradientDrawable d=new GradientDrawable();d.setColor(color);d.setCornerRadius(dp(radius));return d;}
 TextView label(String t,int size,int color,boolean bold){TextView v=a.text(t,size,color);if(bold)v.setTypeface(null,Typeface.BOLD);return v;}
 String room(JSONObject d){String r=d.optString("location","").trim();return r.isEmpty()?"Без помещения":r;}
 boolean online(JSONObject d){return d.optBoolean("online")&&d.optBoolean("fresh");}
 boolean relay(JSONObject d){return d.opt("relay") instanceof Boolean;}
 boolean allowed(JSONObject d){JSONObject actions=d.optJSONObject("actions");return online(d)&&relay(d)&&actions!=null&&actions.optBoolean("switch");}
 void render(){
  tabs=new HorizontalScrollView(a);tabs.setHorizontalScrollBarEnabled(false);LinearLayout row=new LinearLayout(a);row.setGravity(Gravity.CENTER_VERTICAL);tabs.addView(row);
  addTab(row,"Избранное","favorites");addTab(row,"Все","all");
  TreeSet<String> rooms=new TreeSet<>(String.CASE_INSENSITIVE_ORDER);
  for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d!=null)rooms.add(room(d));}
  for(String r:rooms)addTab(row,r,"room:"+r);
  JSONArray groups=a.arr(a.obj(a.preferences,"prefs"),"groups");for(int i=0;i<groups.length();i++){JSONObject g=groups.optJSONObject(i);if(g!=null)addTab(row,g.optString("name"),"group:"+g.optString("id"));}
  a.content.addView(tabs,new LinearLayout.LayoutParams(-1,dp(54)));tabs.post(()->tabs.scrollTo(tabScroll,0));
  if(a.widget("obsOverviewMain"))energy();
  ArrayList<JSONObject> items=new ArrayList<>();
  for(int i=0;i<a.devices.length();i++){JSONObject d=a.devices.optJSONObject(i);if(d==null)continue;String id=d.optString("id");
   if("all".equals(selected)||"favorites".equals(selected)&&a.favorite(id)||selected.equals("room:"+room(d))||selected.startsWith("group:")&&a.editors.inGroup(selected.substring(6),id))items.add(d);
  }
  grid(a.content,items,"favorites".equals(selected)?"В избранном пока нет устройств. Откройте «Все» и добавьте нужные.":"В этом разделе нет устройств.");
 }
 void addTab(LinearLayout row,String title,String key){
  TextView t=label(title,20,selected.equals(key)?WHITE:GRAY,selected.equals(key));t.setGravity(Gravity.CENTER);t.setPadding(dp(8),0,dp(12),0);t.setSingleLine(true);t.setMinHeight(dp(48));
  t.setOnClickListener(v->{tabScroll=tabs.getScrollX();selected=key;expanded="";a.render();});row.addView(t,new LinearLayout.LayoutParams(-2,-1));
 }
 void energy(){
  LinearLayout c=a.vertical();c.setBackground(bg(PANEL,20));c.setPadding(dp(14),dp(12),dp(14),dp(14));LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(-1,-2);cp.bottomMargin=dp(12);a.content.addView(c,cp);
  TextView title=label("⚡  Домашнее энергопотребление",16,WHITE,true);c.addView(title);
  JSONObject usage=a.weekUsage;
  if(usage==null){a.caption(c,a.energy==null?"Загрузка показаний…":a.energy.isNull("root_id")?"Основной счётчик не настроен или недоступен.":"Нет недельных показаний.");c.setOnClickListener(v->a.selectPage(MainActivity.ENERGY));return;}
  try{
   WeekUsage week=new WeekUsage(usage.getLong("start"),usage.getLong("end"),usage.getLong("bucket"));
   JSONArray points=a.arr(usage,"points");for(int i=0;i<points.length();i++){JSONObject p=points.optJSONObject(i);if(p!=null)week.add(p.optLong("bucket",-1),p.optDouble("value",Double.NaN),p.optLong("count"));}
   JSONObject sum=a.obj(usage,"summary");
   LinearLayout row=new LinearLayout(a);row.setGravity(Gravity.CENTER_VERTICAL);LinearLayout left=a.vertical();
   left.addView(label("Последние 7 суток",13,GOLD,true));Object total=sum.opt("total");TextView amount=label(a.number(total),28,WHITE,true);amount.setMaxLines(1);amount.setEllipsize(TextUtils.TruncateAt.END);left.addView(amount);left.addView(label("кВт·ч",13,GRAY,false));
   row.addView(left,new LinearLayout.LayoutParams(0,-2,1));String timezone=a.energy.optString("timezone","UTC");
   row.addView(new Bars(a,week,timezone),new LinearLayout.LayoutParams(0,dp(112),1.6f));c.addView(row);
   long coverage=sum.optLong("covered_seconds",0);a.caption(c,"Основной ввод · учтено "+Math.min(100,Math.max(0,Math.round(100.0*coverage/604800)))+"% времени");
   c.setOnClickListener(v->a.selectPage(MainActivity.ENERGY));
  }catch(Exception e){a.caption(c,"История пока недоступна.");}
 }
 void grid(LinearLayout parent,List<JSONObject> devices,String empty){
  if(devices.isEmpty()){a.caption(parent,empty);return;}
  // A detail card spans both columns directly below its original row.
  for(int i=0;i<devices.size();i+=2){
   LinearLayout row=new LinearLayout(a);row.setOrientation(LinearLayout.HORIZONTAL);row.setGravity(Gravity.TOP);JSONObject detail=null;
   for(int j=i;j<Math.min(i+2,devices.size());j++){
    JSONObject d=devices.get(j);LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(0,dp(154),1);p.setMargins(j==i?0:dp(5),0,j==i?dp(5):0,dp(10));row.addView(tile(d),p);if(expanded.equals(d.optString("id")))detail=d;
   }
   if(i+1>=devices.size())row.addView(new View(a),new LinearLayout.LayoutParams(0,dp(154),1));
   parent.addView(row);if(detail!=null)details(parent,detail);
  }
 }
 LinearLayout tile(JSONObject d){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean open=expanded.equals(id);
  LinearLayout c=a.vertical();GradientDrawable surface=bg(PANEL,19);if(open)surface.setStroke(dp(1),GOLD);c.setBackground(surface);c.setPadding(dp(12),dp(10),dp(12),dp(10));
  c.setContentDescription(name+". "+(online(d)?"В сети":"Нет свежих данных")+". "+(open?"Свернуть":"Развернуть"));
  c.setOnClickListener(v->{expanded=open?"":id;tabScroll=tabs==null?tabScroll:tabs.getScrollX();a.render();});
  LinearLayout top=new LinearLayout(a);top.setGravity(Gravity.CENTER_VERTICAL);
  DeviceGlyph icon=new DeviceGlyph(a,d.optString("kind"),d.optString("transport"),relay(d));icon.setBackground(bg(0xffefefed,12));top.addView(icon,new LinearLayout.LayoutParams(dp(48),dp(48)));
  top.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));
  if(relay(d)){
   boolean current=d.optBoolean("relay"),live=online(d);Power power=new Power(a,current,live,allowed(d));power.setContentDescription((current?"Выключить ":"Включить ")+name+(allowed(d)?"":". Управление недоступно"));power.setEnabled(allowed(d));power.setOnClickListener(v->{if(allowed(d))a.confirmSwitch(id,name,current);});top.addView(power,new LinearLayout.LayoutParams(dp(44),dp(44)));
  }else{TextView dot=label("●",18,online(d)?GREEN:GRAY,false);top.addView(dot);}
  c.addView(top);c.addView(new View(a),new LinearLayout.LayoutParams(1,0,1));
  TextView n=label(name,17,WHITE,true);n.setMaxLines(2);n.setEllipsize(TextUtils.TruncateAt.END);c.addView(n);
  LinearLayout bottom=new LinearLayout(a);bottom.setGravity(Gravity.CENTER_VERTICAL);
  TextView location=label(room(d),12,GRAY,false);location.setSingleLine(true);location.setEllipsize(TextUtils.TruncateAt.END);bottom.addView(location,new LinearLayout.LayoutParams(0,dp(25),1));
  TextView arrow=label(open?"⌃":"⌄",22,GRAY,true);arrow.setGravity(Gravity.CENTER);bottom.addView(arrow,new LinearLayout.LayoutParams(dp(28),dp(30)));c.addView(bottom);
  return c;
 }
 void details(LinearLayout parent,JSONObject d){
  String id=d.optString("id"),name=d.optString("name","Устройство");boolean fresh=d.optBoolean("fresh");
  LinearLayout c=a.vertical();c.setBackground(bg(PANEL,19));c.setPadding(dp(14),dp(12),dp(14),dp(12));LinearLayout.LayoutParams p=new LinearLayout.LayoutParams(-1,-2);p.bottomMargin=dp(10);parent.addView(c,p);
  LinearLayout title=new LinearLayout(a);title.setGravity(Gravity.CENTER_VERTICAL);title.addView(label(name,20,WHITE,true),new LinearLayout.LayoutParams(0,-2,1));title.addView(a.button("Свернуть ⌃",()->{expanded="";a.render();}),new LinearLayout.LayoutParams(-2,dp(48)));c.addView(title);
  c.addView(label((online(d)?"● В сети":"● Нет свежих данных")+" · "+d.optString("transport"),13,online(d)?GREEN:GRAY,false));
  a.caption(c,room(d)+" · "+d.optString("kind",""));a.caption(c,"Обновлено: "+a.val(d,"updated_at"));
  JSONArray metrics=a.arr(d,"metrics");
  if(metrics.length()==0)a.caption(c,"Нет доступных измерений.");
  else for(int i=0;i<metrics.length();i+=2){
   LinearLayout row=new LinearLayout(a);for(int j=i;j<Math.min(i+2,metrics.length());j++){JSONObject m=metrics.optJSONObject(j);if(m==null)continue;LinearLayout cell=a.vertical();cell.setBackground(bg(0xff111315,12));cell.setPadding(dp(10),dp(10),dp(10),dp(10));TextView key=label(m.optString("label"),12,GRAY,false);cell.addView(key);cell.addView(label(fresh?a.number(m.opt("value"))+" "+m.optString("unit"):"—",18,WHITE,true));LinearLayout.LayoutParams cp=new LinearLayout.LayoutParams(0,-2,1);cp.setMargins(j==i?0:dp(5),dp(6),j==i?dp(5):0,0);row.addView(cell,cp);}
   if(i+1>=metrics.length())row.addView(new View(a),new LinearLayout.LayoutParams(0,1,1));c.addView(row);
  }
  if(relay(d)){boolean current=d.optBoolean("relay");a.caption(c,fresh?(current?"Реле включено":"Реле выключено"):"Состояние реле устарело");if(allowed(d))c.addView(a.button(current?"Выключить устройство":"Включить устройство",()->a.confirmSwitch(id,name,current)));else a.caption(c,!a.mobileControl?"Мобильное управление выключено или нет прав":!online(d)?"Нет свежего состояния":"Управление не разрешено для этого устройства");}
  if(Arrays.asList("metering_breaker","smart_meter","three_phase_meter","climate").contains(d.optString("kind")))c.addView(a.button("Графики и история",()->a.openDeviceHistory(d)));
  LinearLayout actions=new LinearLayout(a);
  if(!id.startsWith("esphome:"))actions.addView(a.button(a.favorite(id)?"★ Убрать":"☆ В избранное",()->a.changeFavorite(id)),new LinearLayout.LayoutParams(0,dp(48),1));
  if(a.admin()&&(id.startsWith("wifi:")||id.startsWith("zigbee:"))&&a.preferences!=null&&a.preferences.optBoolean("writable"))actions.addView(a.button("Настройки",()->a.editors.label(d)),new LinearLayout.LayoutParams(0,dp(48),1));
  if(actions.getChildCount()>0)c.addView(actions);
 }
 static final class Power extends View{
  final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);final boolean on,live,allowed;
  Power(Context c,boolean on,boolean live,boolean allowed){super(c);this.on=on;this.live=live;this.allowed=allowed;setClickable(allowed);}
  @Override protected void onDraw(Canvas c){float w=getWidth(),h=getHeight(),r=Math.min(w,h)/2;p.setStyle(Paint.Style.FILL);p.setColor(!live?0xff353638:on?GREEN:0xff525254);c.drawCircle(w/2,h/2,r-2,p);p.setColor(0xff111719);p.setStrokeWidth(r*.16f);p.setStrokeCap(Paint.Cap.ROUND);p.setStyle(Paint.Style.STROKE);float x=w/2,y=h/2,k=r*.46f;c.drawArc(new RectF(x-k,y-k,x+k,y+k),-50,280,false,p);c.drawLine(x,y-r*.58f,x,y-r*.10f,p);p.setStyle(Paint.Style.FILL);if(!allowed){p.setColor(0xffa5a5a5);c.drawCircle(w*.79f,h*.8f,r*.14f,p);}}
 }
 static final class DeviceGlyph extends View{
  final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);final String kind,transport;final boolean relay;
  DeviceGlyph(Context c,String kind,String transport,boolean relay){super(c);this.kind=kind;this.transport=transport;this.relay=relay;setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);}
  @Override protected void onDraw(Canvas c){
   float w=getWidth(),h=getHeight();c.save();c.scale(w/48f,h/48f);
   p.setStyle(Paint.Style.FILL);p.setColor(0xffb4b8bc);
   if(kind.contains("meter")||kind.contains("breaker")||relay){
    boolean wide=kind.equals("three_phase_meter");float l=wide?8:16,r=wide?40:32;c.drawRoundRect(new RectF(l,5,r,43),3,3,p);
    p.setColor(0xfff7f7f5);c.drawRoundRect(new RectF(l+2,6,r-2,41),2,2,p);p.setColor(0xff333c45);c.drawRoundRect(new RectF(l+3,13,r-3,30),2,2,p);
    p.setColor(0xff74b9bf);c.drawRect(l+5,16,r-5,18,p);p.setColor(0xff909aa2);c.drawRect(l+5,21,r-5,23,p);p.setColor(0xff3d8890);c.drawCircle(24,34,3,p);
   }else if(kind.contains("climate")||kind.contains("sensor")){
    c.drawRoundRect(new RectF(7,9,41,39),7,7,p);p.setColor(0xfff7f7f5);c.drawRoundRect(new RectF(9,11,39,37),6,6,p);p.setColor(0xff394a52);c.drawRoundRect(new RectF(12,14,36,31),2,2,p);p.setTextSize(9);p.setColor(0xffb1dbdd);c.drawText("°C",19,26,p);
   }else if(kind.contains("contact")||kind.contains("door")){
    c.drawRoundRect(new RectF(7,9,28,39),4,4,p);c.drawRoundRect(new RectF(32,13,40,35),3,3,p);p.setColor(0xff4ba9a6);c.drawCircle(17,15,2,p);
   }else{
    c.drawRoundRect(new RectF(7,8,41,40),7,7,p);p.setColor(0xfffafaf9);c.drawRoundRect(new RectF(8,8,40,38),6,6,p);p.setColor(0xff7cb4b6);c.drawCircle(24,33,2,p);
   }c.restore();
  }
 }
 static final class Bars extends View{
  final WeekUsage week;final Paint p=new Paint(Paint.ANTI_ALIAS_FLAG);final SimpleDateFormat date=new SimpleDateFormat("dd.MM",Locale.ROOT);
  Bars(Context c,WeekUsage w,String zone){super(c);week=w;date.setTimeZone(TimeZone.getTimeZone(zone));setContentDescription("График расхода за семь последовательных суток");}
  @Override protected void onDraw(Canvas c){float w=getWidth(),h=getHeight(),d=getResources().getDisplayMetrics().density;if(w<7*d||h<20*d)return;float step=w/7,base=h-23*d,top=9*d;double max=week.maximum();p.setStrokeWidth(Math.max(2*d,Math.min(7*d,step*.42f)));p.setStrokeCap(Paint.Cap.ROUND);
   for(int i=0;i<7;i++){float x=step*(i+.5f);p.setColor(week.seen[i]?GOLD:0xff626268);float height=week.seen[i]&&max>0?(float)(week.sums[i]/max)*(base-top):0;c.drawLine(x,base,x,base-Math.max(week.seen[i]?2*d:0,height),p);p.setTextSize(Math.min(9*d,step*.24f));p.setTextAlign(Paint.Align.CENTER);p.setColor(GRAY);c.drawText(date.format(new Date(week.slotEnd(i)*1000L)),x,h-6*d,p);}
  }
 }
}
