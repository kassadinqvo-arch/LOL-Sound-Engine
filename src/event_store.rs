//! Single writer for the local JSONC document; retain last validated catalog.
use crate::catalog::Catalog;
use std::{fs,io::{Read,Write},path::{Path,PathBuf},sync::Arc};
const LIMIT:u64=1024*1024;
fn read(path:&Path)->Result<String,String>{
 let mut raw=String::new();fs::File::open(path).map_err(|e|e.to_string())?.take(LIMIT+1).read_to_string(&mut raw).map_err(|e|e.to_string())?;
 if raw.len() as u64>LIMIT{return Err("Events file exceeds 1 MiB".into());}Ok(raw)
}
fn sidecar(path:&Path,suffix:&str)->PathBuf{let mut name=path.as_os_str().to_os_string();name.push(suffix);name.into()}
fn replace(path:&Path,text:&str)->Result<(),String>{
 let tmp=sidecar(path,&format!(".{}.tmp",uuid::Uuid::new_v4()));
 let result=(||->std::io::Result<()>{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(text.as_bytes())?;f.sync_all()?;drop(f);fs::rename(&tmp,path)})();
 if result.is_err(){let _=fs::remove_file(&tmp);}result.map_err(|e|e.to_string())
}
pub struct Store{path:PathBuf,good:Arc<Catalog>,good_text:String,pub error:Option<String>,last_seen:Option<String>,blocked_v3:bool,manual_root:Option<PathBuf>,last_scan:std::time::Instant}
impl Store{
 pub fn open(path:PathBuf)->Result<Self,String>{
  let (good_text,good,error,last_seen)=match read(&path){
   Ok(raw) if crate::catalog::parse_jsonc(&raw).ok().is_some_and(|v|crate::rule_inspect::is_v3(&v))=>return Err(crate::rule_inspect::NOT_RUNNABLE.into()),
   Ok(raw)=>match Catalog::parse(&raw){
    Ok(c)=>(raw.clone(),c,None,Some(raw)),
    Err(e)=>{let backup=read(&sidecar(&path,".bak"))?;let c=Catalog::parse(&backup)?;(backup,c,Some(e),Some(raw))}
   },
   Err(e)=>{let backup=read(&sidecar(&path,".bak"))?;let c=Catalog::parse(&backup)?;(backup,c,Some(e),None)}
  };
  Ok(Self{path,good:Arc::new(good),good_text,error,last_seen,blocked_v3:false,manual_root:None,last_scan:std::time::Instant::now()})
 }
 pub fn open_manual(path:PathBuf,root:PathBuf)->Result<Self,String>{let raw=read(&path)?;let doc=crate::catalog::parse_jsonc(&raw)?;let good=crate::rule_inspect::manual_catalog(&doc,&root)?;Ok(Self{path,good:Arc::new(good),good_text:raw.clone(),error:None,last_seen:Some(raw),blocked_v3:false,manual_root:Some(root),last_scan:std::time::Instant::now()})}
 pub fn refresh(&mut self)->Arc<Catalog>{
  if let Some(root)=&self.manual_root{
   let raw=read(&self.path);if self.last_scan.elapsed()<std::time::Duration::from_secs(2)&&raw.as_ref().ok()==self.last_seen.as_ref(){return self.good.clone();}
   self.last_scan=std::time::Instant::now();match raw{Ok(raw)=>{self.last_seen=Some(raw.clone());match crate::catalog::parse_jsonc(&raw).and_then(|v|crate::rule_inspect::manual_catalog(&v,root)){Ok(c)=>{self.good=Arc::new(c);self.good_text=raw;self.error=None;},Err(e)=>{self.good=Arc::new(Catalog::default());self.error=Some(e);}}},Err(e)=>{self.good=Arc::new(Catalog::default());self.last_seen=None;self.error=Some(e);}}return self.good.clone();
  }
  match read(&self.path){
   Ok(raw) if self.last_seen.as_ref()==Some(&raw)=>{},
   Ok(raw)=>{self.last_seen=Some(raw.clone());match Catalog::parse(&raw){Ok(c)=>{self.good=Arc::new(c);self.good_text=raw;self.error=None;self.blocked_v3=false;},Err(e)=>{if e==crate::rule_inspect::NOT_RUNNABLE{self.blocked_v3=true;}self.error=Some(e)}}},
   Err(e)=>{self.last_seen=None;self.error=Some(e)}
  }
  if self.blocked_v3{Arc::new(Catalog::default())}else{self.good.clone()}
 }
 pub fn set_pool_folder(&mut self,expected:&str,pool:&str,folder:Option<&Path>)->Result<(),String>{if self.manual_root.is_none(){return Err("不是 V3 手動模式".into());}save_v3_pool_folder(&self.path,expected,pool,folder)?;self.last_seen=None;self.refresh();Ok(())}
 pub fn document(&mut self)->serde_json::Value{
  self.refresh();serde_json::json!({"text":self.last_seen,"last_good":self.good_text,"error":self.error,"parsed":crate::catalog::parse_jsonc(&self.good_text).ok()})
 }
 pub fn save(&mut self,expected:&str,new:&str)->Result<(),SaveError>{
  if self.manual_root.is_some(){return Err(SaveError::Invalid("V3 手動模式：請停止引擎後由音效資源編輯原始規則".into()));}
  if new.len() as u64>LIMIT{return Err(SaveError::Invalid("Events file exceeds 1 MiB".into()));}
  let c=Catalog::parse(new).map_err(SaveError::Invalid)?;
  if read(&self.path).map_err(SaveError::Io)?!=expected{return Err(SaveError::Conflict);}
  self.refresh();replace(&sidecar(&self.path,".bak"),&self.good_text).map_err(SaveError::Io)?;
  if read(&self.path).map_err(SaveError::Io)?!=expected{return Err(SaveError::Conflict);}
  replace(&self.path,new).map_err(SaveError::Io)?;
  self.good=Arc::new(c);self.good_text=new.into();self.last_seen=Some(new.into());self.error=None;self.blocked_v3=false;Ok(())
 }
}
pub enum SaveError{Conflict,Invalid(String),Io(String)}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn keeps_comments_and_last_good(){
  let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir(&dir).unwrap();let p=dir.join("Events.jsonc");
  let a="{\"events\":{}}";let b="{// 說明\n\"events\":{}}";fs::write(&p,a).unwrap();let mut s=Store::open(p.clone()).unwrap();
  assert!(s.save(a,b).is_ok());assert_eq!(read(&p).unwrap(),b);assert_eq!(read(&sidecar(&p,".bak")).unwrap(),a);
  assert!(matches!(s.save(a,b),Err(SaveError::Conflict)));fs::write(&p,"broken").unwrap();assert!(s.refresh().events.is_empty());assert!(s.error.is_some());assert!(s.save("broken",b).is_ok());assert_eq!(read(&sidecar(&p,".bak")).unwrap(),b);fs::remove_dir_all(dir).unwrap();
 }
}

pub fn import_document(source:&Path,target:&Path)->Result<usize,String>{
 let raw=read(source)?;let c=Catalog::parse(&raw)?;
 if target.exists(){let old=read(target)?;if old==raw{return Ok(c.events.len());}let backup=sidecar(target,&format!(".before-import-{}.bak",uuid::Uuid::new_v4()));replace(&backup,&old)?;if Catalog::parse(&old).is_ok(){replace(&sidecar(target,".bak"),&old)?;}}
 replace(target,&raw)?;Ok(c.events.len())
}
#[cfg(test)]mod import_tests{use super::*;#[test]fn rejects_invalid_and_preserves_comments(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir(&dir).unwrap();let target=dir.join("Events.jsonc");let src=dir.join("input.jsonc");fs::write(&target,"{\"events\":{}}").unwrap();fs::write(&src,"bad").unwrap();assert!(import_document(&src,&target).is_err());assert_eq!(read(&target).unwrap(),"{\"events\":{}}");let raw="{// imported\n\"events\":{}}";fs::write(&src,raw).unwrap();assert_eq!(import_document(&src,&target).unwrap(),0);assert_eq!(read(&target).unwrap(),raw);fs::remove_dir_all(dir).unwrap();}}

#[cfg(test)]mod v3_guard{use super::*;#[test]fn never_fallback_from_v3_to_old_rules(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&dir).unwrap();let p=dir.join("Events.jsonc");let old=r#"{"events":{"TEST":{"display_name":"test","channel":"main","priority":1,"audio":{"mode":"files"}}}}"#;let v3=r#"{"rule_schema":{"version":3},"events":{}}"#;fs::write(&p,old).unwrap();fs::write(sidecar(&p,".bak"),old).unwrap();let mut store=Store::open(p.clone()).unwrap();assert_eq!(store.refresh().events.len(),1);fs::write(&p,v3).unwrap();assert!(store.refresh().events.is_empty());assert!(Store::open(p.clone()).is_err());fs::write(&p,"broken").unwrap();assert!(store.refresh().events.is_empty());fs::write(&p,old).unwrap();assert_eq!(store.refresh().events.len(),1);fs::remove_dir_all(dir).unwrap();}}

// Separate editor for migration documents. Only one pool's folder override can change;
// the runnable Catalog validator deliberately rejects V3 until the executor is complete.
pub fn save_v3_pool_folder(path:&Path,expected:&str,pool:&str,folder:Option<&Path>)->Result<(),String>{
 let raw=read(path)?;if raw!=expected{return Err("規則已由其他程式修改，請重新讀取".into());}
 let doc=crate::catalog::parse_jsonc(&raw)?;
 if !crate::rule_inspect::is_v3(&doc)||!doc["audio_pools"].get(pool).is_some_and(serde_json::Value::is_object){return Err("找不到 V3 音效池".into());}
 if let Some(dir)=folder{if !dir.is_absolute()||!dir.is_dir(){return Err("請選擇存在的絕對資料夾路徑".into());}}
 let value=folder.map_or(serde_json::Value::Null,|p|serde_json::json!(p));
 let new=crate::jsonc_edit::merge_value(&raw,&["audio_pools".into(),pool.into(),"folder_override".into()],&value)?;
 if new==raw{return Ok(());}
 let parsed=crate::catalog::parse_jsonc(&new)?;
 let mut wanted=doc;wanted["audio_pools"][pool]["folder_override"]=value;
 if parsed!=wanted{return Err("素材設定變更範圍不正確".into());}
 if new.len() as u64>LIMIT{return Err("Events file exceeds 1 MiB".into());}
 if read(path)?!=expected{return Err("規則已由其他程式修改，請重新讀取".into());}
 replace(&sidecar(path,".assets.bak"),&raw)?;
 if read(path)?!=expected{return Err("規則已由其他程式修改，請重新讀取".into());}
 replace(path,&new)
}
#[cfg(test)]mod v3_asset_tests{use super::*;use serde_json::json;
 #[test]fn pool_folder_edit_preserves_other_rules_and_comments(){
  let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&root).unwrap();
  let p=root.join("Events.jsonc");let raw=r#"{
 // keep this comment
 "rule_schema":{"version":3},"events":{},
 "audio_pools":{"A":{"selection":"fixed"},"B":{"selection":"shuffle_bag"}}
 }"#;
  fs::write(&p,raw).unwrap();
  save_v3_pool_folder(&p,raw,"A",Some(&root)).unwrap();
  let new=read(&p).unwrap();assert!(new.contains("// keep this comment"));
  let d=crate::catalog::parse_jsonc(&new).unwrap();assert_eq!(d["audio_pools"]["A"]["folder_override"],json!(root));assert_eq!(d["audio_pools"]["B"],json!({"selection":"shuffle_bag"}));
  assert!(save_v3_pool_folder(&p,raw,"B",Some(&root)).is_err());
  save_v3_pool_folder(&p,&new,"A",None).unwrap();
  assert!(crate::catalog::parse_jsonc(&read(&p).unwrap()).unwrap()["audio_pools"]["A"]["folder_override"].is_null());fs::remove_dir_all(root).unwrap();
 }
}

 // Commit the original rule and settings together; retain a unique backup
 // and restore the original rule if saving settings fails.
 pub fn commit_root_migration(path:&Path,expected:&str,updated:&str,settings:&Path,cfg:&serde_json::Value)->Result<(),String>{
  if updated.len() as u64>LIMIT{return Err("Events file exceeds 1 MiB".into());}
  if read(path)?!=expected{return Err("規則已由其他程式修改，請重新讀取".into());}
  if expected==updated{return crate::jsonc_edit::save_settings(settings,cfg);}
  let backup=sidecar(path,&format!(".before-path-change-{}.bak",uuid::Uuid::new_v4()));
  let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&backup).map_err(|e|e.to_string())?;
  f.write_all(expected.as_bytes()).and_then(|_|f.sync_all()).map_err(|e|e.to_string())?;drop(f);
  if read(path)?!=expected{return Err("規則已由其他程式修改，請重新讀取".into());}
  replace(path,updated)?;
  if let Err(e)=crate::jsonc_edit::save_settings(settings,cfg){
   if read(path).ok().as_deref()!=Some(updated){return Err(format!("設定儲存失敗：{e}；規則已被外部程式變更，請使用備份：{}",backup.display()));}
   if let Err(restore)=replace(path,expected){return Err(format!("設定儲存失敗：{e}；規則還原失敗：{restore}；備份：{}",backup.display()));}
   return Err(format!("設定儲存失敗，已還原原始規則：{e}"));
  }Ok(())
 }
 #[cfg(test)]mod migration_tests{use super::*;
  #[test]fn rollback_on_settings_failure(){
   let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&dir).unwrap();
   let p=dir.join("Events.jsonc");let raw="{\"events\":{}}";let next="{/* changed */\"events\":{}}";fs::write(&p,raw).unwrap();
   let invalid=dir.join("missing").join("Settings.jsonc");assert!(commit_root_migration(&p,raw,next,&invalid,&serde_json::json!({})).is_err());assert_eq!(read(&p).unwrap(),raw);
   let settings=dir.join("Settings.jsonc");assert!(commit_root_migration(&p,raw,next,&settings,&serde_json::json!({"paths":{"event_root":"new"}})).is_ok());assert_eq!(read(&p).unwrap(),next);assert!(commit_root_migration(&p,raw,next,&settings,&serde_json::json!({})).is_err());fs::remove_dir_all(dir).unwrap();
  }
 }
