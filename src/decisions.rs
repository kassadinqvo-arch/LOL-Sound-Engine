//! Generic one-shot numeric decisions evaluated from raw Live Client Data.
//! The document supplies readiness, timing and thresholds. No named audio policy here.
use serde_json::{Value,json};
use std::collections::{HashMap,HashSet};
use crate::catalog::Catalog;
fn norm(v:&Value)->String{v.as_str().unwrap_or("").split('#').next().unwrap_or("").trim().to_lowercase()}
fn number(v:&Value,default:f64)->f64{v.as_f64().or_else(||v.as_str()?.parse().ok()).filter(|v|v.is_finite()).unwrap_or(default)}
fn team_state()->Value{json!({"player_count":0,"inventory_player_count":0,"inventory_api_value":0.0,"creep_score":0,"kills":0,"deaths":0,"assists":0,"turret_kills":0,"elemental_dragon_kills":0,"dragon_kills":0,"baron_kills":0,"inhibitor_kills":0,"champion_kill_events":0,"champion_kill_with_assist_events":0})}
fn add(v:&mut Value,key:&str,n:f64){v[key]=json!(number(&v[key],0.0)+n);}
fn context(data:&Value)->Option<Value>{
 let clock=data["gameData"]["gameTime"].as_f64().filter(|n|n.is_finite()&&*n>=0.)?;
 let players=data["allPlayers"].as_array()?;let history=data["events"]["Events"].as_array()?;
 let mut teams=json!({"ORDER":team_state(),"CHAOS":team_state()});
 let mut names=HashMap::new();
 for p in players{
  let team=p["team"].as_str().unwrap_or("").to_ascii_uppercase();if !matches!(team.as_str(),"ORDER"|"CHAOS"){continue;}
  for field in ["summonerName","riotIdGameName","gameName","riotId"]{let n=norm(&p[field]);if !n.is_empty(){names.insert(n,team.clone());}}
  let t=&mut teams[&team];add(t,"player_count",1.);
  for (dst,src) in [("creep_score","creepScore"),("kills","kills"),("deaths","deaths"),("assists","assists")]{add(t,dst,number(&p["scores"][src],0.).trunc());}
  if let Some(items)=p["items"].as_array(){add(t,"inventory_player_count",1.);let total: f64=items.iter().filter(|x|x.is_object()).map(|i|{let count=number(&i["count"],1.);number(&i["price"],0.).max(0.)*if count<=0.{1.}else{count}}).sum();add(t,"inventory_api_value",total);}
 }
 let mut seen=HashSet::new();
 for e in history{
  if let Some(id)=e["EventID"].as_u64(){if !seen.insert(id){continue;}}
  let name=e["EventName"].as_str().unwrap_or("");
  let mut team=names.get(&norm(&e["KillerName"])).cloned();
  if team.is_none(){if let Some(a)=e["Assisters"].as_array(){let ts:HashSet<_>=a.iter().filter_map(|n|names.get(&norm(n))).collect();if ts.len()==1{team=ts.into_iter().next().cloned();}}}
  if name=="TurretKilled"{let code=e["TurretKilled"].as_str().unwrap_or("").to_ascii_uppercase();if code.contains("ORDER"){team=Some("CHAOS".into());}else if code.contains("CHAOS"){team=Some("ORDER".into());}}
  let Some(team)=team else{continue};let t=&mut teams[&team];
  match name{"TurretKilled"=>add(t,"turret_kills",1.),"InhibKilled"=>add(t,"inhibitor_kills",1.),"BaronKill"=>add(t,"baron_kills",1.),"ChampionKill"=>{add(t,"champion_kill_events",1.);if e["Assisters"].as_array().is_some_and(|a|!a.is_empty()){add(t,"champion_kill_with_assist_events",1.);}},"DragonKill"=>{add(t,"dragon_kills",1.);let typ=e["DragonType"].as_str().unwrap_or("").trim().to_lowercase();if !typ.is_empty()&&!typ.contains("elder")&&!typ.contains("baron"){add(t,"elemental_dragon_kills",1.);}},_=>{}}
 }
 let gap=|k:&str|(number(&teams["ORDER"][k],0.)-number(&teams["CHAOS"][k],0.)).abs();
 let economy=json!({"inventory_value_gap":gap("inventory_api_value"),"elemental_dragon_gap":gap("elemental_dragon_kills"),"turret_gap":gap("turret_kills"),"teams":teams,"game_time":clock});
 Some(json!({"economy":economy,"game":data["gameData"],"active_player":data["activePlayer"],"history":history}))
}
#[derive(Default)]pub struct Decisions{session:Option<String>,done:HashSet<String>}
impl Decisions{
 pub fn observe(&mut self,c:&Catalog,data:&Value,session:&str)->Vec<Value>{
  if self.session.as_deref()!=Some(session){self.session=Some(session.into());self.done.clear();}
  let clock=number(&data["gameData"]["gameTime"],-1.);
  if !c.decisions.iter().any(|(id,d)|!self.done.contains(id)&&clock>=d.at.0 as f64/1000.){return vec![];}
  let Some(ctx)=context(data)else{return vec![]};let mut out=vec![];
  for (id,d) in &c.decisions{
   if self.done.contains(id)||clock<d.at.0 as f64/1000.||!d.ready.iter().all(|r|crate::rules::evaluate(r,&ctx)==Some(true)){continue;}
   let checks:Option<serde_json::Map<String,Value>>=d.conditions.iter().map(|(k,p)|crate::rules::evaluate(p,&ctx).map(|v|(k.clone(),json!(v)))).collect();
   let Some(checks)=checks else{continue};
   let result=checks.values().all(|v|v==true);
   self.done.insert(id.clone());
   let mut v=ctx.clone();v["event"]=json!({"EventName":"Decision","EventTime":clock});v["decision"]=json!({"id":id,"result":result,"conditions":checks});out.push(v);
  }out
 }
}
#[cfg(test)]mod tests{use super::*;#[test]fn snapshot_false_is_final_and_new_match_resets(){let c=Catalog::parse(r#"{"events":{},"decisions":{"TEST":{"at":"1560s","ready":[{"field":"economy.teams.ORDER.player_count","operator":">=","value":1},{"field":"economy.teams.CHAOS.player_count","operator":">=","value":1}],"conditions":{"gap":{"field":"economy.inventory_value_gap","operator":"<=","value":1500}}}}}"#).unwrap();let mut data=json!({"gameData":{"gameTime":1559},"allPlayers":[{"team":"ORDER","items":[{"price":2000,"count":2}]},{"team":"CHAOS","items":[]}],"events":{"Events":[]}});let mut d=Decisions::default();assert!(d.observe(&c,&data,"one").is_empty());data["gameData"]["gameTime"]=json!(1560);let result=d.observe(&c,&data,"one");assert_eq!(result[0]["decision"]["result"],false);data["allPlayers"][0]["items"]=json!([]);assert!(d.observe(&c,&data,"one").is_empty());assert_eq!(d.observe(&c,&data,"two")[0]["decision"]["result"],true);}}
