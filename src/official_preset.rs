//! Built-in declarative starter and local event-field discovery.
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},collections::BTreeMap,fs,io::Write};
pub const TEMPLATE:&str=include_str!("../Events.official.example.jsonc");
fn resolve(root:&Path,v:&Value)->Option<PathBuf>{let p=PathBuf::from(v.as_str()?.trim());if p.as_os_str().is_empty(){return None;}Some(if p.is_absolute(){p}else{root.join(p)})}
pub fn is_official(root:&Path,cfg:&Value)->bool{
 if let Some(mode)=cfg["launcher"]["rules_mode"].as_str(){return mode=="official";}
 if let Some(p)=resolve(root,&cfg["paths"]["events_file"]){return p==root.join("Events.official.jsonc");}
 if resolve(root,&cfg["launcher"]["custom_rules_path"]).is_some(){return false;}
 let legacy=root.join("Events.jsonc");
 !legacy.exists()||fs::read_to_string(&legacy).ok().and_then(|s|crate::catalog::Catalog::parse(&s).ok()).is_some_and(|c|c.events.is_empty()&&c.decisions.is_empty())
}
pub fn custom_path(root:&Path,cfg:&Value)->Option<PathBuf>{
 let official=root.join("Events.official.jsonc");
 // When custom is active, paths.events_file is the actual engine path, including
 // edits made directly in Settings.jsonc. The remembered path is only for switching back.
 let configured=resolve(root,&cfg["paths"]["events_file"]).filter(|p|p!=&official);
 let remembered=resolve(root,&cfg["launcher"]["custom_rules_path"]);
 configured.or(remembered).or_else(||{let p=root.join("Events.jsonc");p.is_file().then_some(p)})
}
pub fn active_path(root:&Path,cfg:&Value)->PathBuf{
 if is_official(root,cfg){root.join("Events.official.jsonc")}else{custom_path(root,cfg).unwrap_or_default()}
}
pub fn select_mode(root:&Path,cfg:&mut Value,official:bool){
 let custom=custom_path(root,cfg);
 if let Some(p)=&custom{cfg["launcher"]["custom_rules_path"]=json!(p);}
 cfg["launcher"]["rules_mode"]=json!(if official{"official"}else{"custom"});
 cfg["paths"]["events_file"]=if official{json!(root.join("Events.official.jsonc"))}else{custom.map_or(Value::Null,|p|json!(p))};
}
pub fn sync_path(root:&Path,cfg:&mut Value){
 let official=is_official(root,cfg);
 select_mode(root,cfg,official);
}
pub fn ensure_selected(root:&Path,cfg:&Value)->Result<PathBuf,String>{
 let path=active_path(root,cfg);
 if is_official(root,cfg){ensure(&path)?;}else if !path.is_file(){return Err(if path.as_os_str().is_empty(){"請先選擇自訂 Events.jsonc 原始檔案".into()}else{format!("找不到自訂規則：{}；不會建立替代檔案。",path.display())});}
 Ok(path)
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
 let parsed=crate::catalog::parse_jsonc(&raw)?;
 if crate::rule_inspect::is_v3(&parsed){return Ok(json!({"text":raw,"parsed":parsed,"error":null,"preview_only":true,"notice":crate::rule_inspect::NOT_RUNNABLE}));}
 crate::catalog::Catalog::parse(&raw)?;
 Ok(json!({"text":raw,"parsed":parsed,"error":null,"preview_only":false}))
}
pub fn create_folders(path:&Path,root:&Path)->Result<Vec<String>,String>{
 if !root.is_absolute(){return Err("請先選擇音效總目錄".into());}
 ensure(path)?;crate::catalog::Catalog::load(path)?.create_folders(root)
}
#[cfg(test)]mod add_tests{use super::*;#[test]fn new_rule_preserves_existing_document(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&dir).unwrap();let path=dir.join("Events.official.jsonc");let root=dir.join("audio");ensure(&path).unwrap();let raw=fs::read_to_string(&path).unwrap();let n=crate::catalog::Catalog::parse(&raw).unwrap().events.len();assert_eq!(add_discovered(&path,&root,"NewRiotEvent").unwrap(),"OFFICIAL_NEWRIOTEVENT");let updated=fs::read_to_string(&path).unwrap();assert!(updated.contains("官方事件基礎範本"));assert_eq!(crate::catalog::Catalog::parse(&updated).unwrap().events.len(),n+1);assert!(root.join("官方事件/新發現/NewRiotEvent").is_dir());assert!(add_discovered(&path,&root,"NewRiotEvent").is_err());fs::remove_dir_all(dir).unwrap();}}

#[cfg(test)]mod reference_tests{use super::*;#[test]fn external_rule_is_referenced_and_not_recreated(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let app=dir.join("engine");let manager=dir.join("manager");fs::create_dir_all(&app).unwrap();fs::create_dir_all(&manager).unwrap();let shared=manager.join("Events.jsonc");let cfg=json!({"launcher":{"rules_mode":"custom","custom_rules_path":shared}});assert_eq!(active_path(&app,&cfg),shared);assert!(ensure(&shared).is_err());assert!(!shared.exists());fs::write(&shared,"{\"events\":{}}").unwrap();assert!(ensure(&shared).is_ok());assert!(!app.join("Events.jsonc").exists());let official=json!({"launcher":{"rules_mode":"official","custom_rules_path":shared}});assert_eq!(active_path(&app,&official),app.join("Events.official.jsonc"));fs::remove_dir_all(dir).unwrap();}}

#[cfg(test)]mod path_selection_tests{use super::*;
 #[test]fn configured_path_wins_and_survives_switch(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let a=root.join("manager").join("Events.jsonc");let b=root.join("other").join("rules.jsonc");let mut cfg=json!({"paths":{"events_file":a}});assert!(!is_official(&root,&cfg));assert_eq!(active_path(&root,&cfg),a);sync_path(&root,&mut cfg);assert_eq!(cfg["launcher"]["custom_rules_path"],json!(a));cfg["paths"]["events_file"]=json!(b);assert_eq!(active_path(&root,&cfg),b);select_mode(&root,&mut cfg,true);assert_eq!(active_path(&root,&cfg),root.join("Events.official.jsonc"));select_mode(&root,&mut cfg,false);assert_eq!(active_path(&root,&cfg),b);assert_eq!(cfg["paths"]["events_file"],json!(b));assert!(ensure_selected(&root,&cfg).is_err());assert!(!root.exists());}
 #[test]fn missing_custom_has_no_default(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let mut cfg=json!({"launcher":{"rules_mode":"custom"},"paths":{"events_file":null}});sync_path(&root,&mut cfg);assert!(active_path(&root,&cfg).as_os_str().is_empty());assert!(ensure_selected(&root,&cfg).is_err());assert_eq!(cfg["paths"]["events_file"],Value::Null);assert!(!root.exists());}
 #[test]fn custom_with_official_filename_is_not_created(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let p=root.join("external").join("Events.official.jsonc");let cfg=json!({"launcher":{"rules_mode":"custom"},"paths":{"events_file":p}});assert!(ensure_selected(&root,&cfg).is_err());assert!(!root.exists());}
}
