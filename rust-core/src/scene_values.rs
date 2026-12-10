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

/// Candidate codes from explicitly labelled, single-report diagnostic windows.
/// Requires two independent repeats and two contrasting samples of a different
/// label. This is evidence for review, never an alarm or command trigger.
pub(crate) fn candidates(samples:&[(i64,String,Value)])->Vec<Value>{
    use std::collections::{BTreeMap,BTreeSet};
    let mut unique=BTreeSet::new();
    let mut groups:BTreeMap<&str,Vec<&Value>>=BTreeMap::new();
    for (id,label,dp) in samples{
        if *id<=0||!unique.insert(*id){continue}
        groups.entry(label).or_default().push(dp);
    }
    let mut result=vec![];
    for (label,items) in &groups{
        if items.len()<2{continue}
        for (key,value) in items[0].as_object().into_iter().flatten(){
            if value.is_null()||!items.iter().all(|v|v.get(key)==Some(value)){continue}
            let mut contrast=0;
            let mut valid=true;
            for (other,rows) in &groups{
                if other==label{continue}
                // Missing DP is not a negative observation.
                if !rows.iter().all(|r|r.get(key).is_some_and(|v|!v.is_null()&&v!=value)){valid=false;break}
                if rows.len()>=2{contrast+=rows.len()}
            }
            if valid&&contrast>=2{
                result.push(serde_json::json!({"label":label,"dp":key,"value":value,"repeats":items.len(),"contrasts":contrast,"decoded":false}));
                if result.len()>=64{return result}
            }
        }
    }
    result
}
#[cfg(test)]mod tests{
    use super::*;use serde_json::json;
    #[test]fn candidates_require_independent_repeats_and_explicit_contrast(){
        let mut s=vec![(1,"wet".into(),json!({"101":true,"103":20})),(2,"wet".into(),json!({"101":true,"103":20})),(3,"dry".into(),json!({"101":false,"103":20})),(4,"dry".into(),json!({"101":false,"103":20}))];
        assert!(candidates(&s[..3]).is_empty());
        let v=candidates(&s);assert_eq!(v.len(),2);assert!(v.iter().all(|x|x["dp"]=="101"&&x["decoded"]==false));
        s.push((4,"wet".into(),json!({"101":true})));assert_eq!(candidates(&s),v);
        s.push((5,"dry".into(),json!({"103":20})));assert!(candidates(&s).is_empty());
        assert!(candidates(&[(1,"wet".into(),json!({"101":true})),(2,"wet".into(),json!({"101":1})),(3,"dry".into(),json!({"101":false})),(4,"dry".into(),json!({"101":false}))]).iter().all(|x|x["label"]!="wet"));
    }
}

pub(crate) fn diagnostic_profiles(c:&rusqlite::Connection,gw:&str)->rusqlite::Result<std::collections::BTreeMap<String,(String,String)>>{
    let mut q=c.prepare("SELECT cid,category,product FROM zigbee_nodes WHERE gateway_id=?1 AND ((category='wxkg' AND product IN ('tzvbimpq','sj7jbgks')) OR (category='sj' AND product='rzeSU2h9uoklxEwq') OR (category='ywbj' AND product='up3pngle')) ORDER BY cid LIMIT 1001")?;
    let rows=q.query_map([gw],|r|Ok((r.get::<_,String>(0)?,(r.get::<_,String>(1)?,r.get::<_,String>(2)?))))?.collect::<rusqlite::Result<std::collections::BTreeMap<_,_>>>()?;
    Ok(if rows.len()>1000{Default::default()}else{rows})
}
