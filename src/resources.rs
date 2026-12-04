//! Cache per-event resource lists; refresh automatically without a browser.
use crate::catalog::Catalog;
use std::{collections::HashMap,path::{Path,PathBuf},sync::Arc,time::{Duration,Instant}};
#[derive(Default)]
pub struct Resources{catalog:Option<Arc<Catalog>>,files:HashMap<String,Vec<PathBuf>>,last:Option<Instant>}
impl Resources{
 pub fn refresh(&mut self,c:Arc<Catalog>,root:&Path,force:bool){
  let changed=self.catalog.as_ref().is_none_or(|old|!Arc::ptr_eq(old,&c));
  if !force&&!changed&&self.last.is_some_and(|t|t.elapsed()<Duration::from_secs(2)){return;}
  self.files.retain(|id,_|c.events.contains_key(id));
  for (id,d) in &c.events{if force||changed||d.audio.auto_scan||!self.files.contains_key(id){self.files.insert(id.clone(),c.files(id,root));}}
  self.catalog=Some(c);self.last=Some(Instant::now());
 }
 pub fn files(&self,id:&str)->Vec<PathBuf>{self.files.get(id).cloned().unwrap_or_default()}
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn manual_and_auto_cache(){let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());std::fs::create_dir(&dir).unwrap();let c=Arc::new(Catalog::parse(r#"{"events":{"TEST":{"display_name":"test","channel":"main","priority":1,"audio":{"mode":"folder","folder_path":".","auto_scan":false}}}}"#).unwrap());let mut res=Resources::default();res.refresh(c.clone(),&dir,false);std::fs::write(dir.join("a.mp3"),b"x").unwrap();res.refresh(c.clone(),&dir,false);assert!(res.files("TEST").is_empty());res.refresh(c,&dir,true);assert_eq!(res.files("TEST").len(),1);std::fs::remove_dir_all(dir).unwrap();}
}
