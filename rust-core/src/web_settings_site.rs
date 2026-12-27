//! Shared site plans and geometry validation.
use super::*;
use base64ct::{Base64, Encoding};
use super::personal::prefs_visible;
/* Shared administrator-only site plans. Geometry is metadata, not control authorization. */
#[derive(Clone,Debug,serde::Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
struct SiteObject{id:String,kind:String,name:String,x:f64,y:f64,w:f64,h:f64,angle:f64,fov:f64,range:f64,device:String,#[serde(default)]room:String,#[serde(default,skip_serializing_if="String::is_empty")]image:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct SiteSave{id:Option<i64>,revision:i64,name:String,objects:Vec<SiteObject>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct SiteDelete{id:i64,revision:i64}
fn site_id(s:&str)->bool{!s.is_empty()&&s.len()<=80&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn site_name(s:&str)->bool{!s.trim().is_empty()&&s.trim()==s&&s.chars().count()<=100&&!s.chars().any(char::is_control)}
fn camera_source(s:&str)->bool{s.strip_prefix("camera:").is_some_and(|id|id.len()==36&&id.starts_with("cam_")&&id[4..].bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase()))}
// Only bounded, static WebP data. Never accept external URLs or SVG.
fn plan_image(s:&str)->bool {
    if s.len()>150_000{return false}
    let Ok(b)=Base64::decode_vec(s) else{return false};
    if b.len()<20||b.get(..4)!=Some(b"RIFF")||b.get(8..12)!=Some(b"WEBP")||u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize+8!=b.len(){return false}
    let u24=|x:&[u8]| u32::from_le_bytes([x[0],x[1],x[2],0]);
    let mut pos=12;let mut dims=None;let mut picture=false;
    while pos+8<=b.len(){
        let n=u32::from_le_bytes(b[pos+4..pos+8].try_into().unwrap()) as usize;
        let Some(end)=(pos+8).checked_add(n) else{return false};
        if end>b.len(){return false}
        let d=&b[pos+8..end];
        match &b[pos..pos+4]{
            b"VP8X" if n==10=>{if d[0]&2!=0{return false}dims=Some((1+u24(&d[4..7]),1+u24(&d[7..10])))},
            b"VP8 " if n>=10&&d[3..6]==[0x9d,1,0x2a]=>{if picture{return false}picture=true;let wh=(u16::from_le_bytes([d[6],d[7]]) as u32&0x3fff,u16::from_le_bytes([d[8],d[9]]) as u32&0x3fff);if !valid_image_size(wh){return false}if dims.is_none(){dims=Some(wh)}},
            b"VP8L" if n>=5&&d[0]==0x2f=>{if picture{return false}picture=true;let bits=u32::from_le_bytes(d[1..5].try_into().unwrap());let wh=(1+(bits&0x3fff),1+((bits>>14)&0x3fff));if !valid_image_size(wh){return false}if dims.is_none(){dims=Some(wh)}},
            b"ANIM"|b"ANMF"|b"VP8X"|b"VP8 "|b"VP8L"=>return false,
            _=>{}
        }
        pos=end+(n&1);
    }
    pos==b.len()&&picture&&dims.is_some_and(valid_image_size)
}
fn valid_image_size((w,h):(u32,u32))->bool{(1..=4096).contains(&w)&&(1..=4096).contains(&h)&&w*h<=16_777_216}
fn site_shape(b:&SiteSave)->bool{
    let mut ids=BTreeSet::new();
    let rooms=b.objects.iter().filter(|o|o.kind=="room").map(|o|o.id.as_str()).collect::<BTreeSet<_>>();
    b.revision>=0&&b.id.is_none_or(|v|v>0)&&site_name(&b.name)&&b.objects.len()<=300&&b.objects.iter().filter(|o|o.kind=="image").count()<=1&&b.objects.iter().all(|o|{
        site_id(&o.id)&&ids.insert(&o.id)&&site_name(&o.name)&&matches!(o.kind.as_str(),"building"|"room"|"wall"|"door"|"window"|"furniture"|"device"|"camera"|"image")&&
        (if o.kind=="image"{o.device.is_empty()&&o.room.is_empty()&&plan_image(&o.image)}else{o.image.is_empty()})&&
        (-4000. ..=4000.).contains(&o.x)&&(-4000. ..=4000.).contains(&o.y)&&(20. ..=1000.).contains(&o.w)&&(20. ..=1000.).contains(&o.h)&&
        (0. ..=359.).contains(&o.angle)&&(10. ..=180.).contains(&o.fov)&&(20. ..=600.).contains(&o.range)&&
        (o.device.is_empty()||matches!(o.kind.as_str(),"device"|"camera")&&(if camera_source(&o.device){o.kind=="camera"}else{mobile::source_valid(&o.device)||crate::esphome_store::source_valid(&o.device)}))&&
        (o.room.is_empty()||matches!(o.kind.as_str(),"device"|"camera")&&rooms.contains(o.room.as_str()))
    })
}
fn site_exists(c:&Connection)->Result<bool>{
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='obsidian_site_plans')",[],|r|r.get(0))?)
}
fn site_row(c:&Connection,id:i64)->Result<Option<(String,String,i64)>>{
    if !site_exists(c)?{return Ok(None)}
    Ok(c.query_row("SELECT name,objects_json,revision FROM obsidian_site_plans WHERE id=?1",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?)
}
fn site_store(c:&Connection,b:&SiteSave)->std::result::Result<Value,ApiError>{
    if !site_shape(b){return Err(bad())}
    let raw=serde_json::to_string(&b.objects).map_err(internal)?;
    if raw.len()>240000{return Err(bad())}
    c.execute_batch("CREATE TABLE IF NOT EXISTS obsidian_site_plans(id INTEGER PRIMARY KEY AUTOINCREMENT,name TEXT NOT NULL UNIQUE,objects_json TEXT NOT NULL,revision INTEGER NOT NULL CHECK(revision>0))").map_err(internal)?;
    if let Some(id)=b.id{
        let Some((name,old,rev))=site_row(c,id).map_err(internal)? else{return Err(conflict())};
        if rev!=b.revision{return Err(conflict())}
        if name==b.name&&old==raw{return Ok(json!({"id":id,"revision":rev}))}
        let next=rev.checked_add(1).ok_or_else(bad)?;
        if c.query_row("SELECT EXISTS(SELECT 1 FROM obsidian_site_plans WHERE name=?1 AND id<>?2)",params![b.name,id],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        if c.execute("UPDATE obsidian_site_plans SET name=?2,objects_json=?3,revision=?4 WHERE id=?1 AND revision=?5",params![id,b.name,raw,next,rev]).map_err(internal)?!=1{return Err(conflict())}
        Ok(json!({"id":id,"revision":next}))
    }else{
        if b.revision!=0||c.query_row("SELECT count(*) FROM obsidian_site_plans",[],|r|r.get::<_,i64>(0)).map_err(internal)?>=12||c.query_row("SELECT EXISTS(SELECT 1 FROM obsidian_site_plans WHERE name=?1)",[&b.name],|r|r.get::<_,bool>(0)).map_err(internal)?{return Err(bad())}
        c.execute("INSERT INTO obsidian_site_plans(name,objects_json,revision) VALUES(?1,?2,1)",params![b.name,raw]).map_err(internal)?;
        Ok(json!({"id":c.last_insert_rowid(),"revision":1}))
    }
}
pub(in crate::http) fn mobile_plans(c:&Connection,u:&PublicAccount)->ApiResult{
    is_admin(u)?;
    let mut plans=vec![];
    if site_exists(c).map_err(internal)?{
        let mut q=c.prepare("SELECT id,name,revision FROM obsidian_site_plans ORDER BY id").map_err(internal)?;
        plans=q.query_map([],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"name":r.get::<_,String>(1)?,"revision":r.get::<_,i64>(2)?}))).map_err(internal)?.collect::<rusqlite::Result<Vec<_>>>().map_err(internal)?;
    }
    Ok(Json(json!({"plans":plans,"writable":false,"marker_move":true})))
}
pub(in crate::http) fn mobile_plan(app:&App,c:&Connection,u:&PublicAccount,id:i64)->ApiResult{
    is_admin(u)?;
    let Some((name,raw,revision))=site_row(c,id).map_err(internal)? else{return Err(ApiError(StatusCode::NOT_FOUND,"План не найден"))};
    let mut objects:Vec<SiteObject>=serde_json::from_str(&raw).map_err(internal)?;
    let(mut sources,_)=prefs_visible(app,c,u)?;
    sources.extend(crate::esphome_store::sources(c).map_err(internal)?);
    if app.production{sources.extend(super::super::cameras::plan_sources(c).map_err(internal)?);}
    for o in &mut objects{if !o.device.is_empty()&&!sources.contains(&o.device){o.device.clear()}}
    Ok(Json(json!({"id":id,"name":name,"revision":revision,"objects":objects})))
}
pub(super) async fn site_readings(State(app):State<Shared>,h:HeaderMap)->ApiResult {
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        is_admin(&u)?;
        let policy=Policy::load(&tx,&u.username).map_err(internal)?;
        let (mut devices,_)=mobile::plan_devices(app,&tx,&policy,&u,false)?;
        // No relay state, command permissions or account data on the map endpoint.
        for d in &mut devices {
            if let Some(fields)=d.as_object_mut() {
                fields.retain(|key,_|matches!(key.as_str(),"id"|"kind"|"transport"|"online"|"fresh"|"metrics"));
            }
        }
        tx.commit().map_err(internal)?;
        Ok(Json(json!({"devices":devices})))
    }).await
}
pub(super) async fn site_list(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let Json(mut data)=mobile_plans(&tx,&u)?;
        data["writable"]=json!(app.admin_write&&app.writes_allowed());
        tx.commit().map_err(internal)?;Ok(Json(data))
    }).await
}
pub(super) async fn site_get(State(app):State<Shared>,h:HeaderMap,axum::extract::Path(id):axum::extract::Path<i64>)->ApiResult{
    work(app,move|app,db|{
        let tx=db.connection().unchecked_transaction().map_err(internal)?;
        let u=account(app,&tx,&h)?;
        let result=mobile_plan(app,&tx,&u,id)?;
        tx.commit().map_err(internal)?;Ok(result)
    }).await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct SiteMove {
    id: i64,
    revision: i64,
    marker: String,
    x: f64,
    y: f64,
}

// Called under the same immediate transaction as a full plan save.
// Never reconstruct a plan from the filtered mobile response.
pub(in crate::http) fn site_move(app:&App,c:&Connection,u:&PublicAccount,b:SiteMove)->ApiResult {
    is_admin(u)?;
    let (name,raw,revision)=site_row(c,b.id).map_err(internal)?.ok_or_else(conflict)?;
    if revision!=b.revision {return Err(conflict())}
    let mut objects:Vec<SiteObject>=serde_json::from_str(&raw).map_err(internal)?;
    // Same inverse rotation and last matching room as Web siteRoomAt.
    let room=objects.iter().rev().find(|r| {
        if r.kind!="room" {return false}
        let (sin,cos)=(-r.angle).to_radians().sin_cos();
        let (dx,dy)=(b.x-r.x,b.y-r.y);
        let (x,y)=(dx*cos-dy*sin,dx*sin+dy*cos);
        x>=-1e-8 && y>=-1e-8 && x<=r.w+1e-8 && y<=r.h+1e-8
    }).map(|r|r.id.clone()).unwrap_or_default();
    let marker=objects.iter_mut().find(|o|o.id==b.marker && matches!(o.kind.as_str(),"device"|"camera")).ok_or_else(bad)?;
    let (mut sources,_)=prefs_visible(app,c,u)?;
    sources.extend(crate::esphome_store::sources(c).map_err(internal)?);
    if app.production {sources.extend(super::super::cameras::plan_sources(c).map_err(internal)?);}
    if !sources.contains(&marker.device) {return Err(denied())}
    marker.room=room;
    marker.x=b.x;
    marker.y=b.y;
    Ok(Json(site_store(c,&SiteSave{id:Some(b.id),name,revision,objects})?))
}

pub(in crate::http) fn site_write(app:&App,c:&Connection,u:&PublicAccount,mut b:SiteSave)->ApiResult{
        is_admin(u)?;
        if !site_shape(&b){return Err(bad())}
        let(mut sources,_)=prefs_visible(app,c,u)?;
        sources.extend(crate::esphome_store::sources(c).map_err(internal)?);
    if app.production{sources.extend(super::super::cameras::plan_sources(c).map_err(internal)?);}
        if b.objects.iter().any(|o|!o.device.is_empty()&&!sources.contains(&o.device)){return Err(denied())}
        // Reads redact unavailable sources. A round trip must not detach them.
        if let Some(id)=b.id {
            let (_,raw,revision)=site_row(c,id).map_err(internal)?.ok_or_else(conflict)?;
            if revision!=b.revision {return Err(conflict())}
            let old:Vec<SiteObject>=serde_json::from_str(&raw).map_err(internal)?;
            for prior in old.iter().filter(|o|!o.device.is_empty() && !sources.contains(&o.device)) {
                let marker=b.objects.iter_mut().find(|o|o.id==prior.id && o.kind==prior.kind).ok_or_else(conflict)?;
                if !marker.device.is_empty() {return Err(conflict())}
                marker.device.clone_from(&prior.device);
            }
        }
        Ok(Json(site_store(c,&b)?))
}
pub(in crate::http) fn site_delete(c:&Connection,b:SiteDelete)->ApiResult{
        if !site_exists(c).map_err(internal)?||c.execute("DELETE FROM obsidian_site_plans WHERE id=?1 AND revision=?2",params![b.id,b.revision]).map_err(internal)?!=1{return Err(conflict())}
        Ok(Json(json!({"ok":true})))
}
pub(super) async fn site_save(State(app):State<Shared>,h:HeaderMap,Json(b):Json<SiteSave>)->ApiResult{
    mutate(app,h,true,move|app,c,u|site_write(app,c,u,b)).await
}
pub(super) async fn site_remove(State(app):State<Shared>,h:HeaderMap,Json(b):Json<SiteDelete>)->ApiResult{
    mutate(app,h,true,move|_,c,_|site_delete(c,b)).await
}


#[cfg(test)]mod tests{
    use super::*;
    #[test]
    fn site_plan_ignored_update_is_not_success() {
        let c=Connection::open_in_memory().unwrap();
        let mut b=SiteSave{id:None,revision:0,name:"House".into(),objects:vec![]};
        let saved=site_store(&c,&b).ok().unwrap();
        let id=saved["id"].as_i64().unwrap();
        c.execute_batch("CREATE TRIGGER ignore_write BEFORE UPDATE ON obsidian_site_plans BEGIN SELECT RAISE(IGNORE); END;").unwrap();
        b.id=Some(id);
        b.revision=1;
        b.name="Other".into();
        assert!(matches!(site_store(&c,&b),Err(ApiError(StatusCode::CONFLICT,_))));
        assert_eq!(site_row(&c,id).unwrap().unwrap(),("House".into(),"[]".into(),1));
    }
    #[test]fn site_static_webp_background_validation(){
        let sample="UklGRjIAAABXRUJQVlA4ICYAAADQAgCdASogABgAPm00lkekIyIhKAgAgA2JaQAAPaOgAP77IYAAAA==";
        assert!(plan_image(sample));assert!(!plan_image("https://example.com/a.webp"));assert!(!plan_image("PHN2Zz4="));
        let mut b=SiteSave{id:None,revision:0,name:"Test".into(),objects:vec![SiteObject{id:"img".into(),kind:"image".into(),name:"Background".into(),x:0.,y:0.,w:800.,h:600.,angle:0.,fov:90.,range:100.,device:String::new(),room:String::new(),image:sample.into()}]};
        assert!(site_shape(&b));let c=Connection::open_in_memory().unwrap();let r=site_store(&c,&b).ok().unwrap();let id=r["id"].as_i64().unwrap();
        let (_,raw,_)=site_row(&c,id).unwrap().unwrap();let objects:Vec<SiteObject>=serde_json::from_str(&raw).unwrap();assert_eq!(objects[0].image,sample);
        b.objects.push(b.objects[0].clone());assert!(!site_shape(&b));b.objects.pop();b.objects[0].kind="wall".into();assert!(!site_shape(&b));
    }
    #[test]fn site_plan_bounds_rooms_revisions_and_isolation(){
        let c=Connection::open_in_memory().unwrap();
        assert!(!site_exists(&c).unwrap());
        let mut b=SiteSave{id:None,revision:0,name:"Первый этаж".into(),objects:vec![]};
        let o=SiteObject{id:"r".into(),kind:"room".into(),name:"Кухня".into(),x:10.,y:20.,w:100.,h:100.,angle:0.,fov:90.,range:100.,device:String::new(),room:String::new(),image:String::new()};
        let mut d=o.clone();d.id="d".into();d.kind="device".into();d.room="r".into();d.device="wifi:lamp".into();
        let mut camera=d.clone();camera.kind="camera".into();camera.device="camera:cam_0123456789abcdef0123456789abcdef".into();b.objects=vec![o.clone(),camera.clone()];assert!(site_shape(&b));camera.kind="device".into();b.objects=vec![o.clone(),camera];assert!(!site_shape(&b));
        for kind in ["wall","door","window","furniture"] {
            let mut geometry=o.clone();geometry.kind=kind.into();geometry.angle=90.;b.objects=vec![geometry.clone()];assert!(site_shape(&b));
            geometry.device="wifi:lamp".into();b.objects=vec![geometry];assert!(!site_shape(&b));
        }
        b.objects=vec![o.clone(),d.clone()];assert!(site_shape(&b));
        let saved=site_store(&c,&b).ok().unwrap();let id=saved["id"].as_i64().unwrap();assert_eq!(saved["revision"],1);
        b.id=Some(id);b.revision=1;b.name="Дом".into();assert_eq!(site_store(&c,&b).ok().unwrap()["revision"],2);
        assert!(site_store(&c,&b).is_err());b.revision=2;
        b.objects.remove(0);assert!(!site_shape(&b));b.objects[0].room.clear();assert!(site_shape(&b));
        b.objects[0].x=f64::NAN;assert!(!site_shape(&b));b.objects[0].x=0.;
        b.objects.push(d);assert!(!site_shape(&b));
        assert_eq!(site_row(&c,id).unwrap().unwrap().0,"Дом");
        assert!(site_row(&c,id+1).unwrap().is_none());
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct Placement{plan:i64,revision:i64,room:String}

// The caller owns an immediate transaction covering the label and all affected plans.
// Only markers created by this editor can be removed or moved across plans.
pub(in crate::http) fn place_cloud(c:&Connection,source:&str,name:&str,target:Option<&Placement>)->Result<Option<String>>{
    let detach=target.is_some_and(|t|t.plan==0&&t.revision==0&&t.room.is_empty());
    if !site_exists(c)?{
        if target.is_some()&&!detach{anyhow::bail!("plan missing")}
        return Ok(detach.then(String::new))
    }
    let marker=format!("yd-{}",hex::encode(ring::digest::digest(&ring::digest::SHA256,source.as_bytes())));
    let mut q=c.prepare("SELECT id,name,revision,objects_json FROM obsidian_site_plans ORDER BY id")?;
    let rows=q.query_map([],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let title:String=name.trim().chars().filter(|ch|!ch.is_control()).take(100).collect();
    let title=if title.is_empty(){"Яндекс".to_string()}else{title};
    let mut changes=vec![];
    let mut location=detach.then(String::new);
    for (id,plan,revision,raw) in rows{
        let mut objects:Vec<SiteObject>=serde_json::from_str(&raw)?;
        let old=objects.clone();
        let managed=|o:&SiteObject|o.kind=="device"&&o.device==source&&o.id==marker;
        if let Some(t)=target{
            if t.plan==id{
                if revision!=t.revision{anyhow::bail!("plan changed")}
                let r=objects.iter().find(|o|o.kind=="room"&&o.id==t.room).cloned().ok_or_else(||anyhow::anyhow!("room missing"))?;
                location=Some(r.name.clone());
                if objects.iter().any(|o|o.device==source&&!managed(o)){anyhow::bail!("manual marker already exists")}
                if !objects.iter().any(|o|managed(o)&&o.room==r.id){
                    objects.retain(|o|!managed(o));
                    let angle=r.angle.to_radians();
                    let mut point=None;
                    for i in 0..32{
                        let dx=r.w*(0.2+0.2*((i%4) as f64));
                        let dy=r.h*(0.24+0.1*((i/4%8) as f64));
                        let x=r.x+dx*angle.cos()-dy*angle.sin();
                        let y=r.y+dx*angle.sin()+dy*angle.cos();
                        if !objects.iter().any(|o|matches!(o.kind.as_str(),"device"|"camera")&&(o.x-x).abs()<135.&&(o.y-y).abs()<36.){point=Some((x,y));break}
                    }
                    let (x,y)=point.ok_or_else(||anyhow::anyhow!("no free marker position"))?;
                    objects.push(SiteObject{id:marker.clone(),kind:"device".into(),name:title.clone(),x,y,w:100.,h:50.,angle:0.,fov:90.,range:100.,device:source.into(),room:r.id,image:String::new()});
                }
            }else{objects.retain(|o|!managed(o));}
        }
        for o in objects.iter_mut().filter(|o|managed(o)){o.name=title.clone();}
        if old!=objects{changes.push(SiteSave{id:Some(id),revision,name:plan,objects});}
    }
    if target.is_some()&&location.is_none(){anyhow::bail!("plan missing")}
    for change in changes{site_store(c,&change).map_err(|_|anyhow::anyhow!("plan update failed"))?;}
    Ok(location)
}
