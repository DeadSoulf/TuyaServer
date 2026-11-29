//! Shared bounded diagnostic scalar projection.
use serde_json::Value;
pub(crate) fn bounded(v:&Value)->Value{
    let mut out=serde_json::Map::new();
    if let Some(o)=v.as_object(){for(k,v)in o.iter().take(256){
        if !k.is_empty()&&k.len()<=8&&k.bytes().all(|x|x.is_ascii_digit())&&
            (v.is_null()||v.is_boolean()||v.as_f64().is_some_and(f64::is_finite)||v.as_str().is_some_and(|s|s.chars().count()<=200&&!s.chars().any(char::is_control))){
            out.insert(k.clone(),v.clone());
        }
    }}Value::Object(out)
}
