//! Personal current tariff estimate over existing authenticated usage intervals.
use anyhow::{Result,bail};
use serde::{Serialize,Deserialize};
use jiff::{Timestamp,tz::TimeZone};
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dual{pub day_rate:f64,pub night_rate:f64,pub day_start:String,pub night_start:String}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tariff{
    pub value:Option<f64>,pub currency:String,
    #[serde(default,skip_serializing_if="Option::is_none")]pub mode:Option<String>,
    #[serde(default,skip_serializing_if="Option::is_none")]pub dual:Option<Dual>,
    #[serde(default,skip_serializing_if="Option::is_none")]pub saved_single:Option<f64>,
    #[serde(default,skip_serializing_if="Option::is_none")]pub saved_dual:Option<Dual>,
}
impl Default for Tariff{fn default()->Self{Self{value:None,currency:"RUB".into(),mode:None,dual:None,saved_single:None,saved_dual:None}}}
fn rate(v:f64)->bool{v.is_finite()&&(0. ..=100000.).contains(&v)}
fn clock(s:&str)->Option<i64>{
    let b=s.as_bytes();if b.len()!=5||b[2]!=b':'||![0,1,3,4].iter().all(|i|b[*i].is_ascii_digit()){return None}
    let h=s[..2].parse::<i64>().ok()?;let m=s[3..].parse::<i64>().ok()?;
    (h<24&&m<60).then_some(h*3600+m*60)
}
impl Tariff{
    pub(crate) fn valid(&self)->bool{
        self.currency=="RUB"&&self.value.is_none_or(rate)&&self.saved_single.is_none_or(rate)&&self.saved_dual.as_ref().is_none_or(|d|rate(d.day_rate)&&rate(d.night_rate)&&clock(&d.day_start).zip(clock(&d.night_start)).is_some_and(|(a,b)|a!=b))&&match (self.mode.as_deref(),&self.dual){
            (None|Some("single"),None)=>true,
            (Some("dual"),Some(d))=>self.value.is_none()&&rate(d.day_rate)&&rate(d.night_rate)&&clock(&d.day_start).zip(clock(&d.night_start)).is_some_and(|(a,b)|a!=b),
            _=>false
        }
    }
}
/// UTC segments classified by local wall clock. Split at offset transitions too:
/// repeated fall-back minutes count twice, missing spring-forward minutes never count.
pub(crate) struct Schedule{segments:Vec<(i64,i64,bool)>}
impl Schedule{
    pub(crate) fn new(zone:&str,d:&Dual,start:i64,end:i64)->Result<Self>{
        let tz=TimeZone::get(zone)?;let a=clock(&d.day_start).ok_or_else(||anyhow::anyhow!("day clock"))?;
        let b=clock(&d.night_start).ok_or_else(||anyhow::anyhow!("night clock"))?;
        if a==b||start>end||end.saturating_sub(start)>400*86400{bail!("invalid tariff period")}
        let mut t=start;let mut segments=vec![];
        while t<end{
            let stamp=Timestamp::from_second(t)?;
            let local=stamp.to_zoned_datetime(tz.clone());
            let sec=i64::from(local.hour())*3600+i64::from(local.minute())*60+i64::from(local.second());
            let day=if a<b{sec>=a&&sec<b}else{sec>=a||sec<b};
            let until=|x:i64|{let delta=(x-sec).rem_euclid(86400);if delta==0{86400}else{delta}};
            let next_offset=tz.following(stamp).next().map(|x|x.timestamp().as_second()).unwrap_or(end);
            let next=end.min(t+until(a).min(until(b))).min(next_offset);
            if next<=t||segments.len()>2000{bail!("invalid tariff transition")}
            segments.push((t,next,day));t=next;
        }
        Ok(Self{segments})
    }
    pub(crate) fn day_seconds(&self,start:i64,end:i64)->Option<i64>{
        if start>=end{return None}
        let i=self.segments.partition_point(|s|s.1<=start);
        let(mut day,mut total)=(0,0);
        for &(a,b,is_day) in &self.segments[i..]{
            if a>=end{break}
            let n=(b.min(end)-a.max(start)).max(0);total+=n;if is_day{day+=n;}
        }
        (total==end-start).then_some(day)
    }
}
#[cfg(test)]mod tests{
    use super::*;
    fn d()->Dual{Dual{day_rate:4.,night_rate:2.,day_start:"07:00".into(),night_start:"23:00".into()}}
    fn ts(s:&str)->i64{s.parse::<Timestamp>().unwrap().as_second()}
    #[test]fn split_midnight_and_offset_transitions(){
        let t=ts("2026-12-10T00:00:00Z");let s=Schedule::new("UTC",&d(),t,t+172800).unwrap();
        assert_eq!(s.day_seconds(t+6*3600+3300,t+7*3600+300),Some(300));
        assert_eq!(s.day_seconds(t+22*3600+3300,t+23*3600+300),Some(300));
        assert_eq!(s.day_seconds(t+86300,t+86500),Some(0));
        let mut x=d();x.day_start="22:00".into();x.night_start="06:00".into();
        assert_eq!(Schedule::new("UTC",&x,t,t+86400).unwrap().day_seconds(t,t+86400),Some(8*3600));
        let t=ts("2026-10-25T00:00:00Z");x.day_start="03:00".into();x.night_start="04:00".into();
        // Europe/Kyiv repeats 03:00 on fall-back.
        assert_eq!(Schedule::new("Europe/Kyiv",&x,t,t+10800).unwrap().day_seconds(t,t+10800),Some(7200));
        let t=ts("2026-03-29T00:00:00Z");
        assert_eq!(Schedule::new("Europe/Kyiv",&x,t,t+10800).unwrap().day_seconds(t,t+10800),Some(0));
        let mut cfg=Tariff{mode:Some("dual".into()),dual:Some(d()),..Default::default()};assert!(cfg.valid());
        cfg.dual.as_mut().unwrap().night_start="07:00".into();assert!(!cfg.valid());
        cfg.dual.as_mut().unwrap().night_start="24:00".into();assert!(!cfg.valid());
    }
}
