//! Local, comment-friendly event definitions. Trigger execution is a separate stage.
use crate::{background::ShuffleBag,events::{Channel,Sound}};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use std::{collections::{BTreeMap,HashMap},path::{Path,PathBuf,Component},fs};

pub fn parse_jsonc(text:&str)->Result<Value,String>{
 let bytes=text.trim_start_matches('\u{feff}').as_bytes();
 let mut out=bytes.to_vec();let(mut i,mut quoted,mut escaped)=(0,false,false);
 while i<bytes.len(){
  let b=bytes[i];
  if quoted{if escaped{escaped=false;}else if b==b'\\'{escaped=true;}else if b==b'"'{quoted=false;}i+=1;continue;}
  if b==b'"'{quoted=true;i+=1;continue;}
  if b==b'/'&&bytes.get(i+1)==Some(&b'/'){
   while i<bytes.len()&&bytes[i]!=b'\n'{out[i]=b' ';i+=1;}continue;
  }
  if b==b'/'&&bytes.get(i+1)==Some(&b'*'){
   out[i]=b' ';out[i+1]=b' ';i+=2;let mut closed=false;
   while i<bytes.len(){if bytes[i]==b'*'&&bytes.get(i+1)==Some(&b'/'){out[i]=b' ';out[i+1]=b' ';i+=2;closed=true;break;}if bytes[i]!=b'\n'&&bytes[i]!=b'\r'{out[i]=b' ';}i+=1;}
   if !closed{return Err("Unclosed block comment".into());}continue;
  }
  i+=1;
 }
 serde_json::from_slice(&out).map_err(|e|e.to_string())
}
#[derive(Clone,Copy,Debug,Serialize,PartialEq,Eq)]
pub struct Seconds(pub u64);
impl<'de> Deserialize<'de> for Seconds{
 fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
  let s=String::deserialize(d)?;let raw=s.strip_suffix('s').ok_or_else(||serde::de::Error::custom("use seconds such as 0.1s"))?;
  let (whole,frac)=raw.split_once('.').unwrap_or((raw,""));
  if whole.is_empty()||!whole.bytes().all(|x|x.is_ascii_digit())||frac.len()>3||!frac.bytes().all(|x|x.is_ascii_digit())||(raw.contains('.')&&frac.is_empty()){return Err(serde::de::Error::custom("invalid seconds (maximum 3 decimals)"));}
  let w=whole.parse::<u64>().map_err(serde::de::Error::custom)?;
  let f=if frac.is_empty(){0}else{frac.parse::<u64>().map_err(serde::de::Error::custom)?*10u64.pow((3-frac.len()) as u32)};
  let ms=w.checked_mul(1000).and_then(|x|x.checked_add(f)).filter(|x|*x<=86_400_000).ok_or_else(||serde::de::Error::custom("duration must be <= 86400s"))?;
  Ok(Seconds(ms))
 }
}
fn enabled()->bool{true}
fn volume()->f64{100.0}
#[derive(Clone,Copy,Deserialize,Debug)]
#[serde(rename_all="snake_case")]
pub enum Mode{Folder,Files,Mixed}
#[derive(Clone,Copy,Deserialize,Default)]
#[serde(rename_all="snake_case")]
pub enum Selection{#[default] ShuffleBag,Fixed,Sequential,Random}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Audio{
 pub mode:Mode,#[serde(default)]pub folder_path:Option<PathBuf>,#[serde(default)]pub file_paths:Vec<PathBuf>,
 #[serde(default="enabled")]pub auto_scan:bool,#[serde(default)]pub recursive:bool,
 #[serde(default)]pub selection:Selection,#[serde(default="volume")]pub volume:f64
}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition{pub field:String,pub operator:String,pub value:Value}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger{pub event:String,#[serde(default)]pub conditions:Vec<Condition>,#[serde(default)]pub all:Vec<Predicate>,#[serde(default)]pub any:Vec<Predicate>,#[serde(default)]pub not:Option<Box<Predicate>>,#[serde(default)]pub max_per_game:Option<u32>,#[serde(default)]pub delay:Option<Seconds>,#[serde(default)]pub cancel_on_events:Vec<String>,#[serde(default)]pub level6_grace:bool,#[serde(default)]pub windows:Vec<EventWindow>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct EventWindow{pub event:String,pub within:Seconds,pub min_count:u32,#[serde(default)]pub max_count:Option<u32>}
#[derive(Clone,Deserialize)]
#[serde(untagged)]
pub enum Predicate{Leaf(Condition),All(All),Any(Any),Not(Not)}
#[derive(Clone,Deserialize)]#[serde(deny_unknown_fields)]pub struct All{pub all:Vec<Predicate>}
#[derive(Clone,Deserialize)]#[serde(deny_unknown_fields)]pub struct Any{pub any:Vec<Predicate>}
#[derive(Clone,Deserialize)]#[serde(deny_unknown_fields)]pub struct Not{pub not:Box<Predicate>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LateDuck{pub enabled:bool,pub start:Seconds,pub target_percent:f64,pub fade:Seconds}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExceptionDuck{pub main_percent:f64,pub restore:Seconds}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition{
 pub display_name:String,#[serde(default="enabled")]pub enabled:bool,pub channel:Channel,pub priority:f64,
 pub audio:Audio,#[serde(default)]pub trigger:Option<Trigger>,#[serde(default)]pub cooldown:Option<Seconds>,#[serde(default)]pub late_duck:Option<LateDuck>,#[serde(default)]pub exception_duck:Option<ExceptionDuck>
}
#[derive(Default,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog{pub events:BTreeMap<String,Definition>,#[serde(default)]pub decisions:BTreeMap<String,Decision>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]pub struct Decision{pub at:Seconds,pub ready:Vec<Condition>,pub conditions:BTreeMap<String,Condition>}
fn lexical(p:&Path)->bool{!p.as_os_str().is_empty()&&!p.components().any(|c|matches!(c,Component::ParentDir))&&(!p.has_root()||p.is_absolute())}
pub fn valid_mp3(p:&Path)->bool{p.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case("mp3"))}
pub fn selected_path(root:&Path,path:&Path)->Option<PathBuf>{
 if !lexical(path){return None;}if path.is_absolute(){return path.canonicalize().ok();}inside(root,path)
}
fn inside(root:&Path,path:&Path)->Option<PathBuf>{
 if !lexical(path){return None;}let full=root.join(path);let full=full.canonicalize().ok()?;full.starts_with(root).then_some(full)
}
fn valid_condition(c:&Condition)->bool{!c.field.trim().is_empty()&&c.field.len()<=256&&matches!(c.operator.as_str(),"equals"|"=="|"not_equals"|"!="|"greater_than"|">"|"greater_or_equal"|">="|"less_than"|"<"|"less_or_equal"|"<="|"contains")}
fn valid_predicate(p:&Predicate,depth:usize,count:&mut usize)->bool{
 *count+=1;if depth>12||*count>256{return false;}
 match p{Predicate::Leaf(c)=>valid_condition(c),Predicate::All(g)=>!g.all.is_empty()&&g.all.iter().all(|p|valid_predicate(p,depth+1,count)),Predicate::Any(g)=>!g.any.is_empty()&&g.any.iter().all(|p|valid_predicate(p,depth+1,count)),Predicate::Not(g)=>valid_predicate(&g.not,depth+1,count)}
}
impl Catalog{
 pub fn parse(text:&str)->Result<Self,String>{
  let raw=parse_jsonc(text)?;if crate::rule_inspect::is_v3(&raw){return Err(crate::rule_inspect::NOT_RUNNABLE.into());}
  let v:Self=serde_json::from_value(raw).map_err(|e|e.to_string())?;
  if v.events.len()>512||v.decisions.len()>128{return Err("Too many rules".into());}
  for (id,d) in &v.decisions{if id.is_empty()||id.len()>128||!id.bytes().all(|c|c.is_ascii_uppercase()||c.is_ascii_digit()||c==b'_')||d.ready.is_empty()||d.conditions.is_empty()||d.ready.len()+d.conditions.len()>256||d.ready.iter().chain(d.conditions.values()).any(|c|!valid_condition(c)||c.operator=="contains"||!c.value.as_f64().is_some_and(f64::is_finite)){return Err(format!("Invalid decision: {id}"));}}
  for (id,d) in &v.events{
   if id.is_empty()||id.len()>128||!id.bytes().all(|c|c.is_ascii_uppercase()||c.is_ascii_digit()||c==b'_'){return Err(format!("Invalid event ID: {id}"));}
   if d.display_name.trim().is_empty()||!d.priority.is_finite()||!(1.0..=7.0).contains(&d.priority)||!(0.0..=100.0).contains(&d.audio.volume){return Err(format!("Invalid name, priority or volume: {id}"));}
   if matches!(d.audio.mode,Mode::Folder|Mode::Mixed)&&!d.audio.folder_path.as_deref().is_some_and(lexical){return Err(format!("Missing/invalid folder: {id}"));}
   if d.audio.file_paths.iter().any(|p|!lexical(p)||!valid_mp3(p)){return Err(format!("Invalid MP3 path: {id}"));}
   if let Some(t)=&d.trigger{let mut count=t.conditions.len();if t.event.trim().is_empty()||count>256||t.conditions.iter().any(|c|!valid_condition(c))||!t.all.iter().chain(t.any.iter()).all(|p|valid_predicate(p,0,&mut count))||t.not.as_ref().is_some_and(|p|!valid_predicate(p,0,&mut count))||t.max_per_game.is_some_and(|n|n==0||n>10000)||t.delay.is_some_and(|n|n.0>300000)||t.windows.len()>32||t.windows.iter().any(|w|w.event.trim().is_empty()||w.event.len()>128||w.within.0==0||w.within.0>3600000||w.min_count>10000||w.max_count.is_some_and(|n|n<w.min_count||n>10000))||t.cancel_on_events.len()>32||t.cancel_on_events.iter().any(|n|n.trim().is_empty()||n.len()>128)||(t.level6_grace&&d.channel!=Channel::Main){return Err(format!("Invalid trigger: {id}"));}}
   if let Some(x)=&d.exception_duck{if d.channel!=Channel::Exception||!(0.0..=100.0).contains(&x.main_percent)||x.restore.0>30000{return Err(format!("Invalid exception duck: {id}"));}}
   if let Some(l)=&d.late_duck{if !(0.0..=100.0).contains(&l.target_percent)||l.fade.0>30000{return Err(format!("Invalid duck: {id}"));}}
  }
  Ok(v)
 }
 pub fn load(path:&Path)->Result<Self,String>{let data=fs::read_to_string(path).map_err(|e|e.to_string())?;Self::parse(&data)}
 pub fn create_folders(&self,root:&Path)->Result<Vec<String>,String>{
  fs::create_dir_all(root).map_err(|e|e.to_string())?;let root=root.canonicalize().map_err(|e|e.to_string())?;
  let mut created=Vec::new();
  for (id,d) in &self.events{
   if !matches!(d.audio.mode,Mode::Folder|Mode::Mixed){continue;}
   let p=d.audio.folder_path.as_ref().ok_or("missing folder")?;
   // Explicit absolute directories may be anywhere, but are never auto-created.
   if p.is_absolute(){if !p.is_dir(){return Err(format!("Configured folder unavailable: {id}"));}continue;}
   let relative=p.as_path();
   let mut dir=root.clone();
   for part in relative.components(){match part{Component::Normal(n)=>{dir.push(n);if !dir.exists(){fs::create_dir(&dir).map_err(|e|e.to_string())?;}dir=dir.canonicalize().map_err(|e|e.to_string())?;if !dir.starts_with(&root)||!dir.is_dir(){return Err(format!("Unsafe folder: {id}"));}},Component::CurDir=>{},_=>return Err(format!("Unsafe folder: {id}"))}}
   created.push(id.clone());
  }
  Ok(created)
 }
 pub fn files(&self,id:&str,root:&Path)->Vec<PathBuf>{
  let Some(d)=self.events.get(id) else{return vec![]};
  let Ok(root)=root.canonicalize() else{return vec![]};
  let mut out=Vec::new();
  if matches!(d.audio.mode,Mode::Folder|Mode::Mixed){
   if let Some(dir)=d.audio.folder_path.as_deref().and_then(|p|selected_path(&root,p)){scan(&dir,&dir,d.audio.recursive,0,&mut out);}
  }
  if matches!(d.audio.mode,Mode::Files|Mode::Mixed){for p in &d.audio.file_paths{if let Some(p)=selected_path(&root,p).filter(|p|p.is_file()&&valid_mp3(p)){out.push(p);}}}
  out.sort();out.dedup();out
 }
 pub fn sound(&self,id:&str,files:&[PathBuf],bags:&mut HashMap<String,ShuffleBag>,cursors:&mut HashMap<String,usize>)->Option<Sound>{
  use rand::seq::SliceRandom;
  let d=self.events.get(id).filter(|d|d.enabled)?;
  let file=match d.audio.selection{
   Selection::Fixed=>files.first()?.clone(),
   Selection::Random=>files.choose(&mut rand::thread_rng())?.clone(),
   Selection::Sequential=>{if files.is_empty(){return None;}let n=cursors.entry(id.into()).or_default();let p=files[*n%files.len()].clone();*n=n.wrapping_add(1);p},
   Selection::ShuffleBag=>{let names:Vec<_>=files.iter().filter_map(|p|p.to_str().map(str::to_owned)).collect();PathBuf::from(bags.entry(id.into()).or_default().next(&names)?)}
  };
  Some(Sound{file,volume:d.audio.volume/100.0})
 }
}
fn scan(root:&Path,dir:&Path,recursive:bool,depth:usize,out:&mut Vec<PathBuf>){
 if depth>16||out.len()>=10000{return;}
 let Ok(entries)=fs::read_dir(dir)else{return;};
 for e in entries.flatten(){
  if out.len()>=10000{break;}
  let Ok(kind)=e.file_type()else{continue;};
  // Do not traverse symlinks or junctions outside the canonical root.
  if kind.is_symlink(){continue;}
  let Some(p)=inside(root,&e.path())else{continue;};
  if kind.is_file()&&valid_mp3(&p){out.push(p);}
  else if kind.is_dir()&&recursive{scan(root,&p,recursive,depth+1,out);}
 }
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn comments_and_seconds(){let v=parse_jsonc(r#"{"url":"http://a/b",/*中文*/"time":"0.01s"//comment
}"#).unwrap();assert_eq!(v["url"],"http://a/b");assert_eq!(serde_json::from_value::<Seconds>(v["time"].clone()).unwrap(),Seconds(10));assert_eq!(serde_json::from_str::<Seconds>("\"0.1s\"").unwrap(),Seconds(100));assert!(serde_json::from_str::<Seconds>("\"0.0001s\"").is_err());assert!(parse_jsonc("/* missing").is_err());}
 #[test]fn folder_scan_and_traversal(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let c=Catalog::parse(r#"{"events":{"TEST":{"display_name":"測試","channel":"main","priority":1,"audio":{"mode":"folder","folder_path":"擊殺/單殺"}}}}"#).unwrap();c.create_folders(&root).unwrap();fs::write(root.join("擊殺/單殺/任意.MP3"),b"test").unwrap();assert_eq!(c.files("TEST",&root).len(),1);assert!(Catalog::parse(r#"{"events":{"TEST":{"display_name":"測試","channel":"main","priority":1,"audio":{"mode":"folder","folder_path":"../escape"}}}}"#).is_err());fs::remove_dir_all(root).unwrap();}
}

#[cfg(test)]mod absolute_tests{use super::*;#[test]fn explicit_external_assets(){let base=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let root=base.join("root");let ext=base.join("external");fs::create_dir_all(&root).unwrap();fs::create_dir_all(&ext).unwrap();let file=ext.join("test.mp3");fs::write(&file,b"test").unwrap();let raw=serde_json::json!({"events":{"TEST":{"display_name":"test","channel":"main","priority":1,"audio":{"mode":"mixed","folder_path":ext,"file_paths":[file]}}}}).to_string();let c=Catalog::parse(&raw).unwrap();c.create_folders(&root).unwrap();assert_eq!(c.files("TEST",&root),vec![file.canonicalize().unwrap()]);assert!(selected_path(&root.canonicalize().unwrap(),Path::new("../external/test.mp3")).is_none());fs::remove_dir_all(base).unwrap();}#[test]fn empty_release_template(){assert!(Catalog::parse(include_str!("../Events.template.jsonc")).unwrap().events.is_empty());}}
