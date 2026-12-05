//! Schema-scoped media path migration. No global string replacements.
use serde_json::{Value,json};
use std::path::{Path,PathBuf,Component};
type Leaf=(Vec<String>,String);
fn leaf(v:&Value,p:Vec<String>,out:&mut Vec<Leaf>){if let Some(s)=v.as_str(){out.push((p,s.to_owned()));}}
fn array(v:&Value,p:Vec<String>,out:&mut Vec<Leaf>){if let Some(a)=v.as_array(){for (i,x) in a.iter().enumerate(){let mut k=p.clone();k.push(i.to_string());leaf(x,k,out);}}}
fn keys(a:&[&str])->Vec<String>{a.iter().map(|x|x.to_string()).collect()}
fn leaves(doc:&Value,overrides:bool)->Vec<Leaf>{
 let mut out=Vec::new();
 if crate::rule_inspect::is_v3(doc){
  let s=&doc["parameters"]["sound"];
  if let Some(m)=s.as_object(){for (k,v) in m{
   if k.ends_with("_DIR")||k.ends_with("_SOUND"){leaf(v,keys(&["parameters","sound",k]),&mut out);}
   if k.ends_with("_DIRS"){array(v,keys(&["parameters","sound",k]),&mut out);}
  }}
  if let Some(m)=s["SOUNDS"].as_object(){for (k,v) in m{leaf(&v["file"],keys(&["parameters","sound","SOUNDS",k,"file"]),&mut out);}}
  if let Some(m)=doc["audio_pools"].as_object(){for (k,v) in m{
   leaf(&v["directory"],keys(&["audio_pools",k,"directory"]),&mut out);
   if overrides{leaf(&v["folder_override"],keys(&["audio_pools",k,"folder_override"]),&mut out);}
  }}
 }else if let Some(m)=doc["events"].as_object(){for (k,v) in m{
  leaf(&v["audio"]["folder_path"],keys(&["events",k,"audio","folder_path"]),&mut out);
  array(&v["audio"]["file_paths"],keys(&["events",k,"audio","file_paths"]),&mut out);
 }}
 out
}
fn clean(p:&Path)->bool{p.is_absolute()&&!p.components().any(|c|matches!(c,Component::ParentDir))}
fn same(a:Component<'_>,b:Component<'_>)->bool{
 #[cfg(windows)] {a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())}
 #[cfg(not(windows))] {a==b}
}
fn relative(p:&Path,root:&Path)->Option<PathBuf>{
 if !clean(p)||!clean(root){return None;}
 let mut it=p.components();for c in root.components(){if !same(it.next()?,c){return None;}}
 let mut suffix=PathBuf::new();for c in it{suffix.push(c.as_os_str());}Some(suffix)
}
pub fn rebase(v:&Value,old:&Path,new:&Path)->Option<Value>{
 let p=Path::new(v.as_str()?);let suffix=relative(p,old)?;
 let next=if suffix.as_os_str().is_empty(){new.to_owned()}else{new.join(suffix)};
 let next=next.to_str()?;if Some(next)==v.as_str(){None}else{Some(json!(next))}
}
// Derive only from original definitions, not individually assigned overrides.
// A drive root or ambiguous multi-drive hierarchy must never be used.
fn common_root(doc:&Value)->Option<PathBuf>{
 let mut dirs=leaves(doc,false).into_iter().filter_map(|(k,s)|{
  let p=PathBuf::from(s);if !clean(&p){return None;}
  let last=k.last()?.as_str();let file=last=="file"||last.ends_with("_SOUND")||k.iter().any(|x|x=="file_paths");
  if file{p.parent().map(Path::to_path_buf)}else{Some(p)}
 });
 let mut common=dirs.next()?;
 for d in dirs{while relative(&d,&common).is_none(){common=common.parent()?.to_owned();}}
 if common.parent().is_some()&&clean(&common){Some(common)}else{None}
}
pub struct Plan{pub text:String,pub count:usize,pub old:PathBuf,pub inferred:bool}
pub fn plan(raw:&str,configured:&Path,new:&Path)->Result<Plan,String>{
 if !clean(new){return Err("請選擇有效的絕對音效總目錄".into());}
 let doc=crate::catalog::parse_jsonc(raw)?;
 let originals=leaves(&doc,false);let absolute:Vec<_>=originals.iter().filter(|(_,s)|clean(Path::new(s))).collect();
 let already_new=!absolute.is_empty()&&absolute.iter().all(|(_,s)|relative(Path::new(s),new).is_some());
 let configured_matches=clean(configured)&&configured.parent().is_some()&&absolute.iter().any(|(_,s)|relative(Path::new(s),configured).is_some());
 // When the settings have no usable old root (fresh install), use the actual
 // rule document's common root. The GUI explicitly confirms inferred migration.
 let (old,inferred)=if configured_matches{(configured.to_owned(),false)}else if already_new||absolute.is_empty(){(new.to_owned(),false)}else{(common_root(&doc).ok_or("無法判定舊素材總目錄；請保留外部絕對路徑並先設定正確舊總目錄")?,true)};
 let edits:Vec<_>=if relative(new,&old).is_some_and(|p|p.as_os_str().is_empty()){vec![]}else{leaves(&doc,true).into_iter().filter_map(|(k,s)|rebase(&json!(s),&old,new).map(|v|(k,v))).collect()};
 let text=crate::jsonc_edit::replace_leaves(raw,&edits)?;
 if crate::rule_inspect::is_v3(&doc){crate::rule_inspect::manual_catalog(&crate::catalog::parse_jsonc(&text)?,new)?;}else{crate::catalog::Catalog::parse(&text)?;}
 Ok(Plan{text,count:edits.len(),old,inferred})
}
pub fn settings(cfg:&mut Value,old:&Path,new:&Path){
 cfg["paths"]["event_root"]=json!(new);
 if let Some(v)=rebase(&cfg["paths"]["bgm_default"],old,new){cfg["paths"]["bgm_default"]=v;}
 if let Some(m)=cfg["paths"]["bgm_categories"].as_object_mut(){for v in m.values_mut(){if let Some(next)=rebase(v,old,new){*v=next;}}}
 if let Some(m)=cfg["event_sounds"].as_object_mut(){for v in m.values_mut(){if let Some(next)=rebase(&v["file"],old,new){v["file"]=next;}}}
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn v3_actual_shape_and_comments(){
  let tmp=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let old=tmp.join("old");let new=tmp.join("new");let ext=tmp.join("external");
  let d=json!({"rule_schema":{"version":3},"parameters":{"sound":{"KILL_SOUND_DIR":old.join("kill"),"KILL_SOUND":old.join("kill/a.mp3"),"FEMALE_KILL_DIRS":[old.join("kill"),ext.clone()],"SOUNDS":{"A":{"file":old.join("kill/a.mp3"),"volume":80}},"MAIN_EXCEPTION_DUCK_RATIO":0.7}},"audio_pools":{"A":{"selection":"fixed","sound_keys":["A"],"folder_override":ext}},"events":{"A":{"channel":"main","priority":4.25,"display_name":"A","audio":{"ref":"audio_pools.A"}}},"priority_rules":{"note":old.join("kill")}});
  let raw=format!("{{/* keep */{}", &d.to_string()[1..]);let plan=plan(&raw,&old,&new).unwrap();assert_eq!(plan.count,4);assert!(plan.text.contains("/* keep */"));
  let n=crate::catalog::parse_jsonc(&plan.text).unwrap();assert_eq!(Path::new(n["parameters"]["sound"]["SOUNDS"]["A"]["file"].as_str().unwrap()).components().collect::<Vec<_>>(),new.join("kill").join("a.mp3").components().collect::<Vec<_>>());assert_eq!(n["parameters"]["sound"]["FEMALE_KILL_DIRS"][1],json!(ext));assert_eq!(n["audio_pools"],d["audio_pools"]);assert_eq!(n["priority_rules"],d["priority_rules"]);assert_eq!(n["events"],d["events"]);assert_eq!(n["parameters"]["sound"]["MAIN_EXCEPTION_DUCK_RATIO"],0.7);
 }
 #[test]fn first_selection_infers_root_and_preserves_relative(){
  let t=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());let old=t.join("old");let new=t.join("new");
  let d=json!({"events":{"A":{"display_name":"A","priority":1,"channel":"main","audio":{"mode":"mixed","folder_path":old.join("kill"),"file_paths":[old.join("a.mp3"),"relative.mp3"]}}}});
  let p=plan(&d.to_string(),&t.join("unset"),&new).unwrap();assert!(p.inferred);assert_eq!(p.old,old);assert_eq!(p.count,2);let n=crate::catalog::parse_jsonc(&p.text).unwrap();assert_eq!(n["events"]["A"]["audio"]["file_paths"][1],"relative.mp3");
  assert_eq!(plan(&p.text,&new,&new).unwrap().count,0);
 }
 #[test]fn no_prefix_collision_or_parent_escape(){
  let t=std::env::temp_dir();let old=t.join("audio");let new=t.join("new");
  assert!(rebase(&json!(t.join("audio_backup/a.mp3")),&old,&new).is_none());
  assert!(rebase(&json!(old.join("../secret.mp3")),&old,&new).is_none());
 }
}
