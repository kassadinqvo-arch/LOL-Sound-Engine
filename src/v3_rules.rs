//! V3 ordered rule execution primitives. The caller owns playback admission, clocks
//! and session identity. Never evaluate Python, arbitrary code, or filesystem paths here.
use serde_json::{json,Value};
use crate::expressions::evaluate;
use crate::rule_inspect::lookup;
fn val(doc:&Value,ctx:&Value,x:&Value)->Result<Value,String>{evaluate(doc,ctx,x).ok_or_else(||"unknown expression".into())}
fn yes(doc:&Value,ctx:&Value,x:&Value)->bool{evaluate(doc,ctx,x).and_then(|v|v.as_bool())==Some(true)}
fn number(doc:&Value,ctx:&Value,x:&Value)->Option<f64>{evaluate(doc,ctx,x)?.as_f64().filter(|n|n.is_finite())}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Admission{Play,Handoff,Drop}
/// V3 first decisive metric is authoritative; missing required data is NOT zero.
pub fn level4_allowed(doc:&Value,ctx:&Value)->bool{
 let r=&doc["priority_rules"]["level4"];
 let incoming=ctx["incoming"]["id"].as_str().unwrap_or("");
 let owner=ctx["main"]["event_id"].as_str().unwrap_or("");
 if incoming==owner||!r["required_pair"].as_array().is_some_and(|a|a.iter().any(|x|x==incoming)&&a.iter().any(|x|x==owner))||!yes(doc,ctx,&r["ready"]){return false;}
 let Some(side)=r["new_side"][incoming].as_str()else{return false};
 let Some(rows)=r["ordered_first_decisive"].as_array()else{return false};
 for row in rows{
  if let Some(required)=row["requires"].as_str(){if ctx["economy"][required]!=true{return false;}}
  let Some(metric)=row["metric"].as_str()else{return false};
  let Some(a)=ctx["economy"]["my"][metric].as_f64().filter(|n|n.is_finite()&&*n>=0.)else{return false};
  let Some(b)=ctx["economy"]["enemy"][metric].as_f64().filter(|n|n.is_finite()&&*n>=0.)else{return false};
  let Some(gap)=number(doc,ctx,&row["gap"]).filter(|n|*n>=0.)else{return false};
  let diff=(a-b).abs();
  let decisive=match row["operator"].as_str(){Some(">=")=>diff>=gap,Some(">")=>diff>gap,_=>return false};
  if decisive&&a!=b{return if a>b{side=="MY"}else{side=="ENEMY"};}
 }
 false
}
/// An unresolved predicate before a later accepting rule is not silently skipped:
/// unknown locking/priority state is a hard drop rather than unsafe preemption.
pub fn admit(doc:&Value,ctx:&Value)->Admission{
 let Some(priority)=ctx["incoming"]["priority"].as_f64().filter(|p|p.is_finite()&&(1.0..=7.0).contains(p))else{return Admission::Drop};
 let mut c=ctx.clone();c["incoming"]["priority"]=json!(priority);c["level4"]["allow"]=json!(level4_allowed(doc,ctx));
 let Some(rows)=doc["priority_rules"]["admission_order"].as_array()else{return Admission::Drop};
 for r in rows{
  match evaluate(doc,&c,&r["when"]).and_then(|v|v.as_bool()){
   Some(false)=>continue,None=>return Admission::Drop,
   Some(true)=>return match r["result"].as_str(){Some("play")=>Admission::Play,Some("handoff")=>Admission::Handoff,_=>Admission::Drop}
  }
 }Admission::Drop
}
pub fn priority(doc:&Value,ctx:&Value,id:&str)->Option<f64>{
 let event=&doc["events"][id];if event["enabled"]!=true||event["channel"]!="main"{return None;}
 number(doc,ctx,&event["priority"]).filter(|p|(1.0..=7.0).contains(p))
}
pub fn exception_candidate(doc:&Value,ctx:&Value,role:&str)->Option<String>{
 let rules=&doc["exception_rules"];if !yes(doc,ctx,&rules["common_gate"]){return None;}
 let r=&rules[role];
 if role=="self"{
  if ctx["locks"]["baron_pending"]!=false||ctx["player"]["champion_ready"]!=true{return None;}
  let mut row=None;for candidate in r["first_match"].as_array()?{match evaluate(doc,ctx,&candidate["when"]).and_then(|v|v.as_bool()){Some(true)=>{row=Some(candidate);break;},Some(false)=>{},None=>return None}}let row=row?;
  if !yes(doc,ctx,&row["require"]){return None;}
  return row["candidate"].as_str().map(str::to_owned);
 }
 if role!="teammate"{return None;}
 let blocked=crate::rule_inspect::resolve(doc,&r["blocked_main"]).ok()?.as_array()?;
 let owner=ctx["main"]["event_id"].as_str()?;let key=ctx["main"]["sound_key"].as_str()?;
 if blocked.iter().any(|x|x==owner){return None;}
 let maps=r["safe_zone_order"].as_array()?;
 let mut seconds=None;
 for m in maps{if m.get("ref").is_some(){let raw=crate::rule_inspect::resolve(doc,m).ok()?;let k=if seconds.is_none()&&m["ref"].as_str()?.ends_with("_BY_SOUND"){key}else{owner};if let Some(x)=raw.get(k){seconds=x.as_f64();break;}}else if let Some(field)=m["profile_field"].as_str(){seconds=ctx["main"]["profile"][field].as_f64().map(|v|v/1000.).or_else(||m["missing_default"].as_f64());break;}}
 let mut c=ctx.clone();c["main"]["exception_safe_zone"]=json!(seconds?);
 if !yes(doc,&c,&r["require"]){return None;}
 let baron_key=lookup(doc,"parameters.kill.BARON_EVEN_01_SOUND_KEY")?.as_str()?;
 if key==baron_key&&!yes(doc,&c,&r["baron01_extra"]){return None;}
 let class=ctx["event"]["actor_category"].as_str()?;
 crate::rule_inspect::resolve(doc,&r["classification"]).ok()?.get(class)?.get("event_type")?.as_str().map(str::to_owned)
}
pub fn select_first(doc:&Value,ctx:&Value,r:&Value)->Result<Value,String>{
 if !yes(doc,ctx,&r["gate"]){return Ok(Value::Null);}
 let rows=r["first_match"].as_array().ok_or("missing first_match")?;
 for row in rows{match evaluate(doc,ctx,&row["when"]).and_then(|v|v.as_bool()){Some(true)=>return Ok(row["select"].clone()),Some(false)=>{},None=>return Ok(Value::Null)}}
 Ok(r["default"].clone())
}
fn set_path(ctx:&mut Value,path:&str,value:Value)->Result<(),String>{
 let parts:Vec<_>=path.split('.').collect();
 // Only local state/context keys may be written by rule actions.
 if !matches!(parts.first().copied(),Some("state"|"baron"))||parts.len()>12||parts.iter().any(|s|s.is_empty()){return Err("invalid write target".into());}
 let mut at=ctx;for k in &parts[..parts.len()-1]{if at.is_null(){*at=json!({});}if !at.is_object(){return Err("non-object write target".into());}at=&mut at[*k];}
 if at.is_null(){*at=json!({});}if !at.is_object(){return Err("non-object write target".into());}at[parts[parts.len()-1]]=value;Ok(())
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct Candidate{pub id:String,pub channel:String}
#[derive(Default)]
pub struct Dispatcher{state:Value,session:Option<String>,seen:std::collections::HashSet<String>}
impl Dispatcher{
 pub fn state(&self)->&Value{&self.state}
 pub fn reset(&mut self,doc:&Value,session:&str)->Result<(),String>{
  let s=doc["state_rules"]["initial"].as_object().ok_or("missing initial state")?;
  self.state=Value::Object(s.clone());self.seen.clear();self.session=Some(session.to_owned());Ok(())
 }
 /// Transactional execution: malformed actions cannot consume event history or mutate state.
 pub fn dispatch(&mut self,doc:&Value,mut ctx:Value,session:&str,source:&str,event_key:Option<&str>,historical:bool)->Result<Vec<Candidate>,String>{
  if self.session.as_deref()!=Some(session){self.reset(doc,session)?;}
  if event_key.is_some_and(|id|self.seen.contains(id)){return Ok(vec![]);}
  if event_key.is_some()&&self.seen.len()>=100_000{return Err("event history limit".into());}
  ctx["state"]=self.state.clone();
  let mut out=Vec::new();
  if let Some(rows)=doc["dispatch_rules"][source]["ordered"].as_array(){execute(doc,&mut ctx,rows,historical,&mut out,0,&mut 8192)?;}
  self.state=ctx["state"].clone();
  if let Some(key)=event_key{self.seen.insert(key.to_owned());}
  Ok(out)
 }
}
fn request(doc:&Value,id:&str,history:bool,out:&mut Vec<Candidate>)->Result<(),String>{
 let e=doc["events"].get(id).ok_or("unknown candidate event")?;
 let channel=e["channel"].as_str().filter(|x|matches!(*x,"main"|"exception")).ok_or("invalid event channel")?;
 if !history&&e["enabled"]==true{out.push(Candidate{id:id.into(),channel:channel.into()});}Ok(())
}
fn execute(doc:&Value,ctx:&mut Value,rows:&[Value],history:bool,out:&mut Vec<Candidate>,depth:usize,budget:&mut usize)->Result<bool,String>{
 if depth>32{return Err("action depth".into());}
 for r in rows{
  if *budget==0{return Err("action budget".into());}*budget-=1;
  if let Some(cond)=r.get("if"){
   let branch=match evaluate(doc,ctx,cond).and_then(|v|v.as_bool()){Some(true)=>r.get("then"),Some(false)=>r.get("else"),None=>None};
   if let Some(rows)=branch{if execute(doc,ctx,rows.as_array().ok_or("branch not array")?,history,out,depth+1,budget)?{return Ok(true);}}
   continue;
  }
  match r["action"].as_str().ok_or("missing action")?{
   "return"=>return Ok(true),
   "request_event"=>request(doc,r["event"].as_str().ok_or("missing event")?,history,out)?,
   "evaluate_exception"=>{if !history{if let Some(id)=exception_candidate(doc,ctx,r["role"].as_str().ok_or("missing role")?){request(doc,&id,false,out)?;}}},
   "emit_once"=>{if history{continue;}let flag=r["flag"].as_str().ok_or("missing flag")?;if ctx["state"][flag]==false{
    if r["consume_before_admission"]!=true{return Err("unsupported commit policy".into());}
    set_path(ctx,&format!("state.{flag}"),json!(true))?;request(doc,r["event"].as_str().ok_or("missing event")?,false,out)?;
   }},
   "set"=>{let target=r["target"].as_str().ok_or("missing target")?;if history&&!matches!(target,"state.last_own_inhibitor_lost"|"state.soul_time"){continue;}let value=val(doc,ctx,&r["value"])?;set_path(ctx,target,value)?;},
   "set_indexed"=>{let target=r["target"].as_str().ok_or("missing target")?;let keys=r["keys"].as_array().ok_or("missing keys")?;
    let mut path=target.to_owned();let mut ks=Vec::new();for k in keys{let key=val(doc,ctx,k)?;let k=key.as_str().filter(|s|!s.is_empty()&&!s.contains('.')).ok_or("invalid key")?;path.push('.');path.push_str(k);ks.push(k.to_owned());}
    let value=val(doc,ctx,&r["value"])?;set_path(ctx,&path,value)?;
    if target=="state.nexus_down_until"&&ks.len()==2{ctx["nexus"]["owner"]=ctx["state"]["nexus_down_until"][&ks[0]].clone();}
   },
   "increment_indexed"=>{let target=r["target"].as_str().ok_or("missing target")?;let key=val(doc,ctx,&r["key"]).ok();let Some(k)=key.as_ref().and_then(Value::as_str).filter(|s|matches!(*s,"ORDER"|"CHAOS"))else{ctx["state"]["objective_tracking_incomplete"]=json!(true);continue;};
    let path=format!("{target}.{k}");let n=lookup(ctx,&path).and_then(Value::as_u64).ok_or("unknown counter")?.saturating_add(1);set_path(ctx,&path,json!(n))?;ctx["soul_count_for_actor_team"]=json!(n);
   },
   "advance_streak"=>{if history{continue;}let t=ctx["event"]["time"].as_f64().ok_or("unknown time")?;
    ctx["last_my_kill_game_time"]=ctx["state"]["last_my_kill"].clone();ctx["event_time"]=json!(t);ctx["window_seconds"]=val(doc,ctx,&r["window"])?;
    let same=ctx["state"]["last_my_kill"].is_number()&&yes(doc,ctx,&r["same_streak"]);
    let n=if same{ctx["state"]["local_streak"].as_u64().unwrap_or(0).saturating_add(1)}else{1};
    if !same&&r["reset_consumed_on_new_streak"]==true{ctx["state"]["triple_consumed"]=json!(false);}
    ctx["state"]["local_streak"]=json!(n);ctx["state"]["last_my_kill"]=json!(t);
   },
   "select_first"=>{let rules=crate::rule_inspect::resolve(doc,&r["rules"])?;let selected=select_first(doc,ctx,rules)?;set_path(ctx,r["result"].as_str().ok_or("missing result")?,selected)?;},
   "schedule_elder_cycle"=>{let timer=&doc["timers"]["elder_cycle"];let at=val(doc,ctx,&r["at"])?;ctx["cycle"]["event_time"]=at;
    let warning=val(doc,ctx,&timer["warning_at"])?;let spawn=val(doc,ctx,&timer["spawn_at"])?;
    ctx["state"]["elder_warning_at"]=warning;ctx["state"]["elder_spawn_at"]=spawn;
    for flag in timer["reset_flags"].as_array().ok_or("missing reset flags")?{let k=flag.as_str().ok_or("invalid flag")?;ctx["state"][k]=json!(false);}
   },
   x=>return Err(format!("unsupported V3 action: {x}"))
  }
 }Ok(false)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn decimal_and_lock_admission(){
  let doc=json!({"priority_rules":{"admission_order":[{"when":{"var":"locks.blocked"},"result":"drop"},{"when":{"op":"not","args":[{"var":"main.active"}]},"result":"play"},{"when":{"op":"gt","args":[{"var":"incoming.priority"},{"var":"main.priority"}]},"result":"handoff"}]}});
  let mut c=json!({"locks":{"blocked":false},"incoming":{"priority":4.25},"main":{"active":true,"priority":4}});
  assert_eq!(admit(&doc,&c),Admission::Handoff);
  c["incoming"]["priority"]=json!(4.0);assert_eq!(admit(&doc,&c),Admission::Drop);
  c["incoming"]["priority"]=json!(6.5);c["locks"]["blocked"]=json!(true);assert_eq!(admit(&doc,&c),Admission::Drop);
  c["locks"].as_object_mut().unwrap().clear();assert_eq!(admit(&doc,&c),Admission::Drop);
 }
 #[test]fn first_decisive_and_incomplete(){
  let d=json!({"priority_rules":{"level4":{"required_pair":["A","B"],"new_side":{"A":"MY"},"ready":true,"ordered_first_decisive":[{"metric":"items","operator":">=","gap":5},{"metric":"turrets","operator":">=","gap":2,"requires":"tower_tracking_complete"}]}}});
  let mut c=json!({"incoming":{"id":"A"},"main":{"event_id":"B"},"economy":{"my":{"items":20,"turrets":1},"enemy":{"items":10,"turrets":5},"tower_tracking_complete":true}});
  assert!(level4_allowed(&d,&c));c["economy"]["my"]["items"]=json!(12);assert!(!level4_allowed(&d,&c));c["economy"]["my"]["turrets"]=json!(8);assert!(level4_allowed(&d,&c));c["economy"]["tower_tracking_complete"]=json!(false);assert!(!level4_allowed(&d,&c));
 }
 #[test]fn action_dedupe_reset_and_unknown(){
  let d=json!({"state_rules":{"initial":{"once":false}},"events":{"A":{"enabled":true,"channel":"main"}},"dispatch_rules":{"X":{"ordered":[{"if":{"var":"event.ready"},"then":[{"action":"emit_once","flag":"once","event":"A","consume_before_admission":true}]}]}}});
  let mut s=Dispatcher::default();
  assert!(s.dispatch(&d,json!({}),"1","X",Some("1"),false).unwrap().is_empty());
  assert_eq!(s.dispatch(&d,json!({"event":{"ready":true}}),"1","X",Some("2"),false).unwrap().len(),1);
  assert!(s.dispatch(&d,json!({"event":{"ready":true}}),"1","X",Some("2"),false).unwrap().is_empty());
  assert!(s.dispatch(&d,json!({"event":{"ready":true}}),"2","X",Some("1"),true).unwrap().is_empty());
  assert_eq!(s.dispatch(&d,json!({"event":{"ready":true}}),"2","X",Some("2"),false).unwrap().len(),1);
 }
}
