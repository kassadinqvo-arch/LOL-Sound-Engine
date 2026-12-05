//! Read-only, loopback-only Riot and external author cache adapters.
use crate::background::{ApiStatus,Manager,Lol};
use serde::{Deserialize,Serialize};
use serde_json::{Value,json};
use std::{collections::HashSet,path::{Path,PathBuf},time::Duration};
#[derive(Clone,Copy,Debug,Default,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum SourceMode{#[default] Official,Custom}
#[derive(Clone,Deserialize,Serialize)]
#[serde(default,deny_unknown_fields)]
pub struct SourceConfig{pub mode:SourceMode,pub manager_file:Option<PathBuf>,pub fallback_official:bool,pub riot_certificate:Option<PathBuf>}
impl Default for SourceConfig{fn default()->Self{Self{mode:SourceMode::Official,manager_file:None,fallback_official:true,riot_certificate:None}}}
pub fn discover_port(path:&Path)->Option<u16>{
 let m=std::fs::metadata(path).ok()?;if m.len()>2*1024*1024{return None;}
 let s=std::fs::read_to_string(path).ok()?;
 s.lines().find_map(|line|{let (name,value)=line.split('#').next()?.split_once('=')?;if name.trim()!="MANAGER_PORT"{return None;}value.trim().parse::<u16>().ok().filter(|p|*p>=1024&&*p!=2999)})
}
pub struct Input{pub status:ApiStatus,pub data:Option<Value>,pub source:&'static str}
pub struct Reader{local:reqwest::Client,riot:reqwest::Client,session:u64,last_clock:Option<f64>,ended:bool}
impl Reader{
 pub fn new(c:&SourceConfig)->Result<Self,Box<dyn std::error::Error>>{
  let builder=||reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(850));
  let local=builder().build()?;
  // Riot's documented local self-signed TLS endpoint. Exception is isolated to this
  // client and fixed loopback URL; optional explicit Riot CA enables validation.
  let mut riot=builder();if let Some(p)=&c.riot_certificate{riot=riot.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(p)?)?);}else{riot=riot.danger_accept_invalid_certs(true);}
  Ok(Self{local,riot:riot.build()?,session:0,last_clock:None,ended:false})
 }
 pub async fn poll(&mut self,c:&SourceConfig,port:u16)->Option<Input>{
  if c.mode==SourceMode::Custom{
   let base=format!("http://127.0.0.1:{port}");
   if let Ok(r)=self.local.get(format!("{base}/api/status")).send().await{
    if let Ok(r)=r.error_for_status(){if let Ok(status)=r.json::<ApiStatus>().await{
     let data=if status.lol.in_game&&!status.lol.reconnect_pending{self.local.get(format!("{base}/api/cache/allgamedata")).send().await.ok().and_then(|r|r.error_for_status().ok()).map(|r|async move{r.json::<Value>().await.ok()})}else{None};
     let data=match data{Some(f)=>f.await.and_then(|v|{if v["session_id"].as_u64()!=Some(status.lol.session_id)||v["cache"]["ok"]!=true||v["cache"]["age_ms"].as_u64().is_none_or(|n|n>3000){None}else{Some(v["cache"]["data"].clone())}}),None=>None};
     if !c.fallback_official||(!status.lol.reconnect_pending&&(!status.lol.in_game||data.is_some())){return Some(Input{status,data,source:"custom"});}
    }}
   }
   if !c.fallback_official{return None;}
  }
  let data=self.riot.get("https://127.0.0.1:2999/liveclientdata/allgamedata").send().await.ok()?.error_for_status().ok()?.json::<Value>().await.ok()?;
  let clock=data["gameData"]["gameTime"].as_f64().filter(|n|n.is_finite()&&*n>=0.0)?;
  let end=data["events"]["Events"].as_array()?.iter().any(|e|e["EventName"]=="GameEnd");
  if self.last_clock.is_none()||self.last_clock.is_some_and(|old|clock+30.0<old)||(self.ended&&!end){self.session=self.session.wrapping_add(1);}
  self.last_clock=Some(clock);self.ended=end;
  Some(Input{status:ApiStatus{manager:Manager{instance_id:"riot-local".into()},lol:Lol{in_game:!end,session_id:self.session,game_end_event_seen:end,reconnect_pending:false,game_time:Some(clock)}},data:Some(data),source:"official"})
 }
}
#[derive(Default)]
pub struct MatchIdentity{serial:u64,active:bool,clock:Option<f64>,source_key:Option<String>,anchor:Option<(u64,i64)>,last_seen:Option<std::time::Instant>}
impl MatchIdentity{
 pub fn observe(&mut self,status:&ApiStatus,data:Option<&Value>)->Option<String>{
  if status.lol.reconnect_pending{return self.active.then(||format!("match:{}",self.serial));}
  if status.lol.game_end_event_seen||!status.lol.in_game{let id=self.active.then(||format!("match:{}",self.serial));self.active=false;return id;}
  let clock=status.lol.game_time.filter(|t|t.is_finite()&&*t>=0.0)?;
  let key=format!("{}:{}",status.manager.instance_id,status.lol.session_id);
  let anchor=data.and_then(|d|d["events"]["Events"].as_array()).and_then(|a|a.iter().find(|e|e["EventName"]=="GameStart")).and_then(|e|Some((e["EventID"].as_u64()?,(e["EventTime"].as_f64()?*1000.0).round() as i64)));
  let elapsed=self.last_seen.map_or(0.0,|t|t.elapsed().as_secs_f64());
  let new=!self.active||self.clock.is_some_and(|old|clock+15.0<old)||self.anchor.zip(anchor).is_some_and(|(a,b)|a!=b)||(self.source_key.as_ref()!=Some(&key)&&elapsed>60.0);
  if new{self.serial=self.serial.wrapping_add(1);self.anchor=None;}
  self.active=true;self.clock=Some(clock);self.source_key=Some(key);self.anchor=anchor.or(self.anchor);self.last_seen=Some(std::time::Instant::now());
  Some(format!("match:{}",self.serial))
 }
 pub fn expire(&mut self){self.active=false;}
}
#[derive(Default)]
pub struct Cursor{source:Option<String>,session:Option<String>,seen:HashSet<u64>}
impl Cursor{
 pub fn events(&mut self,source:&str,session:&str,data:&Value)->Vec<Value>{
  let Some(events)=data["events"]["Events"].as_array()else{return vec![]};
  let changed=self.session.as_deref()!=Some(session);
  let initial=self.source.is_none();
  if changed{self.seen.clear();}
  self.source=Some(source.into());self.session=Some(session.into());
  let mut out=Vec::new();let mut ordered:Vec<_>=events.iter().collect();ordered.sort_by_key(|e|e["EventID"].as_u64().unwrap_or(u64::MAX));
  for e in ordered{
   let Some(id)=e["EventID"].as_u64()else{continue};if !self.seen.insert(id){continue;}
   // Baseline on first attach/source change, but allow fresh GameStart on a later match.
   let fresh=e["EventTime"].as_f64().zip(data["gameData"]["gameTime"].as_f64()).is_some_and(|(t,now)|now>=t&&now-t<=3.0);
   if initial&&e["EventName"]!="GameEnd"{continue;}
   if !fresh{continue;}
   let mut v=normalize(e,data);v["history"]=json!(events.iter().filter(|old|old["EventID"].as_u64().is_some_and(|n|n<=id)).collect::<Vec<_>>());out.push(v);
  }
  out
 }
}
fn normalize(e:&Value,data:&Value)->Value{
 let active=&data["activePlayer"];let killer=e["KillerName"].as_str();
 let names=[active["riotId"].as_str(),active["summonerName"].as_str(),active["riotIdGameName"].as_str()];
 let mut v=json!({"event":e,"game":data["gameData"],"active_player":active});
 if let Some(k)=killer{if names.iter().any(|n|n.is_some_and(|n|n==k)){v["killer"]["is_self"]=json!(true);}else if names.iter().any(Option::is_some){v["killer"]["is_self"]=json!(false);}}
 if e["EventName"]=="ChampionKill"{if let Some(assists)=e["Assisters"].as_array(){v["kill"]["is_solo"]=json!(assists.is_empty());}}
 v
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn source_switch_keeps_match(){
  let mut m=MatchIdentity::default();let mut s=ApiStatus{manager:Manager{instance_id:"a".into()},lol:Lol{in_game:true,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:Some(100.0)}};
  let a=m.observe(&s,None);s.manager.instance_id="b".into();s.lol.game_time=Some(101.0);assert_eq!(a,m.observe(&s,None));s.lol.game_time=Some(1.0);assert_ne!(a,m.observe(&s,None));
 }
 #[test]fn final_event_keeps_previous_identity(){let mut m=MatchIdentity::default();let mut s=ApiStatus{manager:Manager{instance_id:"a".into()},lol:Lol{in_game:true,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:Some(100.0)}};let id=m.observe(&s,None);s.lol.in_game=false;s.lol.game_end_event_seen=true;assert_eq!(m.observe(&s,None),id);assert_eq!(m.observe(&s,None),None);}
 #[test]fn baseline_and_dedupe(){
  let mut c=Cursor::default();let mut d=json!({"gameData":{"gameTime":10},"activePlayer":{"riotId":"me#x"},"events":{"Events":[{"EventID":1,"EventTime":9,"EventName":"ChampionKill"}]}});
  assert!(c.events("official","1",&d).is_empty());
  d["events"]["Events"].as_array_mut().unwrap().push(json!({"EventID":2,"EventTime":10,"EventName":"ChampionKill","KillerName":"me#x","Assisters":[]}));
  let v=c.events("official","1",&d);assert_eq!(v.len(),1);assert_eq!(v[0]["killer"]["is_self"],true);assert_eq!(v[0]["kill"]["is_solo"],true);assert!(c.events("official","1",&d).is_empty());assert!(c.events("custom","1",&d).is_empty());
 }
}
