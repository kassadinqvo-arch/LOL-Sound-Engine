//! Offline settings bundle. No arbitrary archive paths, no audio or wallpaper bytes.
use std::{collections::BTreeMap,path::{Path,PathBuf},fs,io::Write};
use serde::{Serialize,Deserialize};
const LIMIT:usize=16*1024*1024;
#[derive(Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
struct Bundle{version:u32,files:BTreeMap<String,String>}
fn files(root:&Path)->BTreeMap<String,PathBuf>{
 let mut out=BTreeMap::from([("settings".into(),root.join("Settings.jsonc")),("events".into(),root.join("Events.jsonc")),("official_events".into(),root.join("Events.official.jsonc"))]);
 let state=root.join("Data").join("shuffle.json");
 for (key,suffix) in [("output",".output.json"),("source",".source.json"),("volumes",".volumes.json"),("handoff",".handoff.json"),("bgm_policy",".bgm-policy.json"),("appearance",".appearance.json"),("port",".port.json")]{out.insert(key.into(),crate::background::sibling_path(&state,suffix));}
 out
}
fn read(p:&Path)->Result<String,String>{if fs::metadata(p).map_err(|e|e.to_string())?.len()>LIMIT as u64{return Err("file too large".into());}fs::read_to_string(p).map_err(|e|e.to_string())}
fn capture(root:&Path)->Result<Bundle,String>{
 let mut result=BTreeMap::new();for (key,p) in files(root){if p.exists(){result.insert(key,read(&p)?);}}
 Ok(Bundle{version:1,files:result})
}
fn replace(p:&Path,text:&str)->Result<(),String>{
 if let Some(dir)=p.parent(){fs::create_dir_all(dir).map_err(|e|e.to_string())?;}
 let tmp=crate::background::sibling_path(p,&format!(".{}.tmp",uuid::Uuid::new_v4()));
 let r=(||->std::io::Result<()>{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(text.as_bytes())?;f.sync_all()?;drop(f);fs::rename(&tmp,p)})();
 if r.is_err(){let _=fs::remove_file(tmp);}r.map_err(|e|e.to_string())
}
fn write_bundle(path:&Path,b:&Bundle)->Result<(),String>{let text=serde_json::to_string_pretty(b).map_err(|e|e.to_string())?;if text.len()>LIMIT{return Err("bundle too large".into());}replace(path,&text)}
pub fn export(root:&Path,target:&Path)->Result<(),String>{let bundle=capture(root)?;if !bundle.files.contains_key("settings"){return Err("save launcher settings first".into());}write_bundle(target,&bundle)}
fn validate(root:&Path,b:&Bundle)->Result<(),String>{
 if b.version!=1||!b.files.contains_key("settings")||b.files.keys().any(|k|!files(root).contains_key(k)){return Err("unsupported or incomplete settings bundle".into());}
 for (key,raw) in &b.files{match key.as_str(){
  "settings"=>{let temp=root.join(format!(".validate-{}.jsonc",uuid::Uuid::new_v4()));replace(&temp,raw)?;let result=crate::Config::load(&temp).map(|_|()).map_err(|e|e.to_string());let _=fs::remove_file(temp);result?;},
  "events"|"official_events"=>{crate::catalog::Catalog::parse(raw)?;},
  "output"=>{let _:crate::OutputSettings=serde_json::from_str(raw).map_err(|e|e.to_string())?;},
  "source"=>{let _:crate::game_source::SourceConfig=serde_json::from_str(raw).map_err(|e|e.to_string())?;},
  "volumes"=>{let v:crate::volumes::Volumes=serde_json::from_str(raw).map_err(|e|e.to_string())?;if !v.valid(){return Err("invalid volumes".into());}},
  "handoff"=>{let v:crate::profiles::Profiles=serde_json::from_str(raw).map_err(|e|e.to_string())?;v.validate()?;},
  "bgm_policy"=>{let v:crate::bgm_policy::Policy=serde_json::from_str(raw).map_err(|e|e.to_string())?;if !v.valid(){return Err("invalid BGM policy".into());}},
  "appearance"=>{let v:crate::appearance::Appearance=serde_json::from_str(raw).map_err(|e|e.to_string())?;if !v.valid(){return Err("invalid appearance".into());}let state=root.join("Data").join("shuffle.json");if v.layers.iter().any(|l|crate::appearance::asset(&state,&l.id).is_none()){return Err("wallpaper media missing; copy AppearanceMedia first".into());}},
  "port"=>{let p:u16=serde_json::from_str(raw).map_err(|e|e.to_string())?;if p<1024||[8787,2999].contains(&p){return Err("invalid port".into());}},_=>return Err("unknown bundle key".into())
 }}Ok(())
}
pub fn import(root:&Path,source:&Path)->Result<PathBuf,String>{
 let incoming:Bundle=serde_json::from_str(&read(source)?).map_err(|e|e.to_string())?;validate(root,&incoming)?;
 let old=capture(root)?;let backup=root.join("Data").join(format!("settings-before-import-{}.json",uuid::Uuid::new_v4()));write_bundle(&backup,&old)?;
 let targets=files(root);let mut touched=Vec::new();
 for (key,text) in &incoming.files{
  let path=&targets[key];touched.push(key.clone());if let Err(e)=replace(path,text){let mut rollback=Vec::new();for k in touched.iter().rev(){let p=&targets[k];let result=if let Some(raw)=old.files.get(k){replace(p,raw)}else if p.exists(){fs::remove_file(p).map_err(|e|e.to_string())}else{Ok(())};if let Err(e)=result{rollback.push(e);}}return Err(format!("import failed: {e}; backup: {}; rollback errors: {}",backup.display(),rollback.join("; ")));}
 }
 Ok(backup)
}
