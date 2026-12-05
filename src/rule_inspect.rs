//! V3 document inspection. Do not treat a rule definition as a runnable catalog.
use serde_json::{Value,json};
use std::{path::{Path,PathBuf},collections::BTreeMap,fs};
pub const NOT_RUNNABLE:&str="Events.jsonc V3：可檢視事件與素材，但狀態／動作執行器尚未完成；禁止自動播放，請保留舊系統。";
pub fn is_v3(v:&Value)->bool{v["rule_schema"]["version"].as_u64()==Some(3)}
pub(crate) fn lookup<'a>(mut v:&'a Value,mut path:&str)->Option<&'a Value>{
 loop{
  let o=v.as_object()?;
  let (key,next)=o.keys().filter_map(|k|if path==k{Some((k.as_str(),""))}else{path.strip_prefix(k.as_str()).and_then(|p|p.strip_prefix('.')).map(|p|(k.as_str(),p))}).max_by_key(|(k,_)|k.len())?;
  v=o.get(key)?;if next.is_empty(){return Some(v);}path=next;
 }
}
pub fn resolve<'a>(doc:&'a Value,mut v:&'a Value)->Result<&'a Value,String>{
 for _ in 0..32{
  if let Some(path)=v.get("ref").and_then(Value::as_str){v=lookup(doc,path).ok_or_else(||format!("規則引用不存在：{path}"))?;}else{return Ok(v);}
 }Err("規則引用循環或超過深度".into())
}
fn path_of(doc:&Value,v:&Value,root:&Path)->Result<PathBuf,String>{
 let p=PathBuf::from(resolve(doc,v)?.as_str().filter(|s|!s.is_empty()).ok_or("素材路徑不是字串")?);
 if p.is_absolute(){return Ok(p);}
 if p.components().any(|c|matches!(c,std::path::Component::ParentDir|std::path::Component::RootDir|std::path::Component::Prefix(_))){return Err("relative audio path escapes root".into());}
 let full=root.join(p);
 if let (Ok(base),Ok(actual))=(root.canonicalize(),full.canonicalize()){if !actual.starts_with(base){return Err("relative audio path escapes root through link".into());}}
 Ok(full)
}
fn file_row(key:&str,p:&Path)->Value{json!({"key":key,"path":p,"exists":p.is_file()})}
pub(crate) fn pool(doc:&Value,reference:&Value,root:&Path)->Result<Value,String>{
 let name=reference["ref"].as_str().and_then(|s|s.strip_prefix("audio_pools.")).ok_or("音效池必須引用 audio_pools")?;
 let p=resolve(doc,reference)?;
 let mut rows=Vec::new();let mut warnings=Vec::new();let mut directory=None;
 if let Some(keys)=p.get("sound_keys"){
  for key in resolve(doc,keys)?.as_array().ok_or("sound_keys 必須是陣列")?{
   let key=key.as_str().ok_or("無效音效 key")?;
   let raw=doc["parameters"]["sound"]["SOUNDS"][key].get("file").ok_or_else(||format!("音效 key 不存在：{key}"))?;
   rows.push(file_row(key,&path_of(doc,raw,root)?));
  }
 }else if let Some(dir)=p.get("directory"){
  let dir=path_of(doc,dir,root)?;directory=Some(dir.clone());
  let pattern=p["filename_regex"].as_str().ok_or("缺少 filename_regex")?;
  let rx=regex::RegexBuilder::new(pattern).case_insensitive(p["case_insensitive"]==true).size_limit(1024*1024).build().map_err(|e|format!("{name}: {e}"))?;
  let mut matches:BTreeMap<u64,(String,PathBuf)>=BTreeMap::new();
  if let Ok(entries)=fs::read_dir(&dir){
   for entry in entries.flatten().take(20000){
    let file=entry.path();if !entry.file_type().is_ok_and(|t|t.is_file())||!crate::catalog::valid_mp3(&file){continue;}
    let filename=entry.file_name().to_string_lossy().into_owned();
    let Some(cap)=rx.captures(&filename)else{continue};
    let index=cap.name("index").and_then(|m|m.as_str().parse::<u64>().ok()).unwrap_or(1).max(1);
    if index<p["min_index"].as_u64().unwrap_or(1){continue;}
    // Prefer standard two-digit suffix when explicitly requested. Stable tie breaking.
    let better=matches.get(&index).is_none_or(|(old,_)|{
     let standard=format!("{index:02}.mp3");
     let a=p["prefer_standard_two_digits"]==true&&filename.ends_with(&standard);
     let b=p["prefer_standard_two_digits"]==true&&old.ends_with(&standard);
     (a&&!b)||(a==b&&filename<*old)
    });
    if better{matches.insert(index,(filename,file));}
   }
  }else{warnings.push(format!("找不到或無法讀取資料夾：{}",dir.display()));}
  if !matches.contains_key(&1){if let Some(legacy)=p["legacy_01_if_missing"].as_str(){let file=dir.join(legacy);if file.is_file(){matches.insert(1,(legacy.into(),file));}}}
  for (index,(filename,file)) in matches{
   // UI lists actual files, not fabricated runtime sound keys.
   rows.push(json!({"key":null,"index":index,"name":filename,"path":file,"exists":true}));
  }
 }else{return Err(format!("音效池 {name} 缺少素材定義"));}
 let override_dir=p.get("folder_override").filter(|v|!v.is_null()).map(|v|path_of(doc,v,root)).transpose()?;
 let original_directory=directory.clone();
 if let Some(dir)=&override_dir{
  let old_rows=std::mem::take(&mut rows);
  warnings.clear();
  // An override is a dedicated pool folder: enumerate all MP3s, not the old filename regex.
  // Preserve the known key/index on matching names; never guess a voice profile for a new file.
  let mut files=Vec::new();
  if let Ok(entries)=fs::read_dir(dir){
   for entry in entries.flatten().take(20000){
    let file=entry.path();if entry.file_type().is_ok_and(|t|t.is_file())&&crate::catalog::valid_mp3(&file){files.push(file);}
   }
   files.sort_by(|a,b|a.file_name().cmp(&b.file_name()));
   for file in files{
    let filename=file.file_name().and_then(|s|s.to_str()).unwrap_or("");
    let old=old_rows.iter().find(|row|row["path"].as_str().and_then(|s|Path::new(s).file_name()).and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case(filename)));
    let mut row=old.cloned().unwrap_or_else(||json!({"key":null,"index":null,"name":filename}));
    row["path"]=json!(file);row["exists"]=json!(true);rows.push(row);
   }
   if rows.is_empty(){warnings.push("資料夾沒有 MP3".into());}
  }else{warnings.push(format!("找不到或無法讀取自訂資料夾：{}",dir.display()));}
  directory=Some(dir.clone());
 }
 Ok(json!({"id":name,"selection":p["selection"],"directory":directory,"original_directory":original_directory,"folder_override":override_dir,"files":rows,"warnings":warnings}))
}
pub fn inspect(doc:&Value,root:&Path)->Result<Value,String>{
 if !is_v3(doc){return Err("不是 V3 規則".into());}
 let events=doc["events"].as_object().ok_or("V3 缺少 events")?;
 if events.len()>512{return Err("事件過多".into());}
 let mut rows=Vec::new();
 for (id,e) in events{
  let channel=e["channel"].as_str().filter(|s|matches!(*s,"main"|"exception")).ok_or_else(||format!("{id}: 無效 channel"))?;
  let priority=if channel=="main"{let n=crate::expressions::evaluate(doc,&Value::Null,&e["priority"]).and_then(|v|v.as_f64()).filter(|n|n.is_finite()&&(1.0..=7.0).contains(n)).ok_or_else(||format!("{id}: 無效 priority"))?;json!(n)}else{Value::Null};
  let audio=&e["audio"];
  let mut pools=Vec::new();
  if audio.get("ref").is_some(){pools.push(pool(doc,audio,root)?);}
  else if audio["select"]=="by_confirmed_self_champion"{for variant in ["non_female","female"]{let mut p=pool(doc,&audio[variant],root)?;p["variant"]=json!(variant);pools.push(p);}}
  else{return Err(format!("{id}: 尚未支援的音效池選擇方式"));}
  rows.push(json!({"id":id,"display_name":e["display_name"],"channel":channel,"priority":priority,"enabled":e["enabled"],"source":e["trigger"]["source"],"ui_group":e["ui_group"],"pools":pools}));
 }
 Ok(json!({"events":rows,"runtime_supported":false,"notice":NOT_RUNNABLE}))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn dotted_keys_and_reference_chain(){let d=json!({"a":{"b.c":4.25,"next":{"ref":"a.b.c"}}});assert_eq!(resolve(&d,&json!({"ref":"a.next"})).unwrap(),&json!(4.25));assert!(resolve(&d,&json!({"ref":"a.missing"})).is_err());}
 #[test]fn variants_scan_and_fractional_preview(){let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&root).unwrap();fs::write(root.join("tone02.mp3"),b"x").unwrap();fs::write(root.join("tone10.mp3"),b"x").unwrap();fs::write(root.join("other.mp3"),b"x").unwrap();let d=json!({"rule_schema":{"version":3},"parameters":{"priority":6.5,"sound":{"SOUNDS":{"F":{"file":"missing.mp3"}}}},"audio_pools":{"N":{"selection":"sequential","directory":".","filename_regex":r"^tone(?P<index>\d+)\.mp3$"},"F":{"selection":"fixed","sound_keys":["F"]}},"events":{"TEST":{"channel":"main","display_name":"test","priority":{"ref":"parameters.priority"},"audio":{"select":"by_confirmed_self_champion","non_female":{"ref":"audio_pools.N"},"female":{"ref":"audio_pools.F"}}}}});let v=inspect(&d,&root).unwrap();assert_eq!(v["events"][0]["priority"],6.5);assert_eq!(v["events"][0]["pools"][0]["files"].as_array().unwrap().len(),2);assert_eq!(v["events"][0]["pools"][0]["files"][0]["index"],2);assert_eq!(v["events"][0]["pools"][1]["files"][0]["exists"],false);assert_eq!(v["runtime_supported"],false);assert!(matches!(crate::catalog::Catalog::parse(&d.to_string()),Err(e) if e.contains("V3")));fs::remove_dir_all(root).unwrap();}
}

#[cfg(test)]mod override_tests{use super::*;
 #[test]fn dedicated_folder_scans_arbitrary_mp3_and_keeps_known_key(){
  let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());fs::create_dir_all(&root).unwrap();
  for file in ["old.mp3","new name.MP3","ignore.txt"]{fs::write(root.join(file),b"test").unwrap();}
  let doc=json!({"rule_schema":{"version":3},"parameters":{"sound":{"SOUNDS":{"A":{"file":"old.mp3"}}}},"audio_pools":{"A":{"selection":"fixed","sound_keys":["A"],"folder_override":root}},"events":{"A":{"channel":"main","priority":1,"audio":{"ref":"audio_pools.A"}}}});
  let result=inspect(&doc,&root).unwrap();let rows=result["events"][0]["pools"][0]["files"].as_array().unwrap();assert_eq!(rows.len(),2);assert!(rows.iter().any(|r|r["key"]=="A"));assert!(rows.iter().any(|r|r["key"].is_null()));fs::remove_dir_all(root).unwrap();
 }
}

pub fn inspect_basic(doc:&Value,root:&Path)->Result<Value,String>{
 let c=crate::catalog::Catalog::parse(&doc.to_string())?;
 let mut rows=Vec::new();
 for (id,d) in &c.events{
  let raw=&doc["events"][id];let files:Vec<_>=c.files(id,root).iter().map(|p|file_row(id,p)).collect();
  rows.push(json!({"id":id,"display_name":d.display_name,"channel":d.channel,"priority":d.priority,"enabled":d.enabled,"source":raw["trigger"]["event"],"ui_group":null,"pools":[{"id":id,"files":files,"selection":raw["audio"]["selection"],"directory":d.audio.folder_path.as_ref().map(|p|root.join(p))}]}));
 }
 Ok(json!({"events":rows,"runtime_supported":true}))
}

// Manual catalog projection: strictly no automatic triggers or decisions.
// Keep all V3 rule definitions in the original file.
pub fn manual_catalog(doc:&Value,root:&Path)->Result<crate::catalog::Catalog,String>{
 let inspected=inspect(doc,root)?;let mut entries=serde_json::Map::new();
 for row in inspected["events"].as_array().ok_or("缺少 V3 events")?{
  let id=row["id"].as_str().ok_or("缺少 event ID")?;
  let files:Vec<Value>=row["pools"].as_array().into_iter().flatten().flat_map(|p|p["files"].as_array().into_iter().flatten()).filter(|f|f["exists"]==true).filter_map(|f|f["path"].as_str().and_then(|p|Path::new(p).canonicalize().ok()).map(|p|json!(p))).collect();
  entries.insert(id.into(),json!({"display_name":row["display_name"],"enabled":row["enabled"]!=false,"channel":row["channel"],"priority":row["priority"].as_f64().unwrap_or(1.),"audio":{"mode":"files","file_paths":files,"selection":"fixed","volume":100}}));
 }
 crate::catalog::Catalog::parse(&json!({"events":entries}).to_string())
}
#[cfg(test)]mod manual_tests{use super::*;
 #[test]fn manual_projection_has_no_triggers_or_decisions(){let root=std::env::temp_dir();let d=json!({"rule_schema":{"version":3},"parameters":{"sound":{"SOUNDS":{"A":{"file":"missing.mp3"}}}},"audio_pools":{"A":{"sound_keys":["A"]}},"events":{"A":{"display_name":"A","channel":"main","priority":6.5,"audio":{"ref":"audio_pools.A"},"trigger":{"source":"semantic.kill"}}}});let c=manual_catalog(&d,&root).unwrap();assert!(c.events["A"].trigger.is_none());assert!(c.decisions.is_empty());}
}
