//! Declarative rules with three-valued evaluation (unknown never triggers).
use crate::catalog::{Catalog,Condition,Predicate,Trigger};
use serde_json::{Value,json};
use std::{collections::HashMap,time::{Duration,Instant}};
fn field<'a>(v:&'a Value,name:&str)->Option<&'a Value>{
 if name=="game.time"{return v.get("game")?.get("gameTime").filter(|v|!v.is_null());}
 name.split('.').try_fold(v,|v,key|v.get(key)).filter(|v|!v.is_null())
}
fn num(v:&Value)->Option<f64>{v.as_f64().or_else(||v.as_str()?.strip_suffix('s')?.parse::<f64>().ok()).filter(|n|n.is_finite())}
pub(crate) fn evaluate(c:&Condition,v:&Value)->Option<bool>{
 let actual=field(v,&c.field)?;
 match c.operator.as_str(){
 "equals"|"=="=>Some(actual==&c.value||num(actual).zip(num(&c.value)).is_some_and(|(a,b)|a==b)),
 "not_equals"|"!="=>Some(actual!=&c.value&&!num(actual).zip(num(&c.value)).is_some_and(|(a,b)|a==b)),
 "contains"=>match actual{Value::Array(a)=>Some(a.contains(&c.value)),Value::String(s)=>Some(s.contains(c.value.as_str()?)),_=>None},
 op=>num(actual).zip(num(&c.value)).and_then(|(a,b)|Some(match op{"greater_than"|">"=>a>b,"greater_or_equal"|">="=>a>=b,"less_than"|"<"=>a<b,"less_or_equal"|"<="=>a<=b,_=>return None}))
 }
}
pub fn matches(c:&Condition,v:&Value)->bool{evaluate(c,v)==Some(true)}
fn all(xs:impl Iterator<Item=Option<bool>>)->Option<bool>{let mut unknown=false;for x in xs{match x{Some(false)=>return Some(false),None=>unknown=true,_=>{}}}if unknown{None}else{Some(true)}}
fn any(xs:impl Iterator<Item=Option<bool>>)->Option<bool>{let mut unknown=false;for x in xs{match x{Some(true)=>return Some(true),None=>unknown=true,_=>{}}}if unknown{None}else{Some(false)}}
fn predicate(p:&Predicate,v:&Value)->Option<bool>{match p{Predicate::Leaf(c)=>evaluate(c,v),Predicate::All(g)=>all(g.all.iter().map(|p|predicate(p,v))),Predicate::Any(g)=>any(g.any.iter().map(|p|predicate(p,v))),Predicate::Not(g)=>predicate(&g.not,v).map(|x|!x)}}
fn window_matches(w:&crate::catalog::EventWindow,v:&Value)->bool{
 let Some(now)=v["event"]["EventTime"].as_f64().filter(|t|t.is_finite())else{return false;};
 let Some(history)=v["history"].as_array()else{return false;};
 let mut seen=std::collections::HashSet::new();
 let count=history.iter().filter(|e|e["EventName"].as_str()==Some(w.event.as_str())&&e["EventTime"].as_f64().is_some_and(|t|t<=now&&t>=now-w.within.0 as f64/1000.0)&&e["EventID"].as_u64().is_some_and(|id|seen.insert(id))).count();
 count>=w.min_count as usize&&w.max_count.is_none_or(|max|count<=max as usize)
}
fn trigger(t:&Trigger,v:&Value)->bool{
 if !t.windows.iter().all(|w|window_matches(w,v)){return false;}
 t.conditions.iter().all(|c|matches(c,v))&&all(t.all.iter().map(|p|predicate(p,v)))==Some(true)&&(t.any.is_empty()||any(t.any.iter().map(|p|predicate(p,v)))==Some(true))&&t.not.as_ref().is_none_or(|p|predicate(p,v)==Some(false))
}
#[derive(Default)]
pub struct Rules{last:HashMap<String,Instant>,session:Option<String>,seen:HashMap<String,u32>,accepted:HashMap<String,u32>}
impl Rules{
 pub fn candidates(&mut self,c:&Catalog,v:&Value,session:&str,now:Instant)->Vec<String>{
  if self.session.as_deref()!=Some(session){self.last.clear();self.seen.clear();self.accepted.clear();self.session=Some(session.into());}
  let Some(name)=v["event"]["EventName"].as_str()else{return vec![]};
  let n=self.seen.entry(name.into()).or_default();*n=n.saturating_add(1);
  let mut context=v.clone();
  let history_counts=v["history"].as_array().map(|history|{let mut counts=HashMap::<String,u32>::new();let mut ids=std::collections::HashSet::new();for e in history{if let (Some(id),Some(name))=(e["EventID"].as_u64(),e["EventName"].as_str()){if ids.insert(id){let n=counts.entry(name.into()).or_default();*n=n.saturating_add(1);}}}counts});
  context["counts"]=json!({"events":history_counts.as_ref().unwrap_or(&self.seen),"played":self.accepted});
  let mut list:Vec<_>=c.events.iter().filter(|(id,d)|d.enabled&&d.trigger.as_ref().is_some_and(|t|t.event==name&&trigger(t,&context)&&t.max_per_game.is_none_or(|max|self.accepted.get(*id).copied().unwrap_or(0)<max))&&!self.last.get(*id).is_some_and(|last|now.saturating_duration_since(*last)<Duration::from_millis(d.cooldown.map_or(0,|x|x.0)))).collect();
  list.sort_by(|a,b|b.1.priority.total_cmp(&a.1.priority).then(a.0.cmp(b.0)));
  // Caller tries descending priority; only consume an accepted channel.
  list.into_iter().map(|(id,_)|id.clone()).collect()
 }
 pub fn available(&self,c:&Catalog,id:&str,session:&str,now:Instant)->bool{self.session.as_deref()==Some(session)&&c.events.get(id).is_some_and(|d|d.enabled&&d.trigger.as_ref().is_some_and(|t|t.max_per_game.is_none_or(|max|self.accepted.get(id).copied().unwrap_or(0)<max))&&!self.last.get(id).is_some_and(|last|now.saturating_duration_since(*last)<Duration::from_millis(d.cooldown.map_or(0,|x|x.0))))}
 pub fn accepted(&mut self,id:&str,now:Instant){self.last.insert(id.into(),now);let n=self.accepted.entry(id.into()).or_default();*n=n.saturating_add(1);}
}
#[cfg(test)]mod tests{use super::*;use serde_json::json;
 #[test]fn missing_and_comparisons(){let mut c=Condition{field:"game.time".into(),operator:">=".into(),value:json!("120s")};assert!(matches(&c,&json!({"game":{"gameTime":121}})));c.operator="not_equals".into();assert!(!matches(&c,&json!({})));}
 #[test]fn nested_count_and_limit(){let c=Catalog::parse(r#"{"events":{"A":{"display_name":"A","priority":2,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"GameStart","max_per_game":1,"all":[{"field":"counts.events.GameStart","operator":">=","value":2},{"any":[{"field":"game.time","operator":">=","value":"120s"},{"not":{"field":"killer.is_self","operator":"==","value":false}}]}]}}}}"#).unwrap();let mut r=Rules::default();let n=Instant::now();let v=json!({"event":{"EventName":"GameStart"},"game":{"gameTime":130}});assert!(r.candidates(&c,&v,"1",n).is_empty());assert_eq!(r.candidates(&c,&v,"1",n),vec!["A"]);r.accepted("A",n);assert!(r.candidates(&c,&v,"1",n).is_empty());assert!(r.candidates(&c,&v,"2",n).is_empty());}
 #[test]fn history_windows(){let c=Catalog::parse(r#"{"events":{"A":{"display_name":"A","priority":2,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"ChampionKill","windows":[{"event":"ChampionKill","within":"10s","min_count":2}],"conditions":[{"field":"counts.events.ChampionKill","operator":">=","value":3}]}}}}"#).unwrap();let v=json!({"event":{"EventName":"ChampionKill","EventTime":20},"history":[{"EventID":1,"EventName":"ChampionKill","EventTime":1},{"EventID":2,"EventName":"ChampionKill","EventTime":15},{"EventID":3,"EventName":"ChampionKill","EventTime":20}]});assert_eq!(Rules::default().candidates(&c,&v,"1",Instant::now()),vec!["A"]);assert!(Rules::default().candidates(&c,&json!({"event":{"EventName":"ChampionKill","EventTime":20}}),"1",Instant::now()).is_empty());}
 #[test]fn negation_unknown_fails(){let p:Predicate=serde_json::from_value(json!({"not":{"field":"missing","operator":"==","value":false}})).unwrap();assert_eq!(predicate(&p,&json!({})),None);}
 #[test]fn cooldown_and_priority(){let c=Catalog::parse(r#"{"events":{"A":{"display_name":"A","priority":2,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"GameStart"},"cooldown":"2s"},"B":{"display_name":"B","priority":1,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"GameStart"}}}}"#).unwrap();let mut r=Rules::default();let n=Instant::now();let v=json!({"event":{"EventName":"GameStart"}});assert_eq!(r.candidates(&c,&v,"1",n),vec!["A","B"]);r.accepted("A",n);assert_eq!(r.candidates(&c,&v,"1",n),vec!["B"]);assert_eq!(r.candidates(&c,&v,"2",n),vec!["A","B"]);}
}

#[cfg(test)]mod fractional_tests{use super::*;#[test]fn fractional_order(){let c=Catalog::parse(r#"{"events":{"A":{"display_name":"a","channel":"main","priority":4.25,"audio":{"mode":"files"},"trigger":{"event":"X"}},"B":{"display_name":"b","channel":"main","priority":6.5,"audio":{"mode":"files"},"trigger":{"event":"X"}},"C":{"display_name":"c","channel":"main","priority":4,"audio":{"mode":"files"},"trigger":{"event":"X"}}}}"#).unwrap();assert_eq!(Rules::default().candidates(&c,&json!({"event":{"EventName":"X"}}),"1",Instant::now()),vec!["B","A","C"]);}}
