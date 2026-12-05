//! Bounded, local diagnostic log. Never log raw game payloads, player names,
// tokens, HTTP bodies or private absolute asset paths.
use crate::{App,Value,json};
use std::{fs,io::Write,sync::Mutex,time::{SystemTime,UNIX_EPOCH}};
static LOCK:Mutex<()>=Mutex::new(());
pub fn write(app:&App,kind:&str,details:Value){
 let Ok(_guard)=LOCK.lock()else{return};
 let Some(dir)=app.config.paths.shuffle_state.parent()else{return;};
 if fs::create_dir_all(dir).is_err(){return;}
 let path=dir.join("engine.log");
 if fs::metadata(&path).is_ok_and(|m|m.len()>2*1024*1024){
  let backup=dir.join("engine.log.1");let _=fs::remove_file(&backup);
  if fs::rename(&path,&backup).is_err(){return;}
 }
 let ts=SystemTime::now().duration_since(UNIX_EPOCH).map_or(0,|d|d.as_millis());
 if let Ok(mut file)=fs::OpenOptions::new().create(true).append(true).open(path){let _=writeln!(file,"{}",json!({"utc_ms":ts,"kind":kind,"detail":details}));}
}
