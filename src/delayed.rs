//! One pending trigger per channel. New equal/higher-priority candidates supersede old ones.
use crate::events::Channel;
use std::time::Instant;
#[derive(Clone)]
pub struct Pending{pub id:String,pub channel:Channel,pub priority:f64,pub session:String,pub due:Instant,pub cancel:Vec<String>}
#[derive(Default)]
pub struct Delayed{items:Vec<Pending>}
impl Delayed{
 pub fn schedule(&mut self,p:Pending)->bool{
  if self.items.iter().any(|q|q.channel==p.channel&&q.priority>p.priority){return false;}
  self.items.retain(|q|q.channel!=p.channel);self.items.push(p);true
 }
 pub fn permits(&self,ch:Channel,priority:f64)->bool{!self.items.iter().any(|q|q.channel==ch&&q.priority>priority)}
 pub fn cancel_channel(&mut self,ch:Channel){self.items.retain(|p|p.channel!=ch);}
 pub fn cancel_event(&mut self,name:&str){self.items.retain(|p|!p.cancel.iter().any(|s|s==name));}
 pub fn keep_session(&mut self,s:Option<&str>){self.items.retain(|p|Some(p.session.as_str())==s);}
 pub fn due(&mut self,now:Instant)->Vec<Pending>{let mut out=vec![];self.items.retain(|p|{if p.due<=now{out.push(p.clone());false}else{true}});out}
}
#[cfg(test)]mod tests{use super::*;#[test]fn cancel_and_priority(){let now=Instant::now();let mut d=Delayed::default();let p=Pending{id:"A".into(),channel:Channel::Main,priority:5.0,session:"x".into(),due:now,cancel:vec!["GameEnd".into()]};assert!(d.schedule(p.clone()));let mut lower=p.clone();lower.priority=1.0;assert!(!d.schedule(lower));d.cancel_event("GameEnd");assert!(d.due(now).is_empty());assert!(d.schedule(p.clone()));d.keep_session(Some("y"));assert!(d.due(now).is_empty());assert!(d.schedule(p));assert_eq!(d.due(now).len(),1);}}
