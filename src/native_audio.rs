//! Windows default-device audio via rodio/CPAL WASAPI. No browser required.
use crate::{App,events::DeckView};
use std::{collections::{HashMap,HashSet},fs::File,io::BufReader,path::{Path,PathBuf},sync::{Arc,atomic::Ordering},time::{Duration,Instant}};
use rodio::{Decoder,OutputStream,OutputStreamHandle,Sink,Source};
use cpal::traits::{HostTrait,DeviceTrait};
pub fn devices()->Vec<String>{
 let mut names:Vec<_>=cpal::default_host().output_devices().ok().into_iter().flatten().filter_map(|d|d.name().ok()).collect();names.sort();names.dedup();names
}
pub(crate) fn resolve_device(wanted:Option<&str>)->Option<(cpal::Device,String,bool)>{
 let host=cpal::default_host();
 if let Some(name)=wanted{if let Some(device)=host.output_devices().ok().and_then(|mut ds|ds.find(|d|d.name().ok().as_deref()==Some(name))){return Some((device,name.to_owned(),false));}}
 let device=host.default_output_device()?;let name=device.name().ok()?;Some((device,name,wanted.is_some()))
}
fn report_status(app:&App,msg:String){if let Ok(mut s)=app.native_status.lock(){*s=msg;}}
struct Voice{sink:Sink,duration:u64,start:f32,target:f32,current:f32,at:Instant,fade:Duration,seek:u64,finished:bool,last_position:u64,last_progress:Instant}
impl Voice{
 fn open(handle:&OutputStreamHandle,path:&Path)->Result<Self,String>{
  let src=Decoder::new(BufReader::new(File::open(path).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?;
  let duration=src.total_duration().map_or(0,|d|d.as_millis() as u64);let sink=Sink::try_new(handle).map_err(|e|e.to_string())?;
  sink.set_volume(0.0);sink.append(src);Ok(Self{sink,duration,start:0.0,target:0.0,current:0.0,at:Instant::now(),fade:Duration::ZERO,seek:0,finished:false,last_position:0,last_progress:Instant::now()})
 }
 fn stalled(&mut self,expected:bool)->bool{
  let pos=self.sink.get_pos().as_millis() as u64;
  if !expected||self.sink.empty()||pos!=self.last_position{self.last_position=pos;self.last_progress=Instant::now();return false;}
  self.last_progress.elapsed()>=Duration::from_secs(3)
 }
 fn gain(&mut self,target:f32,fade:u64){
  let now=Instant::now();let p=if self.fade.is_zero(){1.0}else{(now.saturating_duration_since(self.at).as_secs_f32()/self.fade.as_secs_f32()).clamp(0.,1.)};
  self.current=self.start+(self.target-self.start)*p;
  if (target-self.target).abs()>0.00001{self.start=self.current;self.target=target;self.at=now;self.fade=Duration::from_millis(fade);}
  if self.fade.is_zero(){self.current=self.target;}self.sink.set_volume(self.current);
 }
}
struct Plan{epoch:String,background:Option<(String,PathBuf,f64,u64,bool,u64,bool,Option<(u64,u64)>)>,decks:Vec<(DeckView,PathBuf,u64)>}
pub fn spawn(app:Arc<App>){
 let handle=tokio::runtime::Handle::current();
 std::thread::Builder::new().name("wasapi-audio".into()).spawn(move||{
  let mut stream=None;let mut voices:HashMap<String,Voice>=HashMap::new();let mut failures=HashSet::new();
  let mut next_retry=Instant::now();let mut bg:Option<(String,Voice)>=None;let mut bg_failed=None::<String>;
  let mut selected=None::<String>;let mut applied=None::<String>;let mut next_probe=Instant::now();let mut bg_resume=None::<(String,u64)>;let mut stalled=false;
  while !*app.shutdown.borrow(){
   if !app.native_on.load(Ordering::Acquire){app.native_ready.store(false,Ordering::Release);voices.clear();failures.clear();bg=None;bg_failed=None;stream=None;applied=None;report_status(&app,"Disabled".into());std::thread::sleep(Duration::from_millis(100));continue;}
   let wanted=app.native_device.lock().ok().and_then(|d|d.clone());
   let now=Instant::now();
   if stalled{app.native_ready.store(false,Ordering::Release);if let Some((id,v))=&bg{bg_resume=Some((id.clone(),v.sink.get_pos().as_millis() as u64));}voices.clear();failures.clear();bg=None;bg_failed=None;stream=None;applied=None;next_retry=now+Duration::from_millis(500);next_probe=next_retry;stalled=false;report_status(&app,"Audio progress stalled; reopening stream".into());}
   if wanted!=selected||now>=next_probe||(stream.is_none()&&now>=next_retry){
    selected=wanted.clone();next_probe=now+Duration::from_secs(2);
    let resolved=resolve_device(wanted.as_deref());
    let resolved_name=resolved.as_ref().map(|(_,name,_)|name.clone());
    if stream.is_none()||applied!=resolved_name{
     if let Some((device,name,fallback))=resolved{match OutputStream::try_from_device(&device){
      Ok(s)=>{if let Some((id,v))=&bg{bg_resume=Some((id.clone(),v.sink.get_pos().as_millis() as u64));}voices.clear();failures.clear();bg=None;bg_failed=None;stream=Some(s);applied=Some(name.clone());app.native_ready.store(true,Ordering::Release);report_status(&app,if fallback{format!("Requested device unavailable; using {name}")}else{format!("Playing via {name}")});},
      Err(e)=>{report_status(&app,format!("Cannot open device: {e}; current output: {}",applied.as_deref().unwrap_or("none")));next_retry=now+Duration::from_secs(2);}
     }}else{report_status(&app,"No output device available".into());next_retry=now+Duration::from_secs(2);}
    }else if let Some((_,name,fallback))=resolved{report_status(&app,if fallback{format!("Requested device unavailable; using {name}")}else{format!("Playing via {name}")});}
   }
   if stream.is_none(){std::thread::sleep(Duration::from_millis(100));continue;}
   let Some((_,output))=stream.as_ref()else{continue};
   let plan=handle.block_on(async{
    let rt=app.runtime.lock().await;
    let background=rt.snap.track_id.as_ref().zip(rt.snap.track_name.as_ref()).and_then(|(id,name)|{let root=app.bgm_path(rt.snap.category).canonicalize().ok()?;let p=root.join(name).canonicalize().ok()?;p.starts_with(&root).then(||(id.clone(),p,rt.snap.gain,rt.snap.fade_ms,rt.snap.active,rt.snap.background_position_ms,rt.snap.background_paused,rt.snap.background_seek))});
    let decks=rt.snap.event_decks.iter().filter_map(|d|{let p=rt.mixer.file(&d.id)?.canonicalize().ok()?;if !p.is_file()||!crate::catalog::valid_mp3(&p){return None;}let pos=rt.journal.position(&d.id).map_or(0,|(p,_)|p);Some((d.clone(),p,pos))}).collect();
    Plan{epoch:rt.snap.epoch.clone(),background,decks}
   });
   let mut reports=Vec::new();
   let wanted:HashSet<_>=plan.decks.iter().map(|(d,_,_)|d.id.clone()).collect();voices.retain(|id,_|wanted.contains(id));failures.retain(|id|wanted.contains(id));
   for (d,path,pos) in &plan.decks{
    if !voices.contains_key(&d.id)&&!failures.contains(&d.id){
     match Voice::open(output,path){Ok(v)=>{if *pos>0{let _=v.sink.try_seek(Duration::from_millis(*pos));}voices.insert(d.id.clone(),v);},Err(_)=>{failures.insert(d.id.clone());reports.push(serde_json::json!({"action":"event_failed","playback_id":d.id,"epoch":plan.epoch}));}}
    }
    if let Some(v)=voices.get_mut(&d.id){
     if let Some((seq,position))=d.seek{if seq!=v.seek{if v.sink.try_seek(Duration::from_millis(position)).is_ok(){v.seek=seq;}else{report_status(&app,"音效跳轉失敗".into());}}}
     if d.paused{v.sink.pause();}else{v.sink.play();}v.gain(d.gain as f32,d.fade_ms);
     stalled|=v.stalled(!d.paused&&!v.finished);
     if v.sink.empty(){if !v.finished{v.finished=true;reports.push(serde_json::json!({"action":"event_ended","playback_id":d.id,"epoch":plan.epoch}));}}
     else{reports.push(serde_json::json!({"action":"event_position","playback_id":d.id,"epoch":plan.epoch,"position_ms":v.sink.get_pos().as_millis() as u64,"duration_ms":v.duration}));}
    }
   }
   if let Some((id,path,gain,fade,active,position,paused,seek))=plan.background{
    if bg.as_ref().is_none_or(|(old,_)|old!=&id)&&active&&bg_failed.as_ref()!=Some(&id){bg=None;match Voice::open(output,&path){Ok(v)=>{let pos=bg_resume.take().filter(|(old,_)|old==&id).map_or(position,|_|position);if pos>0{let _=v.sink.try_seek(Duration::from_millis(pos));}bg=Some((id.clone(),v));},Err(_)=>{bg_failed=Some(id.clone());reports.push(serde_json::json!({"action":"failed","track_id":id,"epoch":plan.epoch}));}}}
    if let Some((old,v))=&mut bg{if old==&id{if let Some((seq,pos))=seek{if seq!=v.seek{if v.sink.try_seek(Duration::from_millis(pos)).is_ok(){v.seek=seq;}else{report_status(&app,"背景音樂跳轉失敗".into());}}}if paused{v.sink.pause();}else{v.sink.play();}v.gain(gain as f32,fade);stalled|=v.stalled(active&&!paused&&!v.finished);if active&&!v.sink.empty(){reports.push(serde_json::json!({"action":"background_position","track_id":id,"epoch":plan.epoch,"position_ms":v.sink.get_pos().as_millis() as u64,"duration_ms":v.duration}));}if v.sink.empty()&&!v.finished{v.finished=true;reports.push(serde_json::json!({"action":"ended","track_id":id,"epoch":plan.epoch}));}}}
    if !active&&bg.as_ref().is_some_and(|(_,v)|v.current<=0.00001&&v.target<=0.00001){bg=None;}
   }else{bg=None;bg_failed=None;}
   handle.block_on(async{if !stalled&&app.native_on.load(Ordering::Acquire){for report in reports{crate::player_report(&app,&report).await;}}});
   std::thread::sleep(Duration::from_millis(40));
  }
  app.native_ready.store(false,Ordering::Release);
 }).expect("native audio worker");
}

// Independent Windows preview. No MAIN/EXCEPTION admission, ducking, or shuffle consumption.
pub fn spawn_preview(app:Arc<App>){
 let handle=tokio::runtime::Handle::current();
 std::thread::Builder::new().name("wasapi-preview".into()).spawn(move||{
  // Keep the resolved output name, not just the configured selector: default
  // output and unavailable-device fallback can change without a settings edit.
  let mut active:Option<(String,OutputStream,Sink,String,u64,u64)>=None;
  let mut next_report=Instant::now();
  let mut selected:Option<String>=None;
  let mut next_probe=Instant::now();
  while !*app.shutdown.borrow(){
   let item=handle.block_on(async{app.runtime.lock().await.preview_windows.clone()});
   let wanted=app.native_device.lock().ok().and_then(|d|d.clone());
   match item{
    None=>{active=None;next_probe=Instant::now();},
    Some(item)=>{
     let same_item=active.as_ref().is_some_and(|(id,_,_,_,_,_)|id==&item.view.id);
     if !same_item{active=None;}
     let now=Instant::now();
     if !same_item||wanted!=selected||now>=next_probe{
      selected=wanted.clone();next_probe=now+Duration::from_secs(2);
      let resolved=resolve_device(wanted.as_deref());
      let open=|device:&cpal::Device,resume:Duration|->Result<(OutputStream,Sink,u64),String>{
       let (stream,output)=OutputStream::try_from_device(device).map_err(|e|e.to_string())?;
       let source=Decoder::new(BufReader::new(File::open(&item.path).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?;
       let duration=source.total_duration().map_or(0,|d|d.as_millis() as u64);
       let sink=Sink::try_new(&output).map_err(|e|e.to_string())?;
       sink.pause();sink.set_volume(item.view.gain as f32);sink.append(source);
       if !resume.is_zero(){sink.try_seek(resume).map_err(|e|e.to_string())?;}
       Ok((stream,sink,duration))
      };
      match resolved{
       Some((device,name,_))=>{
        if active.as_ref().is_none_or(|(_,_,_,applied,_,_)|applied!=&name){
         let resume=active.as_ref().map(|(_,_,sink,_,_,_)|sink.get_pos()).unwrap_or_default();
         match open(&device,resume){
          Ok((stream,sink,duration))=>{
           let seq=active.as_ref().map_or(0,|(_,_,_,_,_,seq)|*seq);
           drop(active.take());if !item.view.paused{sink.play();}
           active=Some((item.view.id.clone(),stream,sink,name,duration,seq));
          },
          Err(e)=>{
           eprintln!("Windows preview output: {e}");
           if active.is_none(){handle.block_on(crate::finish_preview(&app,"windows",&item.view.id));}
          }
         }
        }
       },
       None=>{
        if active.is_none(){eprintln!("Windows preview: no audio output");handle.block_on(crate::finish_preview(&app,"windows",&item.view.id));}
       }
      }
     }
     if let Some((id,_,sink,_,duration,seq))=&mut active{
      if let Some((next,pos))=item.view.seek{if next!=*seq{match sink.try_seek(Duration::from_millis(pos)){Ok(())=>*seq=next,Err(e)=>{eprintln!("Windows preview seek: {e}");*seq=next;}}}}
      if item.view.paused{sink.pause();}else{sink.play();}
      sink.set_volume(item.view.gain as f32);
      if sink.empty(){handle.block_on(crate::finish_preview(&app,"windows",id));active=None;}
      else if now>=next_report{next_report=now+Duration::from_millis(250);handle.block_on(crate::preview_position(&app,"windows",id,sink.get_pos().as_millis() as u64,*duration,*seq));}
     }
    }
   }
   std::thread::sleep(Duration::from_millis(80));
  }
 }).expect("preview audio worker");
}
