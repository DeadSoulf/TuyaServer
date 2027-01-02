//! Read-only release discovery. No credentials, executable downloads or service changes.
use super::*;
use std::{io::Read,sync::Mutex,time::{Duration,Instant}};
const REPO:&str="https://api.github.com/repositories/1475212160/releases?per_page=100";
type Checked=std::result::Result<Value,&'static str>;
static CACHE:Mutex<Option<(Instant,Checked)>>=Mutex::new(None);
#[derive(Deserialize)]
struct Release { tag_name:String, draft:bool, prerelease:bool, assets:Vec<Asset>, #[serde(default)] body:Option<String> }
#[derive(Deserialize)]
struct Asset { name:String, state:String, size:u64 }
fn describe(rows:&[Release],current:&str,arch:&str)->Checked{
    let installed=crate::maintenance::version(current).ok_or("Некорректная установленная версия")?;
    let mut valid=rows.iter().filter(|r|!r.draft&&!r.prerelease).filter_map(|r|{
        let tag=r.tag_name.strip_prefix('v')?;
        let v=crate::maintenance::version(tag)?;if v[3]!=u32::MAX{return None}
        Some((v,r,tag))
    }).collect::<Vec<_>>();
    valid.sort_unstable_by_key(|x|std::cmp::Reverse(x.0));
    let Some((version,release,tag))=valid.first().copied()else{
        return Ok(json!({"status":"no_releases","installed_version":current,"latest_version":null,"newer":false,"package_available":false,"install_available":false,"architecture":arch}))
    };
    let package=format!("tuyaserver-linux-{arch}.tar.gz");
    let has=|name:&str,limit:u64|release.assets.iter().any(|a|a.name==name&&a.state=="uploaded"&&a.size>0&&a.size<=limit);
    let available=matches!(arch,"x86_64"|"aarch64")&&has(&package,128*1024*1024)&&has(&format!("{package}.manifest.sig"),64)&&has(&format!("{package}.manifest.json"),4096);
    let notes=release.body.as_deref().unwrap_or("").chars().filter(|c|!c.is_control()||*c=='\n').take(4000).collect::<String>();
    let size=release.assets.iter().find(|a|a.name==package&&a.state=="uploaded").map(|a|a.size);
    Ok(json!({"notes":notes,"package_bytes":size,"status":"ok","installed_version":current,"latest_version":tag,"prerelease":release.prerelease||tag.contains("-rc."),"newer":version>installed,"package_available":available,"install_available":false,"architecture":arch,"release_url":format!("https://github.com/DeadSoulf/TuyaServer/releases/tag/v{tag}")}))
}
fn fetch()->Checked{
    let _=rustls::crypto::ring::default_provider().install_default();
    let client=reqwest::blocking::Client::builder().https_only(true).no_proxy()
        .redirect(reqwest::redirect::Policy::none()).retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(4)).timeout(Duration::from_secs(10))
        .user_agent(concat!("HomeAiServer/",env!("CARGO_PKG_VERSION")))
        .build().map_err(|_|"Не удалось настроить HTTPS для GitHub")?;
    let response=client.get(REPO).header("Accept","application/vnd.github+json")
        .send().map_err(|_|"Нет связи с GitHub. Проверьте интернет и DNS.")?;
    if matches!(response.status().as_u16(),403|429){return Err("GitHub ограничил частоту запросов. Повторите позднее.")}
    if !response.status().is_success(){return Err("GitHub не вернул список релизов")}
    let mut bytes=Vec::new();response.take(2*1024*1024+1).read_to_end(&mut bytes).map_err(|_|"Не удалось прочитать ответ GitHub")?;
    if bytes.len()>2*1024*1024{return Err("Слишком большой ответ GitHub")}
    let rows:Vec<Release>=serde_json::from_slice(&bytes).map_err(|_|"Некорректный ответ GitHub")?;
    describe(&rows,env!("CARGO_PKG_VERSION"),std::env::consts::ARCH)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer { checked_at:u64,manifest:Option<String>,signature:Option<String>,notes:String }
fn update_base()->Option<std::path::PathBuf>{
    Some(std::path::PathBuf::from(std::env::var_os("TUYA_WEB_UPDATE_STAGE")?).parent()?.to_path_buf())
}
fn on_demand()->bool{
    update_base().is_some_and(|base|crate::maintenance::safe_read(&base.join("on-demand.enabled"),8).is_ok_and(|b|b==b"1\n"))
}
fn offered()->std::result::Result<(Option<crate::maintenance::WebRelease>,String), &'static str>{
    let base=update_base().ok_or("Обновитель не настроен")?;
    let raw=crate::maintenance::safe_read(&base.join("offer.json"),65536).map_err(|_|"Ожидается проверка обновлений сервером")?;
    let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_|"Некорректное время")?.as_secs();
    parse_offer(&raw,&base.join("github-trusted.key"),now)
}
fn parse_offer(raw:&[u8],key:&std::path::Path,now:u64)->std::result::Result<(Option<crate::maintenance::WebRelease>,String), &'static str>{
    let offer:Offer=serde_json::from_slice(raw).map_err(|_|"Некорректный ответ обновителя")?;
    if offer.checked_at>now.saturating_add(10)||now.saturating_sub(offer.checked_at)>180{return Err("Проверка GitHub устарела. Ожидается повторная проверка сервером")}
    let m=match (offer.manifest,offer.signature){
        (None,None)=>None,
        (Some(raw),Some(sig))=>{
            if sig.len()!=128{return Err("Некорректная подпись релиза")}
            let signature=hex::decode(sig).map_err(|_|"Некорректная подпись релиза")?;
            Some(crate::maintenance::verify_web_manifest(raw.as_bytes(),&signature,key).map_err(|_|"Подпись или версия релиза не подтверждена")?)
        },
        _=>return Err("Некорректный ответ обновителя")
    };
    Ok((m,offer.notes.chars().filter(|c|!c.is_control()||*c=='\n').take(4000).collect()))
}
fn local_check()->Checked{
    let (m,notes)=offered()?;
    Ok(json!({"status":"ok","installed_version":env!("CARGO_PKG_VERSION"),"latest_version":m.as_ref().map(|x|&x.version),"newer":m.is_some(),"package_available":m.is_some(),"install_available":m.is_some(),"architecture":std::env::consts::ARCH,"package_bytes":m.as_ref().map(|x|x.bytes),"notes":notes,"on_demand":true}))
}
fn cached()->std::result::Result<Value,ApiError>{
    if on_demand(){return local_check().map_err(|m|ApiError(StatusCode::BAD_GATEWAY,m))}
    let mut cache=CACHE.try_lock().map_err(|_|ApiError(StatusCode::CONFLICT,"Проверка GitHub уже выполняется"))?;
    let result=match cache.as_ref(){
        Some((when,result)) if when.elapsed()<Duration::from_secs(60)=>result.clone(),
        _=>{let result=fetch();*cache=Some((Instant::now(),result.clone()));result}
    };
    result.map_err(|message|ApiError(StatusCode::BAD_GATEWAY,message))
}
pub(super) async fn check(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    // Release requests do not occupy controller or SQLite worker slots.
    let auth_headers=h.clone();
    let _=work(app.clone(),move|app,db|{
        principal(app,db.connection(),&auth_headers)?.ok_or_else(unauth)?;
        Ok(Json(json!(null)))
    }).await?;
    let result=tokio::task::spawn_blocking(cached).await.map_err(internal)??;
    work(app,move|app,db|{
        principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        Ok(Json(result))
    }).await
}
#[cfg(test)]mod tests{
    use super::*;
    fn release(tag:&str,draft:bool,pre:bool,complete:bool)->Release{
        let mut assets=vec![Asset{name:"tuyaserver-linux-x86_64.tar.gz".into(),state:"uploaded".into(),size:1024}];
        if complete{for suffix in [".manifest.sig",".manifest.json"]{assets.push(Asset{name:format!("tuyaserver-linux-x86_64.tar.gz{suffix}"),state:"uploaded".into(),size:64})}}
        Release{tag_name:tag.into(),draft,prerelease:pre,assets,body:Some("Исправления".into())}
    }
    #[test]fn empty_and_drafts_are_not_updates(){
        for rows in [vec![],vec![release("v9.0.0",true,false,true),release("invalid",false,false,true)]]{
            let r=describe(&rows,"0.99.2","x86_64").unwrap();
            assert_eq!(r["status"],"no_releases");assert_eq!(r["newer"],false);
        }
    }
    #[test]fn version_order_and_assets_are_distinct(){
        let rows=[release("v0.99.9",false,false,true),release("v0.99.10-rc.2",false,true,false),release("v0.99.10-rc.1",false,true,true),release("v9.0.0",true,false,true)];
        let r=describe(&rows,"0.99.9","x86_64").unwrap();
        assert_eq!(r["notes"],"Исправления");assert_eq!(r["package_bytes"],1024);assert_eq!(r["latest_version"],"0.99.9");assert_eq!(r["newer"],false);assert_eq!(r["prerelease"],false);assert_eq!(r["package_available"],true);assert_eq!(r["install_available"],false);
        let stable=[release("v0.99.10",false,false,true)];
        assert_eq!(describe(&stable,"0.99.10-rc.2","x86_64").unwrap()["package_available"],true);
        assert_eq!(describe(&stable,"0.99.10","x86_64").unwrap()["newer"],false);
        assert_eq!(describe(&stable,"0.99.11","aarch64").unwrap()["package_available"],false);
    }
}

fn staged(app:&App,verify:bool)->Option<crate::maintenance::WebRelease>{
    if !app.production||!app.admin_write||app.write_serial.is_none(){return None}
    if on_demand(){return offered().ok()?.0}
    let dir=std::path::PathBuf::from(std::env::var_os("TUYA_WEB_UPDATE_STAGE")?);
    let key=std::path::PathBuf::from(std::env::var_os("TUYA_WEB_UPDATE_KEY")?);
    crate::maintenance::web_release_trusted(&dir,&key,verify).ok()
}
// Expose only recognized maintenance stages, never arbitrary worker output.
fn status_value(raw:&str)->Value{
    let mut fields=raw.split_whitespace();
    let stage=fields.next().unwrap_or("");
    match stage{
        "ready"|"downloading"|"failed_download_retry"|"checking"|"verified"|"backup"|"switching"|"restarting"|"healthcheck"|"rollback"|"failed_previous_restored"|"failed_service_unhealthy"|"failed_service_not_stopped"|"failed_verification_manual_restart_required"=>{
            if fields.next().is_none(){json!({"stage":stage})}else{json!({"stage":"unknown"})}
        },
        "installed"=>{
            let v=fields.next().unwrap_or("");
            let commit=fields.next().unwrap_or("");
            if crate::maintenance::version(v).is_some()&&commit.len()==40&&commit.bytes().all(|b|b.is_ascii_hexdigit())&&fields.next().is_none(){
                json!({"stage":"installed","version":v,"commit":commit})
            }else{json!({"stage":"unknown"})}
        },
        _=>json!({"stage":"unknown"})
    }
}
fn worker_status()->Value{
    use std::io::Read;
    let Some(dir)=std::env::var_os("TUYA_WEB_UPDATE_STAGE").map(std::path::PathBuf::from)else{return json!({"stage":"unknown"})};
    let Some(parent)=dir.parent()else{return json!({"stage":"unknown"})};
    let path=std::env::var_os("TUYA_WEB_UPDATE_STATUS").map(std::path::PathBuf::from).unwrap_or_else(||parent.join("status"));
    let result=(||->Option<Value>{
        let file=std::fs::File::from(rustix::fs::open(&path,rustix::fs::OFlags::RDONLY|rustix::fs::OFlags::NOFOLLOW|rustix::fs::OFlags::NONBLOCK|rustix::fs::OFlags::CLOEXEC,rustix::fs::Mode::empty()).ok()?);
        if !file.metadata().ok()?.is_file(){return None}
        let mut bytes=Vec::new();file.take(257).read_to_end(&mut bytes).ok()?;
        if bytes.len()>256{return None}
        Some(status_value(std::str::from_utf8(&bytes).ok()?))
    })();
    result.unwrap_or_else(||json!({"stage":"unknown"}))
}
pub(super) async fn staged_status(State(app):State<Shared>,h:HeaderMap)->ApiResult{
    work(app,move|app,db|{
        let user=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        if !user.owner{return Err(denied())}
        let demand=on_demand();
        let checked=if demand{Some(offered())}else{None};
        let result=if !app.production||!app.admin_write||app.write_serial.is_none(){None}else if let Some(r)=&checked{r.as_ref().ok().and_then(|(m,_)|m.clone())}else{staged(app,false)};
        let source=if demand{"github_on_demand"}else if result.is_some() && std::env::var_os("TUYA_WEB_UPDATE_STAGE").zip(std::env::var_os("TUYA_WEB_UPDATE_KEY")).is_some_and(|(d,k)|crate::maintenance::web_release(std::path::Path::new(&d),&std::path::Path::new(&k).with_file_name("github-trusted.key"),false).is_ok()){"github"}else{"local_test"};
        let pending=app.db.parent().is_some_and(|p|p.join("web-update.request").exists());
        Ok(Json(json!({"enabled":std::env::var_os("TUYA_WEB_UPDATE_STAGE").is_some(),"candidate":result,"pending":pending,"source":source,"installed_version":env!("CARGO_PKG_VERSION"),"progress":worker_status(),"on_demand":demand,"check_error":checked.as_ref().and_then(|r|r.as_ref().err())})))
    }).await
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub(super) struct InstallRequest{version:String,commit:String,sha256:String}
pub(super) async fn install_staged(State(app):State<Shared>,h:HeaderMap,Json(b):Json<InstallRequest>)->ApiResult{
    work(app,move|app,db|{
        let user=principal(app,db.connection(),&h)?.ok_or_else(unauth)?;
        if !user.owner{return Err(denied())}
        let demand=on_demand();
        let m=staged(app,true).ok_or(ApiError(StatusCode::CONFLICT,"Подписанный пакет отсутствует или не прошёл проверку"))?;
        if b.version!=m.version||b.commit!=m.commit||b.sha256!=m.sha256{return Err(ApiError(StatusCode::CONFLICT,"Пакет изменился; повторите проверку"))}
        let serial=app.write_serial.as_ref().ok_or_else(denied)?;
        let guard=serial.command(Duration::from_secs(8)).ok_or(ApiError(StatusCode::CONFLICT,"Контроллер занят; повторите позже"))?;
        if !principal(app,db.connection(),&h)?.is_some_and(|u|u.owner){return Err(denied())}
        if demand&&staged(app,false).is_none_or(|fresh|fresh.token()!=m.token()){return Err(ApiError(StatusCode::CONFLICT,"Появился другой релиз; подтвердите его заново"))}
        let path=app.db.parent().ok_or_else(denied)?.join("web-update.request");
        use std::{io::Write,os::unix::fs::OpenOptionsExt};
        let temporary=path.with_extension("request.tmp");
        let mut file=std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)
            .map_err(|_|ApiError(StatusCode::CONFLICT,"Запрос уже создан или недоступен"))?;
        if file.write_all(m.token().as_bytes()).and_then(|_|file.sync_all()).is_err(){
            let _=std::fs::remove_file(&temporary);return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR,"Не удалось сохранить запрос"))
        }
        drop(file);
        serial.freeze(&guard);
        let published=std::fs::hard_link(&temporary,&path);
        let _=std::fs::remove_file(&temporary);
        if published.is_err(){serial.unfreeze(&guard);return Err(ApiError(StatusCode::CONFLICT,"Запрос уже существует или недоступен"))}
        if demand{
            // Only the request that froze this controller may thaw it on
            // a terminal pre-install download failure. Other failures retain
            // the existing fail-closed behaviour.
            let controller=serial.clone();
            std::thread::spawn(move||{
                for _ in 0..150{
                    std::thread::sleep(Duration::from_secs(2));
                    if !path.exists(){
                        if worker_status()["stage"]=="failed_download_retry"{controller.thaw_failed_download();}
                        break;
                    }
                }
            });
        }
        Ok(Json(json!({"accepted":true,"version":m.version})))
    }).await
}

#[cfg(test)]mod progress_tests{
    use super::*;
    #[test]fn signed_offer_without_archive_and_staleness(){
        use ring::{signature::{Ed25519KeyPair,KeyPair},rand::SystemRandom};
        let dir=std::env::temp_dir().join(format!("homeai-offer-{}-{}",std::process::id(),jiff::Timestamp::now().as_nanosecond()));
        std::fs::create_dir(&dir).unwrap();
        let key=Ed25519KeyPair::from_pkcs8(Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap().as_ref()).unwrap();
        let public=dir.join("github-trusted.key");std::fs::write(&public,key.public_key().as_ref()).unwrap();
        let raw=json!({"version":"999.0.0","commit":"a".repeat(40),"architecture":std::env::consts::ARCH,"schema":crate::storage::SCHEMA_VERSION,"bytes":123,"sha256":"b".repeat(64)}).to_string();
        let sig=hex::encode(key.sign(raw.as_bytes()).as_ref());
        let body=json!({"checked_at":1000,"manifest":raw,"signature":sig,"notes":"Release"});
        let bytes=serde_json::to_vec(&body).unwrap();
        assert_eq!(parse_offer(&bytes,&public,1000).unwrap().0.unwrap().version,"999.0.0");
        assert!(!dir.join("package.tar.gz").exists());
        assert!(parse_offer(&bytes,&public,1181).is_err());
        let mut wrong=body;wrong["signature"]=json!("00".repeat(64));assert!(parse_offer(&serde_json::to_vec(&wrong).unwrap(),&public,1000).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]fn status_is_allowlisted_and_bounded(){
        assert_eq!(status_value("backup\n")["stage"],"backup");
        assert_eq!(status_value("installed 0.99.6 0123456789abcdef0123456789abcdef01234567\n")["version"],"0.99.6");
        for raw in ["installed 0.99.6 wrong","checking secret","unknown secret","installed invalid 0123456789abcdef0123456789abcdef01234567"]{
            assert_eq!(status_value(raw),json!({"stage":"unknown"}));
        }
    }
}
