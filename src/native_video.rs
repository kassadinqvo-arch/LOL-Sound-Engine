//! Native Windows Media Foundation background video, independent of engine audio.
// Decode on worker threads; only the newest frame is retained, even for very large files.
use std::{path::{Path,PathBuf},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU32,Ordering}},time::{Duration,Instant},thread,os::windows::ffi::OsStrExt};
use windows::{core::{PCWSTR,Interface},Win32::{Media::MediaFoundation::*,System::Com::{CoInitializeEx,CoUninitialize,COINIT_MULTITHREADED}}};
use eframe::egui;
use rodio::{OutputStream,Sink,buffer::SamplesBuffer};
type VResult<T> = Result<T,Box<dyn std::error::Error>>;
struct Frame{size:[usize;2],original:[usize;2],rgba:Vec<u8>}
struct Shared{quit:AtomicBool,paused:AtomicBool,width:AtomicU32,height:AtomicU32,volume:AtomicU32,frame:Mutex<Option<Frame>>,error:Mutex<Option<String>>}
pub struct Video{shared:Arc<Shared>,texture:Option<egui::TextureHandle>,original:egui::Vec2}
impl Video{
 pub fn new(path:PathBuf,ctx:egui::Context,size:[u32;2],volume:f32)->Self{
  let shared=Arc::new(Shared{quit:AtomicBool::new(false),paused:AtomicBool::new(false),width:AtomicU32::new(size[0]),height:AtomicU32::new(size[1]),volume:AtomicU32::new(volume.to_bits()),frame:Mutex::new(None),error:Mutex::new(None)});
  let worker=shared.clone();
  thread::spawn(move||{if let Err(e)=run(&path,&worker,&ctx){if let Ok(mut err)=worker.error.lock(){*err=Some(e.to_string());}ctx.request_repaint();}});
  Self{shared,texture:None,original:egui::Vec2::ZERO}
 }
 pub fn configure(&self,size:[u32;2],volume:f32,paused:bool){
  self.shared.width.store(size[0].max(1),Ordering::Relaxed);self.shared.height.store(size[1].max(1),Ordering::Relaxed);
  self.shared.volume.store(volume.to_bits(),Ordering::Relaxed);self.shared.paused.store(paused,Ordering::Release);
 }
 pub fn pause(&self,paused:bool){self.shared.paused.store(paused,Ordering::Release);}
 pub fn frame(&mut self,ctx:&egui::Context)->Option<(&egui::TextureHandle,egui::Vec2)>{
  let frame=self.shared.frame.lock().ok().and_then(|mut f|f.take());
  if let Some(f)=frame{self.original=egui::vec2(f.original[0] as f32,f.original[1] as f32);let img=egui::ColorImage::from_rgba_unmultiplied(f.size,&f.rgba);if let Some(t)=&mut self.texture{t.set(img,egui::TextureOptions::LINEAR);}else{self.texture=Some(ctx.load_texture("native wallpaper video",img,egui::TextureOptions::LINEAR));}}
  self.texture.as_ref().map(|t|(t,self.original))
 }
 pub fn error(&self)->Option<String>{self.shared.error.lock().ok().and_then(|e|e.clone())}
}
impl Drop for Video{fn drop(&mut self){self.shared.quit.store(true,Ordering::Release);}}
struct Com;
impl Drop for Com{fn drop(&mut self){unsafe{CoUninitialize();}}}
struct Mf;
impl Drop for Mf{fn drop(&mut self){unsafe{let _=MFShutdown();}}}
fn run(path:&Path,s:&Shared,ctx:&egui::Context)->VResult<()>{
 unsafe{CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;}let _com=Com;
 unsafe{MFStartup(MF_VERSION,MFSTARTUP_FULL)?;}let _mf=Mf;
 while !s.quit.load(Ordering::Acquire){
  if s.paused.load(Ordering::Acquire){thread::sleep(Duration::from_millis(30));continue;}
  unsafe{play_once(path,s,ctx)?;}
 }
 Ok(())
}
fn volume(s:&Shared)->f32{f32::from_bits(s.volume.load(Ordering::Relaxed)).clamp(0.,1.)}
fn wait_active(s:&Shared,clock:&mut Instant,sink:Option<&Sink>)->bool{
 let paused_at=Instant::now();let mut paused=false;
 while s.paused.load(Ordering::Acquire)&&!s.quit.load(Ordering::Acquire){
  if !paused{if let Some(a)=sink{a.pause();}paused=true;}
  thread::sleep(Duration::from_millis(20));
 }
 if paused{*clock+=paused_at.elapsed();if let Some(a)=sink{a.play();}}
 if let Some(a)=sink{a.set_volume(volume(s));}
 !s.quit.load(Ordering::Acquire)
}
unsafe fn play_once(path:&Path,s:&Shared,ctx:&egui::Context)->VResult<()>{
 let mut attrs=None;MFCreateAttributes(&mut attrs,2)?;let attrs=attrs.ok_or("Media Foundation attributes unavailable")?;
 attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,1)?;
 // Use an actual local path, not a URL or external network media.
 let wide:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();
 let reader=MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()),&attrs)?;
 let all=MF_SOURCE_READER_ALL_STREAMS.0 as u32;let video=MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;let audio=MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
 reader.SetStreamSelection(all,false)?;
 reader.SetStreamSelection(video,true)?;
 let typ=MFCreateMediaType()?;typ.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Video)?;typ.SetGUID(&MF_MT_SUBTYPE,&MFVideoFormat_RGB32)?;
 reader.SetCurrentMediaType(video,None,&typ)?;
 // The wallpaper has a separate output stream and never enters the event mixer.
 let mut output=None;let mut sink=None;let mut audio_format=None;
 if reader.GetNativeMediaType(audio,0).is_ok(){
  let configured=(||->VResult<(u16,u32)>{
   let at=MFCreateMediaType()?;at.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Audio)?;at.SetGUID(&MF_MT_SUBTYPE,&MFAudioFormat_PCM)?;at.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE,16)?;
   reader.SetCurrentMediaType(audio,None,&at)?;let current=reader.GetCurrentMediaType(audio)?;
   if current.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)?!=16{return Err("Unsupported wallpaper PCM format".into());}
   let channels=u16::try_from(current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?)?;let rate=current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
   if channels==0||rate==0{return Err("Invalid wallpaper audio format".into());}Ok((channels,rate))
  })();
  if let Ok(fmt)=configured{if let Ok((stream,handle))=OutputStream::try_default(){if let Ok(a)=Sink::try_new(&handle){a.set_volume(volume(s));if reader.SetStreamSelection(audio,true).is_ok(){output=Some(stream);sink=Some(a);audio_format=Some(fmt);}}}}
 }
 let _output=output; // Keep WASAPI stream alive for the sink.
 let mut clock=Instant::now();let mut first:Option<i64>=None;let mut last_video=None;let mut frames=0u64;
 let mut is_video=std::collections::HashMap::<u32,bool>::new();
 while wait_active(s,&mut clock,sink.as_ref()){
  let mut stream=0;let mut flags=0;let mut stamp=0;let mut sample=None;
  reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32,0,Some(&mut stream),Some(&mut flags),Some(&mut stamp),Some(&mut sample))?;
  if flags&(MF_SOURCE_READERF_ERROR.0 as u32)!=0{return Err("Media Foundation source reader error".into());}
  let video_stream=if let Some(v)=is_video.get(&stream){*v}else{
   let kind=reader.GetCurrentMediaType(stream).and_then(|t|t.GetGUID(&MF_MT_MAJOR_TYPE)).ok();
   let v=kind==Some(MFMediaType_Video);is_video.insert(stream,v);v
  };
  if flags&(MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)!=0{
   if video_stream||audio_format.is_none(){break;}
   let _=reader.SetStreamSelection(stream,false);continue;
  }
  let Some(sample)=sample else{continue;};
  if first.is_none(){first=Some(stamp);clock=Instant::now();}
  let ticks=stamp.saturating_sub(first.unwrap_or(stamp)).max(0) as u64;
  let due=Duration::from_nanos(ticks.saturating_mul(100));
  // Follow media timestamps; cap presentation queue to a single latest video frame.
  let lead=if video_stream{Duration::ZERO}else{Duration::from_millis(70)};
  while clock.elapsed().saturating_add(lead)<due{
   if !wait_active(s,&mut clock,sink.as_ref()){return Ok(());}
   thread::sleep((due.saturating_sub(clock.elapsed().saturating_add(lead))).min(Duration::from_millis(10)));
  }
  if video_stream{
   if clock.elapsed().saturating_sub(due)>Duration::from_millis(150)&&last_video.is_some_and(|t:Instant|t.elapsed()<Duration::from_millis(80)){continue;}
   let mt=reader.GetCurrentMediaType(video)?;
   let packed=mt.GetUINT64(&MF_MT_FRAME_SIZE)?;let width=(packed>>32)as usize;let height=(packed&0xffff_ffff)as usize;
   if width==0||height==0{return Err("Invalid video frame size".into());}
   let buf=sample.ConvertToContiguousBuffer()?;
   let target=[s.width.load(Ordering::Relaxed).max(1) as usize,s.height.load(Ordering::Relaxed).max(1) as usize];
   let scale=(target[0]as f64/width as f64).min(target[1]as f64/height as f64).min(1.);
   let size=[((width as f64*scale).round()as usize).max(1),((height as f64*scale).round()as usize).max(1)];
   let rgba=decode_rgb(&buf,&mt,[width,height],size)?;
   if let Ok(mut slot)=s.frame.lock(){*slot=Some(Frame{size,original:[width,height],rgba});}
   last_video=Some(Instant::now());frames+=1;ctx.request_repaint();
  }else if let (Some(a),Some((channels,rate)))=(sink.as_ref(),audio_format){
   // Pace audio with the same media timeline; bound queued chunks on slow output.
   while a.len()>8{if !wait_active(s,&mut clock,Some(a)){return Ok(());}thread::sleep(Duration::from_millis(10));}
   let b=sample.ConvertToContiguousBuffer()?;let mut ptr=std::ptr::null_mut();let mut len=0;b.Lock(&mut ptr,None,Some(&mut len))?;
   let data=if len>0&&!ptr.is_null(){std::slice::from_raw_parts(ptr,len as usize).chunks_exact(2).map(|c|i16::from_le_bytes([c[0],c[1]])).collect::<Vec<_>>()}else{vec![]};b.Unlock()?;
   if !data.is_empty(){a.append(SamplesBuffer::new(channels,rate,data));}
  }
 }
 if frames==0&&!s.quit.load(Ordering::Acquire){return Err("Video has no decodable frames".into());}
 if let Some(a)=sink.as_ref(){let until=Instant::now()+Duration::from_millis(200);while !a.empty()&&Instant::now()<until&&!s.quit.load(Ordering::Acquire){thread::sleep(Duration::from_millis(10));}}
 Ok(())
}
unsafe fn decode_rgb(buf:&IMFMediaBuffer,mt:&IMFMediaType,src:[usize;2],dst:[usize;2])->VResult<Vec<u8>>{
 let row=src[0].checked_mul(4).ok_or("Video stride overflow")?;
 let len=dst[0].checked_mul(dst[1]).and_then(|v|v.checked_mul(4)).ok_or("Video frame overflow")?;
 let mut out=vec![0u8;len];
 let copy_rows=|out:&mut [u8],top:*const u8,stride:isize|{
  for y in 0..dst[1]{let sy=y*src[1]/dst[1];let line=top.offset(sy as isize*stride);
   for x in 0..dst[0]{let sx=x*src[0]/dst[0];let p=line.add(sx*4);let i=(y*dst[0]+x)*4;out[i]=*p.add(2);out[i+1]=*p.add(1);out[i+2]=*p;out[i+3]=255;}
  }
 };
 if let Ok(two)=buf.cast::<IMF2DBuffer>(){let mut top=std::ptr::null_mut();let mut pitch=0;
  if two.Lock2D(&mut top,&mut pitch).is_ok(){let ok=!top.is_null()&&(pitch.unsigned_abs()as usize)>=row;if ok{copy_rows(&mut out,top,pitch as isize);}two.Unlock2D()?;if ok{return Ok(out);}}
 }
 let mut ptr=std::ptr::null_mut();let mut length=0;buf.Lock(&mut ptr,None,Some(&mut length))?;
 let stride=mt.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v|v as i32 as isize).unwrap_or(-(row as isize));
 let abs=stride.unsigned_abs();let needed=abs.checked_mul(src[1].saturating_sub(1)).and_then(|v|v.checked_add(row));
 let valid=!ptr.is_null()&&abs>=row&&needed.is_some_and(|v|v<=length as usize);
 if valid{let top=if stride<0{ptr.add(abs*(src[1]-1))}else{ptr};copy_rows(&mut out,top,stride);}
 buf.Unlock()?;if !valid{return Err("Invalid RGB video buffer or stride".into());}Ok(out)
}
