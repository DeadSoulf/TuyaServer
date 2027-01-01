//! Signed-release builtin driver catalogue. Selection is based on product and
//! model identity; incomplete metadata may expose a READ-ONLY candidate, never
//! a write grant. A fresh authenticated poll confirms live functionality.
use serde_json::{json,Value};
#[derive(Clone,Copy)]
pub(crate) struct Driver {
    pub id:&'static str,pub title:&'static str,pub kind:&'static str,
    pub category:&'static str,pub model:&'static str,pub product:&'static str,
    pub features:&'static [&'static str],pub relay_dp:Option<&'static str>,
}
const WIFI:&[Driver]=&[
    Driver{id:"tuya.sy1",title:"Tuya SY1 — автомат с учётом",kind:"metering_breaker",category:"",model:"TO-Q-SY1-JWT",product:"jdj6ccklup7btq3a",features:&["Напряжение","Ток","Мощность","Реле"],relay_dp:Some("1")},
    Driver{id:"tuya.sys",title:"Tuya SYS — счётчик и автомат",kind:"smart_meter",category:"dlq",model:"TO-Q-SYS-JWT",product:"npz3qtdolailwnw3",features:&["Энергия","Частота","Температура","Показания фаз","Реле"],relay_dp:Some("16")},
    Driver{id:"tuya.kws306",title:"Tuya KWS-306 — трёхфазный счётчик",kind:"three_phase_meter",category:"",model:"KWS-306WF",product:"rw34oa0bvgg3arsh",features:&["Энергия","Показания трёх фаз","Состояние реле"],relay_dp:None},
    Driver{id:"tuya.gateway",title:"Шлюз Tuya Zigbee",kind:"gateway",category:"wg2",model:"",product:"",features:&["Поиск присоединённых устройств","Показания дочерних устройств"],relay_dp:None},
    Driver{id:"tuya.gate_read",title:"CKM-T — предварительный профиль ворот",kind:"gate_candidate",category:"ckmkzq",model:"CKM-T",product:"mm4hdd42e4kd6oh3",features:&["Диагностика состояния; управление не подтверждено"],relay_dp:None},
];
const ZIGBEE:&[Driver]=&[
    Driver{id:"zigbee.relay1",title:"Одноканальное реле",kind:"relay",category:"kg",model:"",product:"LnAjU2Xj3hTvIHQ1",features:&["Состояние реле","Управление реле"],relay_dp:Some("1")},
    Driver{id:"zigbee.climate",title:"Термометр и гигрометр",kind:"climate",category:"wsdcg",model:"",product:"vtA4pDd6PLUZzXgZ",features:&["Температура","Влажность","Заряд батареи"],relay_dp:None},
    Driver{id:"zigbee.water",title:"Датчик протечки",kind:"water",category:"sj",model:"",product:"rzeSU2h9uoklxEwq",features:&["Диагностика; событие тревоги требует подтверждения"],relay_dp:None},
    Driver{id:"zigbee.smoke",title:"Датчик дыма",kind:"smoke",category:"ywbj",model:"",product:"up3pngle",features:&["Диагностика; событие тревоги требует подтверждения"],relay_dp:None},
    Driver{id:"zigbee.scene2",title:"Двухкнопочный пульт",kind:"scene2",category:"wxkg",model:"",product:"tzvbimpq",features:&["Входные события двух кнопок; требуется привязка события к сценарию"],relay_dp:None},
    Driver{id:"zigbee.scene3",title:"Трёхкнопочный пульт",kind:"scene3",category:"wxkg",model:"",product:"sj7jbgks",features:&["Входные события трёх кнопок; требуется привязка события к сценарию"],relay_dp:None},
];
fn exact(d:&Driver,category:&str,model:&str,product:&str)->bool{
    (d.category.is_empty()||d.category==category)&&(d.model.is_empty()||d.model==model)&&(d.product.is_empty()||d.product==product)
}
pub(crate) fn wifi(category:&str,model:&str,product:&str)->Option<&'static Driver>{
    // Gateway discovery category is read-only; exact explicit product drivers
    // take precedence, while an unexplained conflicting identity stays unknown.
    WIFI.iter().find(|d|exact(d,category,model,product))
}
pub(crate) fn wifi_candidate(category:&str,model:&str,product:&str)->Option<&'static Driver>{
    if !model.is_empty()||product.is_empty(){return None}
    WIFI.iter().find(|d|!d.model.is_empty()&&d.product==product&&(category.is_empty()||d.category.is_empty()||d.category==category))
}
pub(crate) fn zigbee(category:&str,product:&str)->Option<&'static Driver>{
    ZIGBEE.iter().find(|d|exact(d,category,"",product))
}
// Only the exact pre-existing approved profile grants an eligible relay DP.
// Candidate identity and observed booleans never grant a write.
pub(crate) fn wifi_relay(category:&str,model:&str,product:&str)->Option<&'static str>{
    wifi(category,model,product).and_then(|d|d.relay_dp)
}
pub(crate) fn descriptor(driver:Option<&Driver>,candidate:bool)->Value{
    match driver{
        Some(d)=>json!({"id":d.id,"title":d.title,"kind":d.kind,"version":env!("CARGO_PKG_VERSION"),
            "source":"signed_builtin","automatic":true,"match":if candidate{"product_hint"}else{"exact"},
            "features":d.features,"state":"awaiting_read","control_eligible":!candidate&&d.relay_dp.is_some()}),
        None=>json!({"id":null,"title":"Драйвер не определён","source":"none","automatic":true,
            "match":"unknown","features":[],"state":"unknown","control_eligible":false})
    }
}
pub(crate) fn live(driver:&mut Value,fresh:bool,has_key:bool,confirmed:bool){
    if driver["match"]=="unknown"{driver["state"]=json!(if has_key{"unknown"}else{"credentials_required"});return}
    driver["state"]=json!(if !has_key{"credentials_required"}else if !fresh{"awaiting_read"}
        else if matches!(driver["kind"].as_str(),Some("scene2"|"scene3")){"event_mapping_required"}
        else if matches!(driver["kind"].as_str(),Some("smoke"|"water"|"gate_candidate")){"diagnostic_only"}
        else if !confirmed{"awaiting_capabilities"}
        else if driver["match"]=="product_hint"{"candidate_read_only"}
        else{"active"});
}
/// A diagnostic only. Never substitutes for command authorization.
pub(crate) fn switch_reason(eligible:bool,key:bool,granted:bool,fresh:bool,state:bool,pilot:bool,permitted:bool)->&'static str{
    if !eligible{"unsupported_profile"}
    else if !granted{"view_only"}
    else if !key{"credentials_required"}
    else if !fresh||!state{"awaiting_read"}
    else if !pilot{"disabled"}
    else if !permitted{"policy_or_allowlist"}
    else{"available"}
}
pub(crate) fn catalog()->Value{
    let rows:Vec<_>=WIFI.iter().chain(ZIGBEE).map(|d|descriptor(Some(d),false)).collect();
    json!({"install_mode":"signed_builtin","auto_select":true,"external_executable_install":false,"drivers":rows})
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn exact_driver_and_candidate_never_escalate(){
        assert_eq!(wifi_relay("dlq","TO-Q-SY1-JWT","jdj6ccklup7btq3a"),Some("1"));
        assert_eq!(wifi_relay("dlq","TO-Q-SYS-JWT","npz3qtdolailwnw3"),Some("16"));
        assert_eq!(wifi_relay("wrong","TO-Q-SYS-JWT","npz3qtdolailwnw3"),None);
        assert_eq!(wifi_relay("dlq","","jdj6ccklup7btq3a"),None);
        assert_eq!(wifi_relay("dlq","other","jdj6ccklup7btq3a"),None);
        let mut d=descriptor(wifi_candidate("dlq","","jdj6ccklup7btq3a"),true);live(&mut d,true,true,true);
        assert_eq!(d["state"],"candidate_read_only");assert_eq!(d["control_eligible"],false);
        assert!(wifi_candidate("dlq","different","jdj6ccklup7btq3a").is_none());
        assert!(wifi_relay("ckmkzq","CKM-T","mm4hdd42e4kd6oh3").is_none());
    }
    #[test]fn denial_reasons_do_not_grant_writes(){
        assert_eq!(switch_reason(true,true,false,true,true,true,false),"view_only");
        assert_eq!(switch_reason(true,true,true,false,true,true,false),"awaiting_read");
        assert_eq!(switch_reason(true,true,true,true,true,true,false),"policy_or_allowlist");
        assert_eq!(switch_reason(false,true,true,true,true,true,false),"unsupported_profile");
        assert_eq!(switch_reason(true,true,true,true,true,true,true),"available");
    }
    #[test]fn scene_is_input_and_never_relay(){
        let mut d=descriptor(zigbee("wxkg","tzvbimpq"),false);live(&mut d,true,true,true);
        assert_eq!(d["state"],"event_mapping_required");assert_eq!(d["control_eligible"],false);
        assert_eq!(zigbee("kg","LnAjU2Xj3hTvIHQ1").unwrap().relay_dp,Some("1"));
        let mut d=descriptor(wifi("dlq","TO-Q-SY1-JWT","jdj6ccklup7btq3a"),false);
        live(&mut d,false,true,false);assert_eq!(d["state"],"awaiting_read");
        live(&mut d,true,false,false);assert_eq!(d["state"],"credentials_required");
        live(&mut d,true,true,false);assert_eq!(d["state"],"awaiting_capabilities");
        live(&mut d,true,true,true);assert_eq!(d["state"],"active");
    }
}
