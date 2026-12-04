//! Windows default-device audio via rodio/CPAL WASAPI. No browser required.
use crate::{App,events::DeckView};
use std::{collections::{HashMap,HashSet},fs::File,io::BufReader,path::{Path,PathBuf},sync::{Arc,atomic::Ordering},time::{Duration,Instant}};
use rodio::{Decoder,OutputStream,OutputStreamHandle,Sink,Source};
struct Voice{sink:Sink,duration:u64,start:f32,target:f32,current:f32,at:Instant,fade:Duration,seek:u64,finished:bool}
impl Voice{
 fn open(handle:&OutputStreamHandle,path:&Path)->Result<Self,String>{
  let src=Decoder::new(BufReader::new(File::open(path).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?;
  let duration=src.total_duration().map_or(0,|d|d.as_millis() as u64);let sink=Sink::try_new(handle).map_err(|e|e.to_string())?;
  sink.set_volume(0.0);sink.append(src);Ok(Self{sink,duration,start:0.0,target:0.0,current:0.0,at:Instant::now(),fade:Duration::ZERO,seek:0,finished:false})
 }
 fn gain(&mut self,target:f32,fade:u64){
  let now=Instant::now();let p=if self.fade.is_zero(){1.0}else{(now.saturating_duration_since(self.at).as_secs_f32()/self.fade.as_secs_f32()).clamp(0.,1.)};
  self.current=self.start+(self.target-self.start)*p;
  if (target-self.target).abs()>0.00001{self.start=self.current;self.target=target;self.at=now;self.fade=Duration::from_millis(fade);}
  if self.fade.is_zero(){self.current=self.target;}self.sink.set_volume(self.current);
 }
}
struct Plan{epoch:String,background:Option<(String,PathBuf,f64,u64,bool)>,decks:Vec<(DeckView,PathBuf,u64)>}
pub fn spawn(app:Arc<App>){
 let handle=tokio::runtime::Handle::current();
 std::thread::Builder::new().name("wasapi-audio".into()).spawn(move||{
  let mut stream=None;let mut voices:HashMap<String,Voice>=HashMap::new();let mut failures=HashSet::new();
  let mut next_retry=Instant::now();let mut bg:Option<(String,Voice)>=None;let mut bg_failed=None::<String>;
  while !*app.shutdown.borrow(){
   if !app.native_on.load(Ordering::Acquire){app.native_ready.store(false,Ordering::Release);voices.clear();failures.clear();bg=None;bg_failed=None;stream=None;std::thread::sleep(Duration::from_millis(100));continue;}
   if stream.is_none(){if Instant::now()<next_retry{std::thread::sleep(Duration::from_millis(100));continue;}match OutputStream::try_default(){Ok(s)=>{stream=Some(s);app.native_ready.store(true,Ordering::Release);},Err(e)=>{eprintln!("Native audio device: {e}");app.native_ready.store(false,Ordering::Release);next_retry=Instant::now()+Duration::from_secs(2);continue;}}}
   let Some((_,output))=stream.as_ref()else{continue};
   let plan=handle.block_on(async{
    let rt=app.runtime.lock().await;
    let background=rt.snap.track_id.as_ref().zip(rt.snap.track_name.as_ref()).and_then(|(id,name)|{let root=app.config.paths.bgm_default.canonicalize().ok()?;let p=root.join(name).canonicalize().ok()?;p.starts_with(&root).then(||(id.clone(),p,rt.snap.gain,rt.snap.fade_ms,rt.snap.active))});
    let decks=rt.snap.event_decks.iter().filter_map(|d|{let root=app.config.paths.event_root.as_ref()?.canonicalize().ok()?;let p=rt.mixer.file(&d.id)?.canonicalize().ok()?;if !p.starts_with(&root){return None;}let pos=rt.journal.position(&d.id).map_or(0,|(p,_)|p);Some((d.clone(),p,pos))}).collect();
    Plan{epoch:rt.snap.epoch.clone(),background,decks}
   });
   let mut reports=Vec::new();
   let wanted:HashSet<_>=plan.decks.iter().map(|(d,_,_)|d.id.clone()).collect();voices.retain(|id,_|wanted.contains(id));failures.retain(|id|wanted.contains(id));
   for (d,path,pos) in &plan.decks{
    if !voices.contains_key(&d.id)&&!failures.contains(&d.id){
     match Voice::open(output,path){Ok(v)=>{if *pos>0{let _=v.sink.try_seek(Duration::from_millis(*pos));}voices.insert(d.id.clone(),v);},Err(_)=>{failures.insert(d.id.clone());reports.push(serde_json::json!({"action":"event_failed","playback_id":d.id,"epoch":plan.epoch}));}}
    }
    if let Some(v)=voices.get_mut(&d.id){
     if let Some((seq,position))=d.seek{if seq!=v.seek{let _=v.sink.try_seek(Duration::from_millis(position));v.seek=seq;}}
     if d.paused{v.sink.pause();}else{v.sink.play();}v.gain(d.gain as f32,d.fade_ms);
     if v.sink.empty(){if !v.finished{v.finished=true;reports.push(serde_json::json!({"action":"event_ended","playback_id":d.id,"epoch":plan.epoch}));}}
     else{reports.push(serde_json::json!({"action":"event_position","playback_id":d.id,"epoch":plan.epoch,"position_ms":v.sink.get_pos().as_millis() as u64,"duration_ms":v.duration}));}
    }
   }
   if let Some((id,path,gain,fade,active))=plan.background{
    if bg.as_ref().is_none_or(|(old,_)|old!=&id)&&active&&bg_failed.as_ref()!=Some(&id){bg=None;match Voice::open(output,&path){Ok(v)=>bg=Some((id.clone(),v)),Err(_)=>{bg_failed=Some(id.clone());reports.push(serde_json::json!({"action":"failed","track_id":id,"epoch":plan.epoch}));}}}
    if let Some((old,v))=&mut bg{if old==&id{v.gain(gain as f32,fade);if v.sink.empty()&&!v.finished{v.finished=true;reports.push(serde_json::json!({"action":"ended","track_id":id,"epoch":plan.epoch}));}}}
    if !active&&bg.as_ref().is_some_and(|(_,v)|v.current<=0.00001&&v.target<=0.00001){bg=None;}
   }else{bg=None;bg_failed=None;}
   handle.block_on(async{if app.native_on.load(Ordering::Acquire){for report in reports{crate::player_report(&app,&report).await;}}});
   std::thread::sleep(Duration::from_millis(40));
  }
  app.native_ready.store(false,Ordering::Release);
 }).expect("native audio worker");
}
