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
pub struct Reader{local:reqwest::Client,riot:reqwest::Client,session:u64,last_clock:Option<f64>,ended:bool,v3_cursor:Option<(String,u64,u64)>}
impl Reader{
 pub fn new(c:&SourceConfig)->Result<Self,Box<dyn std::error::Error>>{
  let builder=||reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(850));
  let local=builder().build()?;
  // Riot's documented local self-signed TLS endpoint. Exception is isolated to this
  // client and fixed loopback URL; optional explicit Riot CA enables validation.
  let mut riot=builder();if let Some(p)=&c.riot_certificate{riot=riot.add_root_certificate(reqwest::Certificate::from_pem(&std::fs::read(p)?)?);}else{riot=riot.danger_accept_invalid_certs(true);}
  Ok(Self{local,riot:riot.build()?,session:0,last_clock:None,ended:false,v3_cursor:None})
 }
 /// Read the actual API Manager contract, keeping the event cursor bound to its
 /// instance and session. Never consume records from a different session.
 pub async fn v3_extras(&mut self,port:u16,status:&ApiStatus)->Result<crate::v3_context::Extras,String>{
  if !status.lol.in_game||status.lol.reconnect_pending{return Err("WAIT_MATCH".into());}
  let base=format!("http://127.0.0.1:{port}");
  // Missing economy must not prevent independent kills and structure events.
  let economy=match self.local.get(format!("{base}/api/economy")).send().await{
   Ok(r)=>match r.error_for_status(){Ok(r)=>r.json::<Value>().await.ok().filter(|e|crate::v3_context::economy_identity(e,status)).unwrap_or(Value::Null),Err(_)=>Value::Null},Err(_)=>Value::Null
  };
  let initial=self.v3_cursor.as_ref().is_none_or(|(instance,session,_)|instance!=&status.manager.instance_id||*session!=status.lol.session_id);
  let mut seq=if initial{0}else{self.v3_cursor.as_ref().ok_or("CURSOR_MISSING")?.2};let mut records=Vec::new();
  for _ in 0..32{
   let response=self.local.get(format!("{base}/api/events")).query(&[("after_seq",seq.to_string()),("session_id",status.lol.session_id.to_string()),("limit","200".into()),("include_historical","1".into()),("wait_ms","0".into())]).send().await.map_err(|_|"EVENTS_CONNECT_FAILED")?.error_for_status().map_err(|_|"EVENTS_HTTP_FAILED")?.json::<Value>().await.map_err(|_|"EVENTS_INVALID_JSON")?;
   if response["ok"]!=true||response["session_changed"]!=false||response["manager_instance_id"].as_str()!=Some(status.manager.instance_id.as_str())||response["session_id"].as_u64()!=Some(status.lol.session_id){return Err("EVENTS_SESSION_MISMATCH".into());}
   if response["overflowed"]==true{self.v3_cursor=None;return Err("EVENTS_OVERFLOW_RESYNC".into());}
   let events=response["events"].as_array().ok_or("EVENTS_MISSING_ARRAY")?;let mut previous=seq;
   for record in events{
    let n=record["seq"].as_u64().ok_or("EVENTS_INVALID_SEQUENCE")?;
    if n<=previous||record["session_id"].as_u64()!=Some(status.lol.session_id)||!record["event"].is_object(){return Err("EVENTS_INVALID_RECORD".into());}
    previous=n;let mut row=record.clone();
    if initial{
     let fresh=record["event"]["EventTime"].as_f64().zip(status.lol.game_time).is_some_and(|(t,now)|now>=t&&now-t<=3.);
     if !fresh{row["historical"]=json!(true);}
    }
    records.push(row);
   }
   seq=previous;
   if events.is_empty()||seq>=response["newest_available_seq"].as_u64().ok_or("EVENTS_MISSING_CURSOR")?{
    self.v3_cursor=Some((status.manager.instance_id.clone(),status.lol.session_id,seq));
    return Ok(crate::v3_context::Extras{economy,records,initial});
   }
  }
  Err("EVENTS_PAGE_LIMIT".into())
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
   if initial&&e["EventName"]!="GameEnd"&&e["EventName"]!="GameStart"{continue;}
   if !fresh{continue;}
   let mut v=normalize(e,data);v["history"]=json!(events.iter().filter(|old|old["EventID"].as_u64().is_some_and(|n|n<=id)).collect::<Vec<_>>());out.push(v);
  }
  out
 }
}
fn names(p:&Value)->Vec<&str>{["riotId","summonerName","riotIdGameName"].iter().filter_map(|k|p[*k].as_str()).filter(|s|!s.is_empty()).collect()}
fn player<'a>(players:&'a [Value],name:&str)->Option<&'a Value>{
 let exact:Vec<_>=players.iter().filter(|p|names(p).iter().any(|n|n.eq_ignore_ascii_case(name))).collect();
 if exact.len()==1{return exact.first().copied();}
 None
}
fn team(s:&str)->Option<&'static str>{match s.to_ascii_uppercase().as_str(){"ORDER"|"TORDER"|"T1"|"T100"|"100"=>Some("ORDER"),"CHAOS"|"TCHAOS"|"T2"|"T200"|"200"=>Some("CHAOS"),_=>None}}
fn owner_team(s:&str)->Option<&'static str>{let mut parts=s.split('_');parts.next()?;team(parts.next()?)}
fn side(my:Option<&str>,other:Option<&str>)->Option<&'static str>{Some(if my?==other?{"ally"}else{"enemy"})}
fn normalize(e:&Value,data:&Value)->Value{
 let active=&data["activePlayer"];let event_name=e["EventName"].as_str().unwrap_or("");
 let players=data["allPlayers"].as_array().map(Vec::as_slice).unwrap_or(&[]);
 let active_names=names(active);
 let me=active_names.iter().find_map(|n|player(players,n));
 let my_team=me.and_then(|p|p["team"].as_str()).and_then(team);
 let is_self=|n:&str|->Option<bool>{if active_names.is_empty(){None}else if active_names.iter().any(|a|a.eq_ignore_ascii_case(n)){Some(true)}else if let (Some(p),Some(me))=(player(players,n),me){Some(std::ptr::eq(p,me))}else if me.is_some(){player(players,n).map(|_|false)}else{Some(false)}};
 let actor=if event_name=="FirstBlood"{e["Recipient"].as_str()}else{e["KillerName"].as_str()};
 let mut v=json!({"event":e,"game":data["gameData"],"active_player":active});
 if let Some(k)=actor{
  if let Some(own)=is_self(k){v["killer"]["is_self"]=json!(own);}
  let actor_team=player(players,k).and_then(|p|p["team"].as_str()).and_then(team);
  if let Some(s)=side(my_team,actor_team){v["killer"]["side"]=json!(s);v["killer"]["relation"]=json!(if is_self(k)==Some(true){"self"}else if s=="ally"{"teammate"}else{"enemy"});}
 }
 if event_name=="ChampionKill"{
  if let Some(n)=e["VictimName"].as_str(){if let Some(x)=is_self(n){v["victim"]["is_self"]=json!(x);}}
  if let Some(assists)=e["Assisters"].as_array(){v["kill"]["is_solo"]=json!(assists.is_empty());if !active_names.is_empty(){v["kill"]["self_assist"]=json!(assists.iter().filter_map(Value::as_str).any(|n|is_self(n)==Some(true)));}}
 }
 if let Some(s)=e["AcingTeam"].as_str().and_then(team).and_then(|t|side(my_team,Some(t))){v["ace"]["side"]=json!(s);}
 if matches!(event_name,"TurretKilled"|"InhibKilled"|"InhibRespawningSoon"|"InhibRespawned"){
  if let Some(name)=e[event_name].as_str(){
   if let Some(s)=side(my_team,owner_team(name)){v["structure"]["side"]=json!(s);}
   // Standard Summoner's Rift identifiers observed in Live Client Data.
   if event_name=="TurretKilled"{let tier=name.split('_').find_map(|p|match p{"P3"=>Some("outer"),"P2"=>Some("middle"),"P1"=>Some("inner"),"P0"|"P4"|"P5"=>Some("nexus"),_=>None});if let Some(t)=tier{v["structure"]["tier"]=json!(t);}}
  }
 }
 if let Some(t)=e["DragonType"].as_str(){v["dragon"]["type"]=json!(t.to_ascii_lowercase());}
 if let Some(stolen)=e["Stolen"].as_bool().or_else(||e["Stolen"].as_str().and_then(|s|match s.to_ascii_lowercase().as_str(){"true"=>Some(true),"false"=>Some(false),_=>None})){v["objective"]["stolen"]=json!(stolen);}
 if let Some(r)=e["Result"].as_str(){v["result"]=json!(r.to_ascii_lowercase());}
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

#[cfg(test)]mod official_tests{use super::*;#[test]fn official_normalized_fields(){let d=json!({"activePlayer":{"riotId":"me#1"},"allPlayers":[{"riotId":"me#1","riotIdGameName":"me","team":"ORDER"},{"riotId":"ally#1","riotIdGameName":"ally","team":"ORDER"},{"riotId":"enemy#1","riotIdGameName":"enemy","team":"CHAOS"}]});let v=normalize(&json!({"EventName":"ChampionKill","KillerName":"ally","VictimName":"enemy","Assisters":["me"]}),&d);assert_eq!(v["killer"]["relation"],"teammate");assert_eq!(v["kill"]["self_assist"],true);let v=normalize(&json!({"EventName":"DragonKill","KillerName":"me","DragonType":"Fire","Stolen":"True"}),&d);assert_eq!(v["dragon"]["type"],"fire");assert_eq!(v["objective"]["stolen"],true);assert_eq!(v["killer"]["side"],"ally");let v=normalize(&json!({"EventName":"TurretKilled","TurretKilled":"Turret_TChaos_L1_P2_123"}),&d);assert_eq!(v["structure"]["side"],"enemy");assert_eq!(v["structure"]["tier"],"middle");}}
