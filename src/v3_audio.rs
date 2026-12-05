//! Runtime audio asset identity and transition planning from the local V3 document.
//! A pending or rejected candidate never consumes a shuffle/sequence entry.
use serde_json::{json,Value};
use std::path::{Path,PathBuf};
use crate::{PoolState,events::{Channel,Envelope,Rule}};
pub struct Prepared{pub event:String,pub channel:Channel,pub key:Option<String>,pub path:PathBuf,pub priority:f64,pub pool_state:PoolState,pub namespace:String}
fn number(v:&Value)->Option<f64>{v.as_f64().filter(|n|n.is_finite()&&*n>=0.)}
fn ms(v:&Value)->Option<u64>{let n=number(v)?;if n<=86400.{Some((n*1000.).round() as u64)}else{None}}
fn raw<'a>(doc:&'a Value,reference:&'a Value)->Option<&'a Value>{crate::rule_inspect::resolve(doc,reference).ok()}
fn dynamic_key(format:&str,index:u64)->Option<String>{
 let valid=|s:&str|!s.is_empty()&&s.len()<=128&&s.bytes().all(|c|c.is_ascii_uppercase()||c.is_ascii_digit()||c==b'_');
 if let Some((base,rest))=format.split_once(" for absent/<=1; "){
  if index<=1{return valid(base).then(||base.to_owned());}
  let pattern=rest.strip_suffix(" otherwise")?;return dynamic_key(pattern,index);
 }
 let key=format.replace("{index:02d}",&format!("{index:02}"));valid(&key).then_some(key)
}
pub fn prepare(doc:&Value,ctx:&Value,root:&Path,id:&str,state:&PoolState)->Result<Prepared,String>{
 let e=doc["events"].get(id).ok_or("unknown event")?;
 if e["enabled"]!=true{return Err("event disabled".into());}
 let channel=match e["channel"].as_str(){Some("main")=>Channel::Main,Some("exception")=>Channel::Exception,_=>return Err("invalid channel".into())};
 let priority=if channel==Channel::Main{crate::v3_rules::priority(doc,ctx,id).ok_or("invalid priority")?}else{0.};
 let a=&e["audio"];
 let reference=if a.get("ref").is_some(){a}else if a["select"]=="by_confirmed_self_champion"&&ctx["player"]["champion_ready"]==true{
  match ctx["player"]["is_female"].as_bool(){Some(true)=>&a["female"],Some(false)=>&a["non_female"],None=>return Err("unknown champion variant".into())}
 }else{return Err("unknown pool selector".into());};
 let pool_id=reference["ref"].as_str().ok_or("missing pool ref")?;
 let p=raw(doc,reference).ok_or("unresolved audio pool")?;
 let model=crate::rule_inspect::pool(doc,reference,root)?;
 let mut rows:Vec<_>=model["files"].as_array().ok_or("no files")?.iter().filter_map(|r|{
  let file=PathBuf::from(r["path"].as_str()?).canonicalize().ok()?;
  if !file.is_file()||!crate::catalog::valid_mp3(&file){return None;}
  let key=r["key"].as_str().map(str::to_owned).or_else(||dynamic_key(p["key_format"].as_str()?,r["index"].as_u64()?));
  let identity=key.clone().unwrap_or_else(||file.to_string_lossy().into_owned());
  Some((identity,key,file,r["index"].as_u64()))
 }).collect();
 if rows.is_empty(){return Err("empty sound pool".into());}
 let mut staged=state.clone();let namespace=format!("v3:{pool_id}");
 let chosen=match p["selection"].as_str(){
  Some("fixed")=>0,
  Some("shuffle_bag")=>{let keys:Vec<_>=rows.iter().map(|x|x.0.clone()).collect();let pick=staged.bags.entry(namespace.clone()).or_default().next(&keys).ok_or("empty shuffle pool")?;rows.iter().position(|x|x.0==pick).ok_or("invalid shuffle result")?},
  Some("sequential")=>{
   // Preserve numeric order when new files are added or missing files return.
   if rows.iter().any(|r|r.3.is_none()){return Err("sequential pool requires explicit numeric indices".into());}
   rows.sort_by_key(|r|r.3.unwrap_or(0));let last=staged.cursors.get(&namespace).copied().unwrap_or(0) as u64;
   let next=rows.iter().position(|r|r.3.unwrap_or(0)>last).unwrap_or(0);
   staged.cursors.insert(namespace.clone(),rows[next].3.unwrap_or(0).try_into().map_err(|_|"index out of range")?);next
  },
  _=>return Err("unsupported pool selection".into())
 };
 let (_,key,path,_)=rows.swap_remove(chosen);
 Ok(Prepared{event:id.into(),channel,key,path,priority,pool_state:staged,namespace})
}
pub fn late_rule(doc:&Value,key:Option<&str>)->Option<Rule>{
 let key=key?;let sound=&doc["parameters"]["sound"];let o=&sound["MAIN_LATE_DUCK_OVERRIDES"][key];
 let start=ms(o.get("start_seconds").unwrap_or(&sound["MAIN_LATE_DUCK_START_SECONDS"][key]))?;
 let fade=ms(o.get("fade_seconds").unwrap_or(&sound["MAIN_LATE_DUCK_FADE_SECONDS"]))?;
 let target=number(o.get("target_ratio").unwrap_or(&sound["MAIN_LATE_DUCK_TARGET_RATIO"])).filter(|v|*v<=1.)?;
 Some(Rule{start:start as f64,fade:fade as f64,target})
}
pub fn exception_duck(doc:&Value)->Option<(f64,u64)>{let p=&doc["parameters"]["sound"];Some((number(&p["MAIN_EXCEPTION_DUCK_RATIO"]).filter(|v|*v<=1.)?,ms(&p["MAIN_EXCEPTION_RESTORE_FADE_SECONDS"])?))}
pub fn profile(doc:&Value,key:Option<&str>)->Option<Value>{
 let key=key?;let p=raw(doc,&doc["handoff_rules"]["profiles"])?;
 if let Some(v)=p.get(key){return normalized(v);}
 for r in doc["handoff_rules"]["lookup_order"].as_array()?{
  let Some(pattern)=r["regex"].as_str()else{continue;};if pattern.len()>4096{return None;}
  let re=regex::RegexBuilder::new(pattern).size_limit(1024*1024).build().ok()?;
  if let Some(c)=re.captures(key){let fallback=r["fallback"].as_str().or_else(||c.get(r["fallback_capture"].as_u64()? as usize).map(|x|x.as_str()))?;return normalized(p.get(fallback)?);}
 }None
}
fn normalized(v:&Value)->Option<Value>{
 let start=v["voice_start_ms"].as_u64()?;let end=v["voice_end_ms"].as_u64()?.max(start);
 if start>60000||end>3_600_000{return None;}
 let mut x=v.clone();x["voice_end_ms"]=json!(end);
 let mut cuts:Vec<u64>=v["safe_cuts_ms"].as_array().into_iter().flatten().filter_map(Value::as_u64).filter(|n|*n>=start&&*n<=end).collect();cuts.sort_unstable();cuts.dedup();x["safe_cuts_ms"]=json!(cuts);Some(x)
}
pub fn in_voice(p:Option<&Value>,pos:u64)->bool{p.is_some_and(|v|v["voice_start_ms"].as_u64().zip(v["voice_end_ms"].as_u64()).is_some_and(|(a,b)|a<=pos&&pos<b))}
fn release(window:u64,tail:u64,old:Option<&Value>,pos:u64)->(u64,u64){
 if !in_voice(old,pos){return (0,window);}
 let old=old.unwrap();let deadline=window.saturating_sub(tail.min(window));
 let end=old["voice_end_ms"].as_u64().unwrap_or(pos).saturating_sub(pos);
 if end<=deadline{return (end,window-end);}
 if let Some(cut)=old["safe_cuts_ms"].as_array().into_iter().flatten().filter_map(Value::as_u64).find(|n|*n>pos&&n.saturating_sub(pos)<=deadline){let delay=cut-pos;return(delay,window-delay);}
 (0,window)
}
pub fn envelope(doc:&Value,new:Option<&Value>)->Option<Envelope>{
 let voice=new?["voice_start_ms"].as_u64()?;if voice==0{return None;}
 let g=&doc["handoff_profiles"];let e=Envelope{voice_start_ms:voice,start_gain_pct:g["incoming_safe_zone_start_gain_pct"].as_f64()?,pre_voice_gain_pct:g["incoming_safe_zone_pre_voice_gain_pct"].as_f64()?,final_ramp_ms:g["incoming_safe_zone_final_ramp_ms"].as_u64()?.min(voice)};e.valid().then_some(e)
}
pub fn normal_handoff(doc:&Value,old:Option<&Value>,new:Option<&Value>,pos:u64)->Option<(u64,u64,Option<Envelope>)>{
 let g=&doc["handoff_profiles"];
 let Some(n)=new else{return Some((0,g["profile_missing_fade_ms"].as_u64()?.min(10000),None));};
 let window=n["voice_start_ms"].as_u64()?;let env=envelope(doc,new);
 if window==0{return Some((0,n["handoff_window_ms"].as_u64().filter(|n|*n>0).or_else(||g["zero_intro_fade_ms"].as_u64())?.min(10000),env));}
 let (cut,fade)=release(window,g["mix_min_tail_fade_ms"].as_u64()?,old,pos);Some((cut,fade,env))
}
pub fn level6_grace(doc:&Value,old:Option<&Value>,new:Option<&Value>,playing:bool,pos:u64,duration:u64)->Option<(u64,Option<(u64,u64)>)>{
 let g=&doc["handoff_profiles"];let window=new.and_then(|p|p["level6_grace_window_ms"].as_u64()).or_else(||g["level6_grace_window_ms"].as_u64())?.min(60000);
 let plan=if !playing||(duration>0&&duration.saturating_sub(pos)<=window){None}else{Some(release(window,g["level6_min_tail_fade_ms"].as_u64()?,old,pos))};Some((window,plan))
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn decimal_dynamic_key(){assert_eq!(dynamic_key("TEST for absent/<=1; TEST_{index:02d} otherwise",1).as_deref(),Some("TEST"));assert_eq!(dynamic_key("TEST_{index:02d}",12).as_deref(),Some("TEST_12"));assert!(dynamic_key("bad path",1).is_none());}
 #[test]fn window_preserves_full_intro(){let old=json!({"voice_start_ms":1000,"voice_end_ms":4000,"safe_cuts_ms":[2200]});assert_eq!(release(3000,350,Some(&old),2000),(2000,1000));assert_eq!(release(1000,350,Some(&old),2000),(200,800));assert_eq!(release(1000,350,Some(&old),4000),(0,1000));}
 #[test]fn numbered_sound_does_not_inherit_late_duck(){let d=json!({"parameters":{"sound":{"MAIN_LATE_DUCK_START_SECONDS":{"A":10},"MAIN_LATE_DUCK_FADE_SECONDS":2,"MAIN_LATE_DUCK_TARGET_RATIO":0.3}}});assert!(late_rule(&d,Some("A")).is_some());assert!(late_rule(&d,Some("A_02")).is_none());}
}
