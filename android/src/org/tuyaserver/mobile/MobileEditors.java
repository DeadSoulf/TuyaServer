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
 final class Form{
  final LinearLayout box=a.vertical();
  final ScrollView scroll=new ScrollView(a);
  Form(){box.setPadding(a.dp(16),a.dp(8),a.dp(16),a.dp(16));scroll.addView(box);}
  void note(String s){a.caption(box,s);}
  EditText field(String title,String value,int type){note(title);EditText e=new EditText(a);e.setTextColor(MainActivity.TEXT);e.setSingleLine(true);e.setInputType(type);e.setText(value);box.addView(e);return e;}
  EditText text(String title,String value){return field(title,value,InputType.TYPE_CLASS_TEXT);}
  EditText num(String title,String value){return field(title,value,InputType.TYPE_CLASS_NUMBER|InputType.TYPE_NUMBER_FLAG_DECIMAL|InputType.TYPE_NUMBER_FLAG_SIGNED);}
  CheckBox check(String title,boolean checked){CheckBox b=new CheckBox(a);b.setText(title);b.setTextColor(MainActivity.TEXT);b.setChecked(checked);box.addView(b);return b;}
  Spinner choose(String title,String[] labels,String[] values,String current){note(title);Spinner p=new Spinner(a);ArrayAdapter<String> adapter=new ArrayAdapter<>(a,android.R.layout.simple_spinner_item,labels);adapter.setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item);p.setAdapter(adapter);p.setTag(values);for(int i=0;i<values.length;i++)if(values[i].equals(current))p.setSelection(i);box.addView(p);return p;}
  void show(String title,Save save){AlertDialog d=new AlertDialog.Builder(a).setTitle(title).setView(scroll).setNegativeButton("Отмена",null).setPositiveButton("Сохранить",null).create();d.setOnShowListener(v->d.getButton(DialogInterface.BUTTON_POSITIVE).setOnClickListener(w->{if(!ready()){toast("Дождитесь окончания запроса");return;}try{save.run();d.dismiss();}catch(Exception ex){toast("Проверьте заполнение полей");}}));d.show();}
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
 void label(JSONObject d){
  if(!ready())return;Form f=new Form();EditText name=f.text("Название",d.optString("name")),room=f.text("Помещение",d.optString("location"));
  f.show("Настройка устройства",()->write("/device-label",json("source",d.optString("id"),"alias",str(name),"location",str(room))));
 }
 JSONObject prefDraft(){return copy(obj(a.preferences,"prefs"));}
 void savePrefs(JSONObject draft,long revision){write("/personal-preferences",json("revision",revision,"prefs",draft));}
 boolean inGroup(String group,String id){JSONArray gs=arr(obj(a.preferences,"prefs"),"groups");for(int i=0;i<gs.length();i++){JSONObject g=at(gs,i);if(group.equals(g.optString("id"))){JSONArray keys=arr(g,"keys");for(int j=0;j<keys.length();j++)if(id.equals(keys.optString(j)))return true;}}return false;}
 void preferences(){
  if(!ready()||a.preferences==null||!a.preferences.optBoolean("writable"))return;
  JSONObject p=prefDraft();long revision=a.preferences.optLong("revision");Form f=new Form();
  JSONObject tariff=obj(p,"tariff"),dual=obj(tariff,"dual");
  Spinner mode=f.choose("Режим тарифа",new String[]{"Однотарифный","Двухтарифный"},new String[]{"single","dual"},tariff.optString("mode","single"));
  EditText rate=f.num("Один тариф, ₽/кВт·ч (пусто — не задан)",value(tariff,"value",""));
  EditText day=f.num("Дневной тариф, ₽/кВт·ч",value(dual,"day_rate","")),night=f.num("Ночной тариф, ₽/кВт·ч",value(dual,"night_rate",""));
  EditText dayStart=f.text("Начало дневного (ЧЧ:ММ)",value(dual,"day_start","07:00")),nightStart=f.text("Начало ночного (ЧЧ:ММ)",value(dual,"night_start","23:00"));
  f.note("Время по часовому поясу сервера. Укажите разные времена начала. Стоимость — оценка по текущим тарифам.");
  String[] names={"Энергия и состояние","Избранные устройства","Комнаты","Климат и интеграции"},ids={"obsOverviewMain","favoriteHome","overviewRoomsSection","obsOverviewExtra"};CheckBox[] boxes=new CheckBox[4];
  f.note("Виджеты обзора");for(int i=0;i<4;i++)boxes[i]=f.check(names[i],a.widget(ids[i]));
  f.show("Личные настройки",()->{if(choice(mode).equals("dual")){
   double d=number(day),n=number(night);String ds=str(dayStart),ns=str(nightStart);
   if(d<0||n<0||d>100000||n>100000||!ds.matches("([01][0-9]|2[0-3]):[0-5][0-9]")||!ns.matches("([01][0-9]|2[0-3]):[0-5][0-9]")||ds.equals(ns))throw new IllegalArgumentException();
   p.put("tariff",json("value",JSONObject.NULL,"currency","RUB","mode","dual","dual",json("day_rate",d,"night_rate",n,"day_start",ds,"night_start",ns)));
  }else{Object v=str(rate).isEmpty()?JSONObject.NULL:number(rate);if(v instanceof Double&&((Double)v<0||(Double)v>100000))throw new IllegalArgumentException();p.put("tariff",json("value",v,"currency","RUB","mode","single"));}JSONArray hidden=new JSONArray();for(int i=0;i<4;i++)if(!boxes[i].isChecked())hidden.put(ids[i]);p.put("widgets",hidden);savePrefs(p,revision);});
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
 JSONObject planBody(JSONObject plan,JSONArray objects,String name){return json("id",id(plan,"id"),"revision",plan==null?0:plan.optLong("revision"),"name",name,"objects",objects);}
 void savePlan(JSONObject body){a.writeMetadata("/site-plans/save",body,()->{a.mapData=null;a.planId=body.isNull("id")?0:body.optLong("id");});}
 void plan(JSONObject plan){if(!ready())return;Form f=new Form();EditText name=f.text("Название",value(plan,"name",""));f.show(plan==null?"Новый план":"Название плана",()->savePlan(planBody(plan,arr(plan,"objects"),str(name))));}
 void removePlan(JSONObject p){if(p==null)return;confirm("Удалить план «"+p.optString("name")+"»?",()->a.writeMetadata("/site-plans/remove",json("id",p.optLong("id"),"revision",p.optLong("revision")),()->{a.mapData=null;a.planId=0;}));}
 void graphicPlan(JSONObject plan){
  if(!ready()||!a.admin()||a.tab!=MainActivity.MAP_EDIT||plan==null||a.extra==null||!a.extra.optBoolean("writable"))return;
  final JSONArray draft;try{draft=new JSONArray(arr(plan,"objects").toString());}catch(JSONException e){toast("Некорректный план");return;}
  Form form=new Form();form.note("Перетаскивайте объекты, тяните золотой угол для изменения размера, двумя пальцами масштабируйте план. Изменения сохраняются только по кнопке.");
  MapCanvas view=new MapCanvas(a,draft,a.mapSources(),d->{});view.editing=true;
  form.box.addView(view,new LinearLayout.LayoutParams(-1,a.dp(420)));
  TextView selected=a.text("Объект не выбран",14,MainActivity.MUTED);form.box.addView(selected);
  EditText name=form.text("Название выбранного объекта","");
  view.onSelection=()->{JSONObject o=view.selectedObject();selected.setText(o==null?"Объект не выбран":o.optString("name"));name.setText(o==null?"":o.optString("name"));};
  final ArrayDeque<String> undo=new ArrayDeque<>(),redo=new ArrayDeque<>();final String[] last={draft.toString()};
  view.onChanged=()->{String next=draft.toString();if(!last[0].equals(next)){undo.push(last[0]);if(undo.size()>50)undo.removeLast();redo.clear();last[0]=next;}};
  form.box.addView(a.button("Отменить изменение",()->restoreGraphic(view,undo,redo,last)));
  form.box.addView(a.button("Повторить изменение",()->restoreGraphic(view,redo,undo,last)));
  form.box.addView(a.button("Применить название",()->{JSONObject o=view.selectedObject();String n=str(name);if(o==null||n.isEmpty()||n.length()>100)return;try{o.put("name",n);view.choose(view.selected);view.onChanged.run();}catch(JSONException ignored){}}));
  CheckBox snap=form.check("Привязка к сетке",true);snap.setOnCheckedChangeListener((b,v)->view.snap=v);
  form.box.addView(a.button("Вписать план",()->view.fit()));
  String[] kinds={"building","room","wall","door","window","furniture"},labels={"Строение","Комната","Стена","Дверь","Окно","Мебель"};
  form.box.addView(a.button("+ Строительный объект",()->new AlertDialog.Builder(a).setTitle("Добавить объект").setItems(labels,(d,i)->addGraphic(view,kinds[i],labels[i],"")).show()));
  form.box.addView(a.button("+ Датчик / устройство / камера",()->{
   JSONArray sources=a.mapSources();ArrayList<String> names=new ArrayList<>(),ids=new ArrayList<>();
   for(int i=0;i<sources.length();i++){JSONObject row=sources.optJSONObject(i);if(row!=null&&!row.optString("id").isEmpty()){ids.add(row.optString("id"));names.add(row.optString("name",row.optString("id")));}}
   if(ids.isEmpty()){toast("Нет доступных устройств");return;}
   new AlertDialog.Builder(a).setTitle("Устройства реестра").setItems(names.toArray(new String[0]),(d,i)->addGraphic(view,ids.get(i).startsWith("camera:")?"camera":"device",names.get(i),ids.get(i))).show();
  }));
  form.box.addView(a.button("Повернуть на 90°",()->{JSONObject o=view.selectedObject();if(o==null)return;view.put(o,"angle",(o.optDouble("angle",0)+90)%360);view.invalidate();view.onChanged.run();}));
  form.box.addView(a.button("Копировать выбранный объект",()->{JSONObject o=view.selectedObject();if(o==null||draft.length()>=300)return;JSONObject n=copy(o);try{n.put("id",UUID.randomUUID().toString());n.put("x",Math.min(4000,o.optDouble("x")+20));n.put("y",Math.min(4000,o.optDouble("y")+20));draft.put(n);view.choose(draft.length()-1);view.onChanged.run();}catch(JSONException ignored){}}));
  form.box.addView(a.button("Удалить выбранный объект",()->{JSONObject o=view.selectedObject();if(o==null)return;String id=o.optString("id");draft.remove(view.selected);for(int i=0;i<draft.length();i++){JSONObject r=draft.optJSONObject(i);if(r!=null&&id.equals(r.optString("room")))try{r.put("room","");}catch(JSONException ignored){}}view.choose(-1);view.onChanged.run();}));
  final int generation=a.generation;
  form.show("Графический редактор",()->{
   if(a.generation!=generation||a.tab!=MainActivity.MAP_EDIT||!a.admin())throw new IllegalArgumentException();
   for(int i=0;i<draft.length();i++){JSONObject o=draft.optJSONObject(i);if(o==null||o.optString("device").isEmpty())continue;boolean changed=true;JSONArray original=arr(plan,"objects");for(int k=0;k<original.length();k++){JSONObject before=original.optJSONObject(k);if(before!=null&&before.optString("id").equals(o.optString("id"))){changed=before.optDouble("x")!=o.optDouble("x")||before.optDouble("y")!=o.optDouble("y");break;}}if(!changed)continue;String room="";for(int j=0;j<draft.length();j++){JSONObject r=draft.optJSONObject(j);if(r==null||!"room".equals(r.optString("kind")))continue;float[] p=view.local(r,view.f(o,"x"),view.f(o,"y"));if(p[0]>=0&&p[1]>=0&&p[0]<=view.f(r,"w")&&p[1]<=view.f(r,"h"))room=r.optString("id");}o.put("room",room);}
   savePlan(planBody(plan,draft,plan.optString("name")));
  });
 }
 void restoreGraphic(MapCanvas view,ArrayDeque<String> from,ArrayDeque<String> to,String[] last){
  if(from.isEmpty())return;try{JSONArray restored=new JSONArray(from.peek());to.push(view.objects.toString());from.pop();while(view.objects.length()>0)view.objects.remove(view.objects.length()-1);for(int i=0;i<restored.length();i++)view.objects.put(restored.opt(i));last[0]=view.objects.toString();view.choose(-1);}catch(JSONException ignored){}
 }
 void addGraphic(MapCanvas view,String kind,String name,String source){
  if(view.objects.length()>=300){toast("Достигнут предел 300 объектов");return;}
  boolean line=Arrays.asList("wall","door","window").contains(kind);
  float x=view.bounded((view.getWidth()/2f-view.ox)/view.scale,-4000,4000),y=view.bounded((view.getHeight()/2f-view.oy)/view.scale,-4000,4000);
  view.objects.put(json("id",UUID.randomUUID().toString(),"kind",kind,"name",name,"x",x,"y",y,"w",line?100:120,"h",line?20:80,"angle",0,"fov",90,"range",100,"device",source,"room",""));
  view.choose(view.objects.length()-1);view.onChanged.run();
 }
 void mapObject(JSONObject plan,int index){
  if(!ready()||plan==null)return;JSONArray objects=arr(plan,"objects");JSONObject o=index<0?new JSONObject():at(objects,index);Form f=new Form();
  Spinner kind=f.choose("Тип объекта",new String[]{"Строение","Комната","Стена","Дверь","Окно","Мебель","Устройство","Камера"},new String[]{"building","room","wall","door","window","furniture","device","camera"},o.optString("kind","building"));
  EditText name=f.text("Название",o.optString("name")),x=f.num("Координата X",value(o,"x","0")),y=f.num("Координата Y",value(o,"y","0")),w=f.num("Ширина",value(o,"w","100")),h=f.num("Высота",value(o,"h","80")),angle=f.num("Направление камеры, °",value(o,"angle","0")),fov=f.num("Угол обзора, °",value(o,"fov","90")),range=f.num("Дальность",value(o,"range","100"));
  Spinner device=items(f,"Привязать устройство / камеру",a.mapSources(),"id",o.optString("device"),true);
  JSONArray rooms=new JSONArray();for(int i=0;i<objects.length();i++){JSONObject r=at(objects,i);if("room".equals(r.optString("kind"))&&i!=index)rooms.put(r);}
  Spinner room=items(f,"Помещение",rooms,"id",o.optString("room"),true);
  if(index>=0)f.box.addView(a.button("Удалить объект…",()->confirm("Удалить объект?",()->{
   JSONArray next=new JSONArray();for(int i=0;i<objects.length();i++)if(i!=index){JSONObject q=copy(at(objects,i));if(q.optString("room").equals(o.optString("id")))try{q.put("room","");}catch(Exception ignored){}next.put(q);}savePlan(planBody(plan,next,plan.optString("name")));
  })));
  f.show(index<0?"Добавить объект":"Редактировать объект",()->{
   String k=choice(kind);boolean attach="camera".equals(k)||"device".equals(k);if(attach&&choice(device).startsWith("camera:")&&!"camera".equals(k))throw new IllegalArgumentException();
   JSONObject q=json("id",value(o,"id",UUID.randomUUID().toString()),"kind",k,"name",str(name),"x",number(x),"y",number(y),"w",number(w),"h",number(h),"angle",number(angle),"fov",number(fov),"range",number(range),"device",attach?choice(device):"","room",attach?choice(room):"");
   JSONArray next=new JSONArray();for(int i=0;i<objects.length();i++){JSONObject r=copy(i==index?q:at(objects,i));if(index>=0&&!"room".equals(k)&&r.optString("room").equals(o.optString("id")))r.put("room","");next.put(r);}if(index<0)next.put(q);
   savePlan(planBody(plan,next,plan.optString("name")));
  });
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
