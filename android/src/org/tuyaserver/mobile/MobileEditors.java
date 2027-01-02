package org.tuyaserver.mobile;
import android.app.AlertDialog;
import android.content.DialogInterface;
import android.text.InputType;
import android.view.View;
import android.widget.*;
import org.json.*;
import java.util.*;

/** Native, revision-aware metadata editors. No hardware operations here. */
final class MobileEditors {
 final MainActivity a;
 MobileEditors(MainActivity activity){a=activity;}
 interface Save{void run()throws Exception;}
 JSONObject copy(JSONObject o){try{return new JSONObject(o.toString());}catch(JSONException e){throw new IllegalArgumentException();}}
 JSONObject json(Object... values){JSONObject o=new JSONObject();try{for(int i=0;i<values.length;i+=2)o.put((String)values[i],values[i+1]==null?JSONObject.NULL:values[i+1]);return o;}catch(JSONException e){throw new IllegalArgumentException(e);}}
 JSONObject at(JSONArray v,int i){JSONObject o=v.optJSONObject(i);return o==null?new JSONObject():o;}
 JSONArray arr(JSONObject o,String k){return a.arr(o,k);}
 JSONObject obj(JSONObject o,String k){return a.obj(o,k);}
 boolean enabled(JSONObject r){return r.optBoolean("enabled")||r.optInt("enabled")==1;}
 boolean ready(){return !a.busy&&a.token!=null;}
 void toast(String s){Toast.makeText(a,s,Toast.LENGTH_LONG).show();}
 void confirm(String title,Runnable action){new AlertDialog.Builder(a).setTitle(title).setMessage("Изменение сохранится на сервере.").setNegativeButton("Отмена",null).setPositiveButton("Подтвердить",(d,w)->{if(ready())action.run();}).show();}
 void write(String path,JSONObject data){a.writeMetadata(path,data,null);}
 AlertDialog pendingTariffDialog;
 final class Form{
  final LinearLayout box=a.vertical();
  final ScrollView scroll=new ScrollView(a);
  Form(){box.setPadding(a.dp(16),a.dp(8),a.dp(16),a.dp(16));scroll.addView(box);}
  void note(String s){a.caption(box,s);}
  EditText field(String title,String value,int type){note(title);EditText e=new EditText(a);e.setTextColor(MainActivity.TEXT);e.setSingleLine(true);e.setInputType(type);e.setText(value);box.addView(e);return e;}
  EditText text(String title,String value){return field(title,value,InputType.TYPE_CLASS_TEXT);}
  EditText num(String title,String value){return field(title,value,InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_FLAG_DECIMAL|InputType.TYPE_NUMBER_FLAG_SIGNED);}
  CheckBox check(String title,boolean checked){CheckBox b=new CheckBox(a);b.setText(title);b.setTextColor(MainActivity.TEXT);b.setChecked(checked);box.addView(b);return b;}
  Spinner choose(String title,String[] labels,String[] values,String current){note(title);Spinner p=new Spinner(a);ArrayAdapter<String> adapter=new ArrayAdapter<>(a,android.R.layout.simple_spinner_item,labels);adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);p.setAdapter(adapter);android.graphics.drawable.GradientDrawable selectorBg=new android.graphics.drawable.GradientDrawable();selectorBg.setColor(0xff262629);selectorBg.setCornerRadius(a.dp(14));p.setBackground(selectorBg);p.setPadding(a.dp(12),a.dp(10),a.dp(12),a.dp(10));p.setTag(values);for(int i=0;i<values.length;i++)if(values[i].equals(current))p.setSelection(i);box.addView(p);return p;}
  void show(String title,Save save){AlertDialog d=new AlertDialog.Builder(a).setTitle(title).setView(scroll).setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null).create();d.setOnShowListener(v->d.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener(w->{if(!ready()){toast("Дождитесь окончания запроса");return;}try{save.run();if(!"Настройки тарифов и энергомонитора".equals(title))d.dismiss();}catch(Exception ex){toast("Проверьте заполнение полей");}}));d.show();if("Настройки тарифов и энергомонитора".equals(title))pendingTariffDialog=d;if(d.getWindow()!=null)d.getWindow().setBackgroundDrawable(a.surface(false));}
 }
 String str(EditText e){return e.getText().toString().trim();}
 double number(EditText e){double v=Double.parseDouble(str(e).replace(',','.'));if(!Double.isFinite(v))throw new IllegalArgumentException();return v;}
 long integer(EditText e){return Long.parseLong(str(e));}
 String choice(Spinner p){String[] vals=(String[])p.getTag();int i=p.getSelectedItemPosition();if(i<0||i>=vals.length)throw new IllegalArgumentException();return vals[i];}
 String value(JSONObject r,String key,String def){return r==null||r.isNull(key)?def:r.optString(key);}
 Object id(JSONObject r,String key){return r==null?JSONObject.NULL:r.optLong(key);}
 Spinner items(Form f,String title,JSONArray data,String key,String selected,boolean allowEmpty){
  ArrayList<String> names=new ArrayList<>(),vals=new ArrayList<>();
  if(allowEmpty){names.add("Нет");vals.add("");}
  for(int i=0;i<data.length();i++){JSONObject v=at(data,i);String k=v.optString(key);if(k.isEmpty()||vals.contains(k))continue;names.add(v.optString("name",k));vals.add(k);}
  if(!selected.isEmpty()&&!vals.contains(selected)){vals.add(selected);names.add("Недоступное устройство");}
  return f.choose(title,names.toArray(new String[0]),vals.toArray(new String[0]),selected);
 }
 void cloudLabel(JSONObject d){
  if(!a.admin()||!ready())return;
  final Api client=a.api;final String token=a.token;
  ArrayList<String> labels=new ArrayList<>(),keys=new ArrayList<>();
  ArrayList<JSONObject> targets=new ArrayList<>();
  labels.add("Оставить расположение");keys.add("keep");targets.add(null);
  labels.add("Снять с плана и вернуть комнату Яндекса");keys.add("reset");targets.add(json("plan",0,"revision",0,"room",""));
  a.request(()->{
   JSONArray plans=arr(client.get("/site-plans",token),"plans");
   for(int i=0;i<plans.length();i++){
    long pid=at(plans,i).optLong("id");if(pid<=0)continue;
    JSONObject plan=client.get("/site-plans/"+pid,token);
    JSONArray objects=arr(plan,"objects");
    for(int j=0;j<objects.length();j++){
     JSONObject r=at(objects,j);if(!"room".equals(r.optString("kind")))continue;
     labels.add(plan.optString("name")+" · "+r.optString("name"));keys.add(pid+"/"+r.optString("id"));
     targets.add(json("plan",pid,"revision",plan.getLong("revision"),"room",r.getString("id")));
    }
   }
  },()->{
   if(!ready()||!a.admin()||client!=a.api||!token.equals(a.token))return;
   Form f=new Form();
   f.note("Яндекс · "+d.optString("original_name",d.optString("name"))+" · "+d.optString("original_room"));
   EditText name=f.text("Название в HomeAiServer",d.optString("local_alias"));
   name.setHint("Оригинальное имя");
   f.note("Сейчас · "+d.optString("location","—"));
   Spinner room=f.choose("План и помещение",labels.toArray(new String[0]),keys.toArray(new String[0]),"keep");
   f.note("Выбор комнаты разместит устройство на плане. В Яндексе ничего не изменится.");
   f.show("Настройка устройства Яндекса",()->{
    if(!a.admin()||client!=a.api||!token.equals(a.token))return;
    int index=room.getSelectedItemPosition();
    JSONObject body=json("source",d.getString("id"),"alias",str(name),"location",d.optString("local_location"));
    if(index>0)body.put("placement",targets.get(index));
    write("/device-label",body);
   });
  },false);
 }
 void label(JSONObject d){
  if(!ready())return;
  if(d.optString("id").startsWith("yandex:")){cloudLabel(d);return;}
  final Api client=a.api;final String token=a.token;final LinkedHashSet<String> rooms=new LinkedHashSet<>();
  a.request(()->{
   JSONArray plans=arr(client.get("/site-plans",token),"plans");
   for(int i=0;i<plans.length();i++){
    long id=at(plans,i).optLong("id");if(id<=0)continue;
    JSONArray objects=arr(client.get("/site-plans/"+id,token),"objects");
    for(int j=0;j<objects.length();j++){
     JSONObject o=at(objects,j);String kind=o.optString("kind"),name=o.optString("name").trim();
     if(!name.isEmpty()&&("room".equals(kind)||("building".equals(kind)&&!"house".equals(o.optString("id")))))rooms.add(name);
    }
   }
  },()->{
   if(!ready()||a.api!=client||!token.equals(a.token))return;
   Form f=new Form();EditText name=f.text("Название",d.optString("name"));
   ArrayList<String> labels=new ArrayList<>(),values=new ArrayList<>();
   labels.add("Без помещения");values.add("");
   for(String room:rooms){labels.add(room);values.add(room);}
   String current=d.optString("location");
   if(!current.isEmpty()&&!values.contains(current)){values.add(current);labels.add(current+" (текущее)");}
   Spinner room=f.choose("Помещение",labels.toArray(new String[0]),values.toArray(new String[0]),current);
   android.graphics.drawable.GradientDrawable surface=new android.graphics.drawable.GradientDrawable();
   surface.setColor(MainActivity.CARD);surface.setCornerRadius(a.dp(14));surface.setStroke(a.dp(1),MainActivity.GOLD);
   room.setBackground(surface);room.setPadding(a.dp(14),a.dp(8),a.dp(14),a.dp(8));room.setMinimumHeight(a.dp(48));
   room.setPopupBackgroundDrawable(new android.graphics.drawable.ColorDrawable(MainActivity.CARD));
   ArrayAdapter<String> styled=new ArrayAdapter<String>(a,android.R.layout.simple_spinner_item,labels){
    @Override public View getView(int position,View convertView,android.view.ViewGroup parent){TextView v=(TextView)super.getView(position,convertView,parent);v.setTextColor(MainActivity.TEXT);return v;}
    @Override public View getDropDownView(int position,View convertView,android.view.ViewGroup parent){TextView v=(TextView)super.getDropDownView(position,convertView,parent);v.setTextColor(MainActivity.TEXT);v.setBackgroundColor(MainActivity.CARD);v.setMinHeight(a.dp(48));return v;}
   };
   styled.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);room.setAdapter(styled);room.setSelection(Math.max(0,values.indexOf(current)));
   if(rooms.isEmpty())f.note("На плане пока нет помещений.");
   f.show("Настройка устройства",()->write("/device-label",json("source",d.optString("id"),"alias",str(name),"location",choice(room))));
  },false);
 }
 JSONObject prefDraft(){return copy(obj(a.preferences,"prefs"));}
 void savePrefs(JSONObject draft,long revision){a.writeMetadata("/personal-preferences",json("revision",revision,"prefs",draft),()->{if(pendingTariffDialog!=null){pendingTariffDialog.dismiss();pendingTariffDialog=null;}});}
 boolean inGroup(String group,String id){JSONArray gs=arr(obj(a.preferences,"prefs"),"groups");for(int i=0;i<gs.length();i++){JSONObject g=at(gs,i);if(group.equals(g.optString("id"))){JSONArray keys=arr(g,"keys");for(int j=0;j<keys.length();j++)if(id.equals(keys.optString(j)))return true;}}return false;}
 void preferences(){
  if(!ready()||a.preferences==null||!a.preferences.optBoolean("writable"))return;
  JSONObject p=prefDraft();long revision=a.preferences.optLong("revision");Form f=new Form();
  JSONObject tariff=obj(p,"tariff"),dual=obj(tariff,"dual");if(dual.length()==0)dual=obj(tariff,"saved_dual");
  Spinner mode=f.choose("Режим тарифа",new String[]{"Однотарифный","Двухтарифный"},new String[]{"single","dual"},tariff.optString("mode","single"));
  EditText rate=f.num("Один тариф, ₽/кВт·ч (пусто — не задан)",value(tariff,"value",value(tariff,"saved_single","")));
  EditText day=f.num("Дневной тариф, ₽/кВт·ч",value(dual,"day_rate","")),night=f.num("Ночной тариф, ₽/кВт·ч",value(dual,"night_rate",""));
  EditText dayStart=f.text("Начало дневного (ЧЧ:ММ)",value(dual,"day_start","07:00")),nightStart=f.text("Начало ночного (ЧЧ:ММ)",value(dual,"night_start","23:00"));
  f.note("Время по часовому поясу сервера. Укажите разные времена начала. Стоимость — оценка по текущим тарифам.");
  f.show("Настройки тарифов и энергомонитора",()->{if(choice(mode).equals("dual")){
   double d=number(day),n=number(night);String ds=str(dayStart),ns=str(nightStart);
   if(d<0||n<0||d>100000||n>100000||!ds.matches("([01][0-9]|2[0-3]):[0-5][0-9]")||!ns.matches("([01][0-9]|2[0-3]):[0-5][0-9]")||ds.equals(ns))throw new IllegalArgumentException();
   p.put("tariff",json("value",JSONObject.NULL,"currency","RUB","mode","dual","dual",json("day_rate",d,"night_rate",n,"day_start",ds,"night_start",ns),"saved_single",str(rate).isEmpty()?JSONObject.NULL:number(rate),"saved_dual",json("day_rate",d,"night_rate",n,"day_start",ds,"night_start",ns)));
  }else{Object v=str(rate).isEmpty()?JSONObject.NULL:number(rate);if(v instanceof Double&&((Double)v<0||(Double)v>100000))throw new IllegalArgumentException();JSONObject savedDual=json("day_rate",str(day).isEmpty()?0:number(day),"night_rate",str(night).isEmpty()?0:number(night),"day_start",str(dayStart),"night_start",str(nightStart));p.put("tariff",json("value",v,"currency","RUB","mode","single","saved_single",v,"saved_dual",savedDual));}savePrefs(p,revision);});
 }
 void groups(){
  if(!ready()||a.preferences==null)return;JSONArray gs=arr(obj(a.preferences,"prefs"),"groups");String[] labels=new String[gs.length()+1];labels[0]="+ Новая группа";for(int i=0;i<gs.length();i++)labels[i+1]=at(gs,i).optString("name");
  new AlertDialog.Builder(a).setTitle("Группы устройств").setItems(labels,(d,w)->group(w-1)).show();
 }
 void group(int index){
  if(!ready()||a.preferences==null)return;JSONObject p=prefDraft();long rev=a.preferences.optLong("revision");JSONArray gs=arr(p,"groups");JSONObject old=index<0?new JSONObject():at(gs,index);String gid=value(old,"id",UUID.randomUUID().toString());
  Form f=new Form();EditText name=f.text("Название группы",old.optString("name"));ArrayList<String> ids=new ArrayList<>();ArrayList<CheckBox> boxes=new ArrayList<>();
  for(int i=0;i<a.devices.length();i++){JSONObject d=at(a.devices,i);String key=d.optString("id");if(key.startsWith("esphome:")||key.isEmpty())continue;ids.add(key);boxes.add(f.check(d.optString("name"),inGroup(gid,key)));}
  if(index>=0)f.box.addView(a.button("Удалить группу…",()->confirm("Удалить группу?",()->{JSONArray next=new JSONArray();for(int i=0;i<gs.length();i++)if(i!=index)next.put(gs.opt(i));try{p.put("groups",next);savePrefs(p,rev);}catch(Exception ignored){}})));
  f.show("Группа",()->{JSONArray keys=new JSONArray();for(int i=0;i<ids.size();i++)if(boxes.get(i).isChecked())keys.put(ids.get(i));JSONObject g=json("id",gid,"name",str(name),"keys",keys);if(index<0)gs.put(g);else gs.put(index,g);p.put("groups",gs);savePrefs(p,rev);});
 }
 void limits(){
  if(!ready()||a.preferences==null)return;JSONObject p=prefDraft();long rev=a.preferences.optLong("revision");JSONObject limits=copy(obj(p,"limits"));Form f=new Form();ArrayList<String> ids=new ArrayList<>();ArrayList<EditText> fields=new ArrayList<>();
  for(int i=0;i<a.devices.length();i++){JSONObject d=at(a.devices,i);String id=d.optString("id");if(!id.startsWith("wifi:")||!Arrays.asList("metering_breaker","smart_meter","three_phase_meter").contains(d.optString("kind")))continue;id=id.substring(5);ids.add(id);fields.add(f.num(d.optString("name")+" · кВт·ч/месяц",value(limits,id,"")));}
  if(ids.isEmpty()){toast("Нет доступных счётчиков");return;}
  f.show("Лимиты энергии",()->{for(int i=0;i<ids.size();i++){if(str(fields.get(i)).isEmpty())limits.remove(ids.get(i));else{double v=number(fields.get(i));if(v<=0)throw new IllegalArgumentException();limits.put(ids.get(i),v);}}p.put("limits",limits);savePrefs(p,rev);});
 }
 void rules(String title,String type,JSONArray records){
  LinearLayout c=a.card(title);
  boolean writable=a.extra!=null&&a.extra.optBoolean("writable")&&a.automationCatalog!=null;
  if("action-schedules".equals(type))writable=writable&&a.extra.optBoolean("schedule_writable");
  final boolean can=writable;
  if(can)c.addView(a.button("+ Добавить",()->edit(type,null)));
  if(records.length()==0)a.caption(c,"Нет записей");
  for(int i=0;i<records.length();i++){
   JSONObject r=at(records,i);LinearLayout row=a.cardIn(c,r.optString("name","Правило"));
   if(r.has("enabled"))a.caption(row,enabled(r)?"Включено":"Выключено");
   for(String k:new String[]{"daily_time","time","state","status","logic"})if(!r.isNull(k))a.caption(row,r.optString(k));
   if(r.has("physical"))a.caption(row,r.optBoolean("physical")?"Исполнительное расписание · только просмотр":"Симуляция");
   if(!can||r.optBoolean("physical"))continue;
   row.addView(a.button("Редактировать",()->edit(type,r)));
   if(type.equals("alerts")||type.equals("compound-alerts"))row.addView(a.button(enabled(r)?"Отключить":"Включить",()->confirm(enabled(r)?"Отключить правило?":"Включить правило?",()->write("/"+type+"/toggle",json("rule_id",r.optLong("id"),"enabled",!enabled(r))))));
   if(type.equals("scenario-preview"))row.addView(a.button("Проверить сценарий (без команд)",()->testScenario(r)));if(type.equals("scenario-preview")&&obj(a.automationCatalog,"scenarios").optBoolean("queue_supported"))row.addView(a.button("В очередь симуляций",()->queueScenario(r)));
   row.addView(a.button("Удалить…",()->confirm("Удалить правило?",()->write("/"+type+"/remove",json(type.equals("scenario-preview")?"scenario_id":"rule_id",r.optLong("id"))))));
  }
 }
 void ack(){if(ready())write("/alerts/ack",json("event_id",null));}
 void edit(String type,JSONObject r){if(!ready()||a.automationCatalog==null)return;switch(type){case "alerts":alert(r);break;case "compound-alerts":compound(r);break;case "scenario-preview":scenario(r);break;case "action-schedules":schedule(r);break;}}
 final class Condition{
  final Spinner metric,op;final EditText threshold,hyst;final JSONArray metrics;final CheckBox include;
  Condition(Form f,JSONObject r,boolean compound){
   include=compound?f.check("Учитывать условие",true):null;
   metrics=arr(a.automationCatalog,"metrics");ArrayList<String> labels=new ArrayList<>(),values=new ArrayList<>();
   String current=value(r,"source","")+"\n"+value(r,"metric","");
   for(int i=0;i<metrics.length();i++){JSONObject m=at(metrics,i);labels.add(m.optString("name")+" · "+m.optString("label")+" "+m.optString("unit"));values.add(m.optString("source")+"\n"+m.optString("metric"));}
   if(r!=null&&!values.contains(current)){labels.add("Недоступный показатель");values.add(current);}
   metric=f.choose("Показатель",labels.toArray(new String[0]),values.toArray(new String[0]),current);
   op=f.choose("Условие",new String[]{"Больше","Меньше"},new String[]{"gt","lt"},value(r,"op","gt"));
   threshold=f.num("Порог",value(r,"threshold","0"));hyst=compound?f.num("Гистерезис",value(r,"hysteresis","0")):null;
  }
  JSONObject body(){String[] v=choice(metric).split("\n",-1);JSONObject o=json("source",v[0],"metric",v[1],"op",choice(op),"threshold",number(threshold));if(hyst!=null)try{o.put("hysteresis",number(hyst));}catch(Exception e){throw new IllegalArgumentException();}return o;}
 }
 void alert(JSONObject r){
  if(r==null){new AlertDialog.Builder(a).setTitle("Тип уведомления").setItems(new String[]{"По расписанию","По показателю"},(d,w)->alertForm(null,w==0)).show();}else alertForm(r,"daily".equals(r.optString("kind")));
 }
 void alertForm(JSONObject r,boolean daily){Form f=new Form();EditText name=f.text("Название",value(r,"name",""));CheckBox enable=f.check("Включено",r==null||enabled(r));
  EditText time=daily?f.text("Время (ЧЧ:ММ)",value(r,"daily_time","12:00")):null;Condition cond=daily?null:new Condition(f,r,false);EditText hold=daily?null:f.num("Удержание, секунд",value(r,"hold_seconds","0"));
  f.show("Уведомление",()->{JSONObject b=daily?json("daily_time",str(time)):cond.body();b.put("rule_id",id(r,"id"));b.put("name",str(name));b.put("kind",daily?"daily":"threshold");b.put("enabled",enable.isChecked());if(!daily)b.put("hold_seconds",integer(hold));write("/alerts/save",b);});
 }
 void compound(JSONObject r){
  Form f=new Form();EditText name=f.text("Название",value(r,"name",""));Spinner logic=f.choose("Логика",new String[]{"Все условия (И)","Любое условие (ИЛИ)"},new String[]{"and","or"},value(r,"logic","and"));EditText hold=f.num("Удержание, секунд",value(r,"hold_seconds","0"));CheckBox enable=f.check("Включено",r==null||enabled(r));
  ArrayList<Condition> clauses=new ArrayList<>();JSONArray old=arr(r,"conditions");for(int i=0;i<Math.max(1,old.length());i++)clauses.add(new Condition(f,i<old.length()?at(old,i):null,true));
  f.box.addView(a.button("+ Условие",()->{if(clauses.size()<8)clauses.add(new Condition(f,null,true));}));
  f.show("Составное уведомление",()->{JSONArray conditions=new JSONArray();for(Condition c:clauses)if(c.include.isChecked())conditions.put(c.body());write("/compound-alerts/save",json("rule_id",id(r,"id"),"name",str(name),"logic",choice(logic),"hold_seconds",integer(hold),"enabled",enable.isChecked(),"conditions",conditions));});
 }
 void scenario(JSONObject r){
  Form f=new Form();JSONObject cat=obj(a.automationCatalog,"scenarios"),tr=obj(r,"trigger");EditText name=f.text("Название",value(r,"name",""));Spinner source=items(f,"Кнопка",arr(cat,"sources"),"id",tr.optString("source"),false);
  EditText button=f.num("Номер кнопки",value(tr,"button","1"));Spinner event=f.choose("Нажатие",new String[]{"Одиночное","Двойное","Длительное"},new String[]{"click","double_click","long_press"},tr.optString("event","click"));
  JSONArray old=arr(r,"actions");ArrayList<Spinner> targets=new ArrayList<>(),actions=new ArrayList<>();
  for(int i=0;i<Math.max(1,old.length());i++)scenarioAction(f,cat,at(old,i),targets,actions);
  f.box.addView(a.button("+ Действие",()->{if(targets.size()<20)scenarioAction(f,cat,new JSONObject(),targets,actions);}));
  f.note("Сценарий только моделирует действия, без отправки команд.");
  f.show("Сценарий",()->{JSONArray list=new JSONArray();for(int i=0;i<targets.size();i++){String target=choice(targets.get(i));if(!target.isEmpty())list.put(json("target",target,"action",choice(actions.get(i))));}write("/scenario-preview/save",json("scenario_id",id(r,"id"),"name",str(name),"trigger",json("source",choice(source),"button",integer(button),"event",choice(event)),"actions",list));});
 }
 void queueScenario(JSONObject r){
  if(!ready())return;JSONObject tr=obj(r,"trigger");Api api=a.api;String t=a.token;JSONObject[] result=new JSONObject[1];
  JSONObject body=json("scenario_id",r.optLong("id"),"button",tr.optLong("button"),"event",tr.optString("event"),"request_id",UUID.randomUUID().toString());
  a.request(()->result[0]=api.post("/event-queue",t,body),()->new AlertDialog.Builder(a).setTitle("Очередь симуляций").setMessage("Задание #"+result[0].optLong("id")+" · физических команд нет.").setPositiveButton("Закрыть",null).show(),false);
 }
 void scenarioAction(Form f,JSONObject cat,JSONObject r,ArrayList<Spinner> targets,ArrayList<Spinner> actions){targets.add(items(f,"Целевое реле (Нет — удалить действие)",arr(cat,"targets"),"id",r.optString("target"),true));actions.add(f.choose("Действие",new String[]{"Включить","Выключить","Переключить"},new String[]{"on","off","toggle"},r.optString("action","on")));}
 void testScenario(JSONObject r){JSONObject tr=obj(r,"trigger");confirm("Проверить сценарий без управления?",()->{
  Api api=a.api;String t=a.token;JSONObject[] res=new JSONObject[1];JSONObject body=json("scenario_id",r.optLong("id"),"button",tr.optLong("button"),"event",tr.optString("event"));if(obj(a.automationCatalog,"scenarios").optBoolean("request_id_supported")){try{body.put("request_id",UUID.randomUUID().toString());}catch(JSONException ex){return;}}a.request(()->res[0]=api.post("/scenario-preview/test",t,body),()->{new AlertDialog.Builder(a).setTitle("Симуляция").setMessage("Совпадение: "+(res[0].optBoolean("matched")?"да":"нет")+"\nЗапланировано действий: "+arr(res[0],"planned").length()+"\nКоманд отправлено: "+res[0].optInt("commands_sent")).setPositiveButton("Закрыть",null).show();a.load();},false);
 });}
 void schedule(JSONObject r){if(r!=null&&r.optBoolean("physical"))return;Form f=new Form();f.note("Только симуляция. Реальные исполнительные расписания изменяются через веб-панель.");EditText name=f.text("Название",value(r,"name","")),time=f.text("Время (ЧЧ:ММ)",value(r,"time","12:00"));Spinner target=items(f,"Реле",arr(a.automationCatalog,"schedule_targets"),"source",value(r,"target",""),false);CheckBox value=f.check("Включить реле (в симуляции)",r==null||r.optBoolean("value")),enable=f.check("Расписание включено",r==null||enabled(r));f.show("Расписание",()->write("/action-schedules/save",json("id",id(r,"id"),"revision",id(r,"revision"),"name",str(name),"time",str(time),"target",choice(target),"value",value.isChecked(),"enabled",enable.isChecked(),"physical",false)));}
}
