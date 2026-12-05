//! Convert verified game and manager observations to the V3 runtime contract.
use serde_json::{json,Value};
use crate::{background::ApiStatus,expressions::evaluate};
use std::collections::HashSet;
pub struct Extras{pub economy:Value,pub records:Vec<Value>,pub initial:bool}
pub fn economy_identity(v:&Value,s:&ApiStatus)->bool{
 v["ok"]==true&&v["manager_instance_id"].as_str()==Some(s.manager.instance_id.as_str())&&v["session_id"].as_u64()==Some(s.lol.session_id)&&v["economy"]["session_id"].as_u64()==Some(s.lol.session_id)
}
fn known_team(s:&str)->Option<&'static str>{match s.to_ascii_uppercase().as_str(){"ORDER"|"TORDER"|"T100"|"100"=>Some("ORDER"),"CHAOS"|"TCHAOS"|"T200"|"200"=>Some("CHAOS"),_=>None}}
fn short(s:&str)->String{s.split('#').next().unwrap_or("").trim().to_lowercase()}
fn aliases(p:&Value)->Vec<String>{
 let mut a:Vec<_>=["riotId","summonerName","riotIdGameName","gameName"].iter().filter_map(|k|p[*k].as_str()).filter(|s|!s.trim().is_empty()).map(|s|s.trim().to_lowercase()).collect();
 if let (Some(n),Some(t))=(p["riotIdGameName"].as_str(),p["riotIdTagLine"].as_str()){a.push(format!("{n}#{t}").to_lowercase());}a
}
fn unique<'a>(players:&'a [Value],name:&str)->Option<&'a Value>{
 let name=name.trim().to_lowercase();if name.is_empty(){return None;}
 let exact:Vec<_>=players.iter().filter(|p|aliases(p).iter().any(|a|a==&name)).collect();
 let fallback:Vec<_>=players.iter().filter(|p|{let a=aliases(p);a.iter().any(|x|short(x)==short(&name))&&(!name.contains('#')||!a.iter().any(|x|x.contains('#')))}).collect();
 let found=if name.contains('#')&&!exact.is_empty(){exact}else if name.contains('#'){fallback}else{fallback};if found.len()==1{found.first().copied()}else{None}
}
fn champion_key(s:&str)->String{
 let n=s.trim().to_lowercase();let n=n.strip_prefix("game_character_displayname_").unwrap_or(&n);
 n.chars().filter(|c|c.is_alphanumeric()).collect()
}
fn champion_row<'a>(doc:&'a Value,s:&str)->Option<&'a Value>{
 let k=champion_key(s);if k.is_empty(){return None;}
 let hits:Vec<_>=doc["champion_gender"].as_array()?.iter().filter(|row|["Id","Name_EN","Name_ZH","Name"].iter().any(|field|row[*field].as_str().is_some_and(|n|champion_key(n)==k))).collect();
 if hits.len()==1{hits.first().copied()}else{None}
}
fn profile(doc:&Value,p:Option<&Value>)->Option<(bool,Option<String>)>{
 let p=p?;let mut id=None;let mut gender=None;
 for k in ["rawChampionName","championName","champion"]{if let Some(s)=p[k].as_str().filter(|s|!s.is_empty()){
  let row=champion_row(doc,s);
  if k=="rawChampionName"&&row.is_none(){return None;}
  if let Some(row)=row{
   let key=row["Id"].as_str()?;if id.is_some_and(|old|old!=key){return None;}
   id=Some(key);gender=row["Gender"].as_str();
  }
 }}
 let id=id?;let female=match gender?.to_ascii_lowercase().as_str(){"female"=>true,"male"|"other"=>false,_=>return None};
 let mut category=None;if let Some(groups)=doc["champions"].as_object(){for (k,rows) in groups{if rows.as_array().is_some_and(|a|a.iter().any(|r|r["Id"].as_str()==Some(id))){if category.is_some(){return None;}category=Some(k.clone());}}}
 Some((female,category))
}
fn team_of(p:Option<&Value>)->Option<&'static str>{known_team(p?["team"].as_str()?)}
fn actor_team(players:&[Value],raw:&Value)->Option<&'static str>{
 let actor=raw["KillerName"].as_str().and_then(|s|unique(players,s));
 if let Some(t)=team_of(actor){return Some(t);}
 let teams:HashSet<_>=raw["Assisters"].as_array()?.iter().filter_map(Value::as_str).filter_map(|s|team_of(unique(players,s))).collect();
 if teams.len()==1{teams.into_iter().next()}else{None}
}
fn owner(raw:&Value)->Option<&'static str>{let name=raw["EventName"].as_str()?;let code=raw[name].as_str()?;known_team(code.split('_').nth(1)?)}
fn same(p:Option<&Value>,q:Option<&Value>)->bool{p.zip(q).is_some_and(|(a,b)|std::ptr::eq(a,b))}
fn finite(v:&Value)->Option<f64>{v.as_f64().filter(|n|n.is_finite()&&*n>=0.)}
fn diff(ctx:&Value,field:&str,absolute:bool)->Option<f64>{let a=finite(&ctx["economy"]["my"][field])?;let b=finite(&ctx["economy"]["enemy"][field])?;Some(if absolute{(a-b).abs()}else{b-a})}
fn test(doc:&Value,ctx:&Value,v:&Value)->Option<bool>{evaluate(doc,ctx,v)?.as_bool()}
fn all(doc:&Value,ctx:&Value,v:&Value)->Option<bool>{let mut unknown=false;for r in v.as_array()?{match test(doc,ctx,r){Some(false)=>return Some(false),Some(true)=>{},None=>unknown=true}}if unknown{None}else{Some(true)}}
fn ref_value<'a>(doc:&'a Value,v:&'a Value)->Option<&'a Value>{crate::rule_inspect::resolve(doc,v).ok()}
fn condition(doc:&Value,ctx:&Value,kind:&str)->Value{
 let r=&doc["conditions"][kind];let abs=kind=="team_even";let mut c=ctx.clone();
 let invalid=json!({"valid":false,"active":false});
 if !abs{let Some(t)=finite(&ctx["event"]["time"]).or_else(||finite(&ctx["clock"]["game_time"]))else{return invalid};let Some(before)=ref_value(doc,&r["before"]).and_then(finite)else{return invalid};if t<before{return r["before_result"].clone();}
  let Some(brackets)=ref_value(doc,&r["select_bracket"]).and_then(Value::as_object)else{return invalid};
  let mut matching=brackets.values().filter(|b|finite(&b["start"]).is_some_and(|n|t>=n)&&(b["end"].is_null()||finite(&b["end"]).is_some_and(|n|t<n)));
  let Some(b)=matching.next()else{return invalid};if matching.next().is_some(){return invalid;}c["threshold"]=b.clone();
 }else{
  if let Some(p)=doc["parameters"]["trigger"].as_object(){for (k,v) in p{if k.starts_with("EVEN_GAME_"){c[k]=v.clone();}}}
 }
 if ctx["economy"]["tower_tracking_complete"]!=true||ctx["economy"]["dragon_tracking_complete"]!=true||test(doc,&c,&r["ready"])!=Some(true){return invalid;}
 for (k,f) in [("tower","turret_kills"),("turret","turret_kills"),("dragon","elemental_dragon_kills"),("elemental_dragon","elemental_dragon_kills"),("item_value","inventory_api_value"),("cs","creep_score"),("kills","kills")]{if let Some(n)=diff(ctx,f,abs){c["diffs"][k]=json!(n);}else{return invalid;}}
 match all(doc,&c,&r["all"]){Some(b)=>json!({"valid":true,"active":b}),None=>invalid}
}
/// Only confirmed identity, known objectives, and a same-session economy snapshot
/// can pass rules. Missing fields remain missing/null and are not silently zero.
pub fn build(doc:&Value,data:&Value,status:&ApiStatus,economy:Option<&Value>,raw:&Value)->Value{
 let players=data["allPlayers"].as_array().map(Vec::as_slice).unwrap_or(&[]);
 let active=&data["activePlayer"];
 let me=active["riotId"].as_str().or_else(||active["summonerName"].as_str()).or_else(||active["riotIdGameName"].as_str()).and_then(|n|unique(players,n));
 let my=team_of(me);let enemy=my.map(|s|if s=="ORDER"{"CHAOS"}else{"ORDER"});
 let actor=raw["KillerName"].as_str().or_else(||raw["Recipient"].as_str()).and_then(|s|unique(players,s));
 let at=actor_team(players,raw);let name=raw["EventName"].as_str().unwrap_or("");
 let relation=if same(actor,me){"self"}else if actor.is_some()&&my.is_some()&&team_of(actor)==my{"teammate"}else if actor.is_some()&&my.is_some()&&team_of(actor).is_some(){"enemy"}else{"unknown"};
 let own=profile(doc,me);let other=profile(doc,actor);
 let mut ctx=json!({"event":{"name":name,"time":raw["EventTime"],"id":raw["EventID"],"actor_relation":relation,"actor_known_player":actor.is_some(),"actor_team":at,"actor_category":other.and_then(|(_,c)|c),"structure_owner":owner(raw),"structure_code":raw[name],"structure_slot":raw[name].as_str().and_then(|s|s.split('_').find(|x|matches!(*x,"P4"|"P5"))),"dragon_type":raw["DragonType"].as_str().map(|s|s.trim().to_lowercase()),"kill_streak":raw["KillStreak"]},"player":{"team":my,"enemy_team":enemy,"champion_ready":own.is_some(),"is_female":own.as_ref().map(|(f,_)|*f),"champion_category":own.and_then(|(_,c)|c)},"clock":{"game_time":status.lol.game_time},"match":{"session_id":status.lol.session_id,"manager_instance_id":status.manager.instance_id}});
 if let Some(assists)=raw["Assisters"].as_array(){ctx["event"]["assisters"]=json!(assists);if me.is_some(){ctx["event"]["self_participated"]=json!(same(actor,me)||assists.iter().filter_map(Value::as_str).any(|s|same(unique(players,s),me)));}}
 if let Some(e)=economy.filter(|v|economy_identity(v,status)){
  let mut ec=e["economy"].clone();ec["in_game"]=e["in_game"].clone();ec["inner_session_id"]=ec["session_id"].clone();ec["session_id"]=e["session_id"].clone();ec["manager_instance_id"]=e["manager_instance_id"].clone();
  if let Some(t)=my{ec["my"]=ec["teams"][t].clone();}if let Some(t)=enemy{ec["enemy"]=ec["teams"][t].clone();}
  let history=data["events"]["Events"].as_array();
  ec["tower_tracking_complete"]=json!(history.is_some_and(|a|a.iter().filter(|r|r["EventName"]=="TurretKilled").all(|r|owner(r).is_some())));
  ec["dragon_tracking_complete"]=json!(history.is_some_and(|a|a.iter().filter(|r|r["EventName"]=="DragonKill"&&r["DragonType"].as_str().is_none_or(|s|!s.eq_ignore_ascii_case("elder"))).all(|r|actor_team(players,r).is_some())));
  let fresh=ec["source_age_ms"].as_u64().is_some_and(|n|n<=3000)&&ec["in_game"]==true;
  if fresh{ctx["economy"]=ec;}
 }
 ctx["baron"]["snapshot_valid"]=json!(all(doc,&ctx,&doc["conditions"]["baron_snapshot_ready"]["all"])==Some(true));
 ctx["baron"]["disadvantage"]=condition(doc,&ctx,"team_disadvantage");ctx["baron"]["even"]=condition(doc,&ctx,"team_even");
 ctx
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn same_name_is_not_self(){let roster=json!([{"riotId":"same#1","team":"ORDER"},{"riotId":"same#2","team":"CHAOS"}]);let p=roster.as_array().unwrap();assert!(unique(p,"same").is_none());assert_eq!(team_of(unique(p,"same#1")),Some("ORDER"));assert!(unique(p,"same#3").is_none());}
 #[test]fn economy_session_guard(){let s=ApiStatus{manager:crate::background::Manager{instance_id:"m".into()},lol:crate::background::Lol{in_game:true,session_id:4,game_end_event_seen:false,reconnect_pending:false,game_time:Some(100.)}};let mut e=json!({"ok":true,"manager_instance_id":"m","session_id":4,"economy":{"session_id":4}});assert!(economy_identity(&e,&s));e["economy"]["session_id"]=json!(5);assert!(!economy_identity(&e,&s));}
}
