//! Declarative rule evaluation: missing fields fail closed.
use crate::{catalog::{Catalog,Condition},events::Channel};
use serde_json::Value;
use std::{collections::HashMap,time::{Duration,Instant}};
fn field<'a>(v:&'a Value,name:&str)->Option<&'a Value>{name.split('.').try_fold(v,|v,key|v.get(key)).filter(|v|!v.is_null())}
pub fn matches(c:&Condition,v:&Value)->bool{
 let Some(actual)=field(v,&c.field)else{return false};
 match c.operator.as_str(){
 "equals"=>actual==&c.value,"not_equals"=>actual!=&c.value,
 "contains"=>match actual{Value::Array(a)=>a.contains(&c.value),Value::String(s)=>c.value.as_str().is_some_and(|x|s.contains(x)),_=>false},
 op=>actual.as_f64().zip(c.value.as_f64()).is_some_and(|(a,b)|match op{"greater_than"=>a>b,"greater_or_equal"=>a>=b,"less_than"=>a<b,"less_or_equal"=>a<=b,_=>false})
 }
}
#[derive(Default)]
pub struct Rules{last:HashMap<String,Instant>,session:Option<String>}
impl Rules{
 pub fn candidates(&mut self,c:&Catalog,v:&Value,session:&str,now:Instant)->Vec<String>{
  if self.session.as_deref()!=Some(session){self.last.clear();self.session=Some(session.into());}
  let Some(name)=v["event"]["EventName"].as_str()else{return vec![]};
  let mut list:Vec<_>=c.events.iter().filter(|(id,d)|d.enabled&&d.trigger.as_ref().is_some_and(|t|t.event==name&&t.conditions.iter().all(|x|matches(x,v)))&&!self.last.get(*id).is_some_and(|last|now.saturating_duration_since(*last)<Duration::from_millis(d.cooldown.map_or(0,|x|x.0)))).collect();
  list.sort_by(|a,b|b.1.priority.cmp(&a.1.priority).then(a.0.cmp(b.0)));
  // One winner per channel for each raw event.
  let mut main=false;let mut exception=false;
  list.into_iter().filter_map(|(id,d)|{let seen=if d.channel==Channel::Main{&mut main}else{&mut exception};if *seen{return None;}*seen=true;Some(id.clone())}).collect()
 }
 pub fn accepted(&mut self,id:&str,now:Instant){self.last.insert(id.into(),now);}
}
#[cfg(test)]mod tests{use super::*;use serde_json::json;
 #[test]fn missing_and_comparisons(){let mut c=Condition{field:"game.gameTime".into(),operator:"greater_than".into(),value:json!(120)};assert!(matches(&c,&json!({"game":{"gameTime":121}})));c.operator="not_equals".into();assert!(!matches(&c,&json!({})));}
 #[test]fn cooldown_and_priority(){let c=Catalog::parse(r#"{"events":{"A":{"display_name":"A","priority":2,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"GameStart"},"cooldown":"2s"},"B":{"display_name":"B","priority":1,"channel":"main","audio":{"mode":"files"},"trigger":{"event":"GameStart"}}}}"#).unwrap();let mut r=Rules::default();let n=Instant::now();let v=json!({"event":{"EventName":"GameStart"}});assert_eq!(r.candidates(&c,&v,"1",n),vec!["A"]);r.accepted("A",n);assert_eq!(r.candidates(&c,&v,"1",n),vec!["B"]);assert_eq!(r.candidates(&c,&v,"2",n),vec!["A"]);}
}
