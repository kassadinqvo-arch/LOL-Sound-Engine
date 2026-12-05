//! Independent gain controls, applied once to the shared mixer snapshot.
use crate::events::Channel;
use serde::{Deserialize,Serialize};
use std::{collections::BTreeMap,path::Path};
fn full()->f64{100.0}
#[derive(Clone,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Volumes{pub master:f64,pub main:f64,pub exception:f64,pub background:f64,pub events:BTreeMap<String,f64>,pub files:BTreeMap<String,BTreeMap<String,f64>>}
impl Default for Volumes{fn default()->Self{Self{master:full(),main:full(),exception:full(),background:full(),events:BTreeMap::new(),files:BTreeMap::new()}}}
impl Volumes{
 pub fn valid(&self)->bool{[self.master,self.main,self.exception,self.background].into_iter().chain(self.events.values().copied()).chain(self.files.values().flat_map(|v|v.values().copied())).all(|v|v.is_finite()&&(0.0..=100.0).contains(&v))&&self.events.len()<=512&&self.files.len()<=512&&self.files.values().map(|x|x.len()).sum::<usize>()<=20000}
 pub fn bg(&self)->f64{self.master*self.background/10000.0}
 pub fn gain(&self,channel:Channel,id:&str,file:Option<&str>)->f64{
  let track=match channel{Channel::Main=>self.main,Channel::Exception=>self.exception};
  self.master*track*self.events.get(id).copied().unwrap_or(100.0)*file.and_then(|f|self.files.get(id)?.get(f)).copied().unwrap_or(100.0)/100_000_000.0
 }
 pub fn load(p:&Path)->Self{[p.to_path_buf(),crate::background::sibling_path(p,".bak")].iter().find_map(|p|std::fs::read_to_string(p).ok().and_then(|s|serde_json::from_str::<Self>(&s).ok()).filter(Self::valid)).unwrap_or_default()}
}
pub fn file_key(root:&Path,file:&Path)->Option<String>{let root=root.canonicalize().ok()?;let file=file.canonicalize().ok()?;Some(file.strip_prefix(&root).unwrap_or(&file).to_str()?.replace('\\',"/"))}
#[derive(Clone,Deserialize)]
#[serde(tag="scope",rename_all="snake_case",deny_unknown_fields)]
pub enum Edit{Master{volume:f64},Track{channel:String,volume:f64},Event{name:String,volume:f64},File{name:String,file:String,volume:f64}}
impl Volumes{pub fn apply(&mut self,e:Edit)->Result<(),&'static str>{
 match e{Edit::Master{volume}=>self.master=volume,Edit::Track{channel,volume}=>match channel.as_str(){"main"=>self.main=volume,"exception"=>self.exception=volume,"background"=>self.background=volume,_=>return Err("unknown track")},Edit::Event{name,volume}=>{self.events.insert(name,volume);},Edit::File{name,file,volume}=>{self.files.entry(name).or_default().insert(file,volume);}}
 if !self.valid(){return Err("invalid volume");}Ok(())
}}
#[cfg(test)]mod tests{use super::*;#[test]fn layered_gain(){let mut v=Volumes::default();v.master=80.;v.events.insert("A".into(),50.);v.files.entry("A".into()).or_default().insert("x.mp3".into(),90.);assert!((v.gain(Channel::Main,"A",Some("x.mp3"))-0.36).abs()<1e-9);assert_eq!(v.bg(),0.8);assert!(v.apply(Edit::Master{volume:101.}).is_err());}}
