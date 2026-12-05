//! Built-in declarative starter and local event-field discovery.
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},collections::BTreeMap,fs,io::Write};
pub const TEMPLATE:&str=include_str!("../Events.official.example.jsonc");
pub fn active_path(root:&Path,cfg:&Value)->PathBuf{
 let custom=root.join("Events.jsonc");
 let official=cfg["launcher"]["rules_mode"].as_str().map(|s|s=="official").unwrap_or_else(||!custom.exists()||fs::read_to_string(&custom).ok().and_then(|s|crate::catalog::Catalog::parse(&s).ok()).is_some_and(|c|c.events.is_empty()));
 if official{root.join("Events.official.jsonc")}else{cfg["launcher"]["custom_rules_path"].as_str().filter(|s|!s.is_empty()).map(PathBuf::from).map(|p|if p.is_absolute(){p}else{root.join(p)}).unwrap_or(custom)}
}
pub fn ensure(path:&Path)->Result<(),String>{
 if path.exists(){return Ok(());}
 if path.file_name().and_then(|s|s.to_str())!=Some("Events.official.jsonc"){return Err(format!("找不到自訂規則：{}；請選擇原始檔案，不會建立副本。",path.display()));}
 let raw=TEMPLATE;
 let mut f=fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|e.to_string())?;
 f.write_all(raw.as_bytes()).map_err(|e|e.to_string())
}
pub fn discoveries_path(root:&Path)->PathBuf{root.join("Data").join("DiscoveredEvents.json")}
pub type Discovery=BTreeMap<String,BTreeMap<String,String>>;
pub fn read_discoveries(path:&Path)->Discovery{fs::read_to_string(path).ok().and_then(|s|serde_json::from_str(&s).ok()).unwrap_or_default()}
fn valid_name(s:&str)->bool{!s.is_empty()&&s.len()<=100&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')}
pub fn discover(found:&mut Discovery,data:&Value,known:&std::collections::HashSet<String>)->bool{
 let mut changed=false;
 if let Some(es)=data["events"]["Events"].as_array(){for e in es{
 let Some(name)=e["EventName"].as_str().filter(|n|valid_name(n))else{continue;};
 if known.contains(name)||found.len()>=256&&!found.contains_key(name){continue;}
 let fields=found.entry(name.into()).or_default();
 if let Some(o)=e.as_object(){for (k,v) in o{if k.len()>100||fields.len()>=128&&!fields.contains_key(k){continue;}let kind=match v{Value::Null=>"null",Value::Bool(_)=>"boolean",Value::Number(_)=>"number",Value::String(_)=>"string",Value::Array(_)=>"array",Value::Object(_)=>"object"};if fields.get(k).is_none_or(|old|old=="null"&&kind!="null"){fields.insert(k.clone(),kind.into());changed=true;}}}
 }}changed
}
pub fn add_discovered(path:&Path,root:&Path,name:&str)->Result<String,String>{
 if !valid_name(name){return Err("invalid event name".into());}
 ensure(path)?;let mut store=crate::event_store::Store::open(path.to_owned())?;let doc=store.document();
 if doc["error"].is_string(){return Err("repair invalid rule file first".into());}
 let raw=doc["text"].as_str().ok_or("missing document")?;let parsed=&doc["parsed"];
 if parsed["events"].as_object().is_some_and(|es|es.values().any(|d|d["trigger"]["event"]==name)){return Err("event already mapped".into());}
 let base=format!("OFFICIAL_{}",name.to_ascii_uppercase());let mut id=base.clone();let mut i=1;
 while parsed["events"].get(&id).is_some(){id=format!("{base}_{i}");i+=1;}
 let rule=json!({"display_name":name,"enabled":true,"priority":1,"channel":"main","trigger":{"event":name},"audio":{"mode":"folder","folder_path":format!("官方事件/新發現/{name}"),"auto_scan":true,"selection":"shuffle_bag","volume":100}});
 let updated=crate::jsonc_edit::insert_event(raw,&id,&rule)?;
 let catalog=crate::catalog::Catalog::parse(&updated)?;catalog.create_folders(root)?;
 store.save(raw,&updated).map_err(|e|match e{crate::event_store::SaveError::Conflict=>"file changed".into(),crate::event_store::SaveError::Invalid(s)|crate::event_store::SaveError::Io(s)=>s})?;
 Ok(id)
}
#[cfg(test)]mod tests{use super::*;#[test]fn template_and_discovery(){let c=crate::catalog::Catalog::parse(TEMPLATE).unwrap();assert!(c.events.len()>44);let known=c.events.values().filter_map(|d|d.trigger.as_ref().map(|t|t.event.clone())).collect();let mut found=Discovery::new();let data=json!({"events":{"Events":[{"EventName":"GameStart"},{"EventName":"NewRiotEvent","PrivateValue":"do not persist"}]}});assert!(discover(&mut found,&data,&known));assert!(!found.contains_key("GameStart"));assert_eq!(found["NewRiotEvent"]["PrivateValue"],"string");assert!(!discover(&mut found,&data,&known));}}

pub fn document(path:&Path)->Result<Value,String>{
 let raw=if path.exists(){fs::read_to_string(path).map_err(|e|e.to_string())?}else if path.file_name().and_then(|s|s.to_str())==Some("Events.official.jsonc"){TEMPLATE.to_owned()}else{return Err(format!("找不到自訂規則：{}",path.display()));};
 crate::catalog::Catalog::parse(&raw)?;
 Ok(json!({"text":raw,"parsed":crate::catalog::parse_jsonc(&raw)?,"error":null}))
}
pub fn create_folders(path:&Path,root:&Path)->Result<Vec<String>,String>{
 if !root.is_absolute(){return Err("請先選擇音效總目錄".into());}
 ensure(path)?;crate::catalog::Catalog::load(path)?.create_folders(root)
}
#[cfg(test)]mod add_tests{use super::*;#[test]fn new_rule_preserves_existing_document(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&dir).unwrap();let path=dir.join("Events.official.jsonc");let root=dir.join("audio");ensure(&path).unwrap();let raw=fs::read_to_string(&path).unwrap();let n=crate::catalog::Catalog::parse(&raw).unwrap().events.len();assert_eq!(add_discovered(&path,&root,"NewRiotEvent").unwrap(),"OFFICIAL_NEWRIOTEVENT");let updated=fs::read_to_string(&path).unwrap();assert!(updated.contains("官方事件基礎範本"));assert_eq!(crate::catalog::Catalog::parse(&updated).unwrap().events.len(),n+1);assert!(root.join("官方事件/新發現/NewRiotEvent").is_dir());assert!(add_discovered(&path,&root,"NewRiotEvent").is_err());fs::remove_dir_all(dir).unwrap();}}

#[cfg(test)]mod reference_tests{use super::*;#[test]fn external_rule_is_referenced_and_not_recreated(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let app=dir.join("engine");let manager=dir.join("manager");fs::create_dir_all(&app).unwrap();fs::create_dir_all(&manager).unwrap();let shared=manager.join("Events.jsonc");let cfg=json!({"launcher":{"rules_mode":"custom","custom_rules_path":shared}});assert_eq!(active_path(&app,&cfg),shared);assert!(ensure(&shared).is_err());assert!(!shared.exists());fs::write(&shared,"{\"events\":{}}").unwrap();assert!(ensure(&shared).is_ok());assert!(!app.join("Events.jsonc").exists());let official=json!({"launcher":{"rules_mode":"official","custom_rules_path":shared}});assert_eq!(active_path(&app,&official),app.join("Events.official.jsonc"));fs::remove_dir_all(dir).unwrap();}}
