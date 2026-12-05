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
pub struct Store{path:PathBuf,good:Arc<Catalog>,good_text:String,pub error:Option<String>,last_seen:Option<String>,blocked_v3:bool}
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
  Ok(Self{path,good:Arc::new(good),good_text,error,last_seen,blocked_v3:false})
 }
 pub fn refresh(&mut self)->Arc<Catalog>{
  match read(&self.path){
   Ok(raw) if self.last_seen.as_ref()==Some(&raw)=>{},
   Ok(raw)=>{self.last_seen=Some(raw.clone());match Catalog::parse(&raw){Ok(c)=>{self.good=Arc::new(c);self.good_text=raw;self.error=None;self.blocked_v3=false;},Err(e)=>{if e==crate::rule_inspect::NOT_RUNNABLE{self.blocked_v3=true;}self.error=Some(e)}}},
   Err(e)=>{self.last_seen=None;self.error=Some(e)}
  }
  if self.blocked_v3{Arc::new(Catalog::default())}else{self.good.clone()}
 }
 pub fn document(&mut self)->serde_json::Value{
  self.refresh();serde_json::json!({"text":self.last_seen,"last_good":self.good_text,"error":self.error,"parsed":crate::catalog::parse_jsonc(&self.good_text).ok()})
 }
 pub fn save(&mut self,expected:&str,new:&str)->Result<(),SaveError>{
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
