//! Native renderer for local images and Windows 11 system Acrylic.
use crate::appearance::{self,Appearance,Layer};
use eframe::egui;
use raw_window_handle::{HasWindowHandle,RawWindowHandle};
use std::{collections::HashMap,path::Path,ffi::c_void};
#[link(name="dwmapi")]
extern "system"{
 fn DwmSetWindowAttribute(hwnd:*mut c_void,attribute:u32,data:*const c_void,len:u32)->i32;
 fn DwmExtendFrameIntoClientArea(hwnd:*mut c_void,margins:*const Margins)->i32;
}
#[repr(C)]struct Margins{left:i32,right:i32,top:i32,bottom:i32}
pub fn acrylic(frame:&eframe::Frame,enabled:bool,light:bool,custom_title:bool)->Result<(),String>{
 let handle=frame.window_handle().map_err(|e|e.to_string())?;let RawWindowHandle::Win32(h)=handle.as_raw()else{return Err("not a Windows window".into());};
 let hwnd=h.hwnd.get() as *mut c_void;let backdrop:i32=if enabled{3}else{1};let dark:i32=if light{0}else{1};
 // Avoid extending the native non-client frame over custom caption controls.
 let margins=if enabled&&!custom_title{-1}else{0};let m=Margins{left:margins,right:margins,top:margins,bottom:margins};
 // Public DWM attributes: system backdrop type 38, dark mode 20, transient window = desktop acrylic.
 let hr=unsafe{
  // Restore normal frame policy for native decorations; suppress non-client
  // rendering only when egui owns the caption, avoiding two caption owners.
  let policy:i32=if custom_title{1}else{0};let _=DwmSetWindowAttribute(hwnd,2,&policy as *const i32 as *const c_void,4);
  let _=DwmSetWindowAttribute(hwnd,20,&dark as *const i32 as *const c_void,4);
  let extended=DwmExtendFrameIntoClientArea(hwnd,&m);
  let a=DwmSetWindowAttribute(hwnd,38,&backdrop as *const i32 as *const c_void,4);
  if extended<0{extended}else{a}
 };
 if hr<0{return Err(format!("DWM backdrop unavailable (0x{:08X})",hr as u32));}Ok(())
}
#[derive(Default)]pub struct Images{textures:HashMap<String,Option<egui::TextureHandle>>,videos:HashMap<String,crate::native_video::Video>,paused:bool}
impl Images{
 pub fn pause(&mut self,paused:bool){self.paused=paused;for v in self.videos.values(){v.pause(paused);}}
 pub fn error(&self,id:&str)->Option<String>{self.videos.get(id).and_then(|v|v.error())}
 pub fn paint(&mut self,ui:&egui::Ui,state:&Path,a:&Appearance){
  self.textures.retain(|id,_|a.layers.iter().any(|l|&l.id==id));
  self.videos.retain(|id,_|a.layers.iter().any(|l|&l.id==id));
  let rect=ui.max_rect();let painter=ui.painter().with_clip_rect(rect);
  let target=[(rect.width()*ui.ctx().pixels_per_point()).ceil().max(1.)as u32,(rect.height()*ui.ctx().pixels_per_point()).ceil().max(1.)as u32];
  let volume=if a.video_muted||a.video_audio_target!="desktop"{0.}else{a.video_volume};
  for l in &a.layers{
   if appearance::is_video(&l.id){
    if !self.videos.contains_key(&l.id){if let Some(path)=appearance::asset(state,&l.id){let local=appearance::root(state).join(&l.id);let local=if local.is_absolute(){local}else{path};self.videos.insert(l.id.clone(),crate::native_video::Video::new(local,ui.ctx().clone(),target,volume));}}
    if let Some(v)=self.videos.get_mut(&l.id){v.configure(target,volume,self.paused||l.opacity==0.);if let Some((t,original))=v.frame(ui.ctx()){paint_layer(&painter,rect,t,l,original);}}
    continue;
   }
   let tex=self.textures.entry(l.id.clone()).or_insert_with(||{
    let path=appearance::asset(state,&l.id)?;
    let reader=image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (w,h)=reader.into_dimensions().ok()?;if w==0||h==0||w as u64*h as u64>32_000_000{return None;}
    let img=image::open(appearance::asset(state,&l.id)?).ok()?.thumbnail(2560,2560).to_rgba8();
    let size=[img.width() as usize,img.height() as usize];Some(ui.ctx().load_texture(&l.id,egui::ColorImage::from_rgba_unmultiplied(size,img.as_raw()),egui::TextureOptions::LINEAR))
   });
   if let Some(tex)=tex{paint_layer(&painter,rect,tex,l,tex.size_vec2());}
  }
 }
}
fn paint_layer(p:&egui::Painter,r:egui::Rect,t:&egui::TextureHandle,l:&Layer,size:egui::Vec2){
 if size.x<=0.||size.y<=0.||r.width()<=0.||r.height()<=0.{return;}
 let [top,right,bottom,left]=l.crop;let natural=egui::vec2(size.x*(1.-left-right),size.y*(1.-top-bottom));
 let scale=match l.fit.as_str(){"contain"=>(r.width()/natural.x).min(r.height()/natural.y),"cover"=>(r.width()/natural.x).max(r.height()/natural.y),"original"=>1.,_=>1.};
 let dest=(if l.fit=="stretch"{r.size()}else{natural*scale})*l.zoom;let origin=r.center()+egui::vec2(r.width()*l.offset[0],r.height()*l.offset[1]);let q=egui::Rect::from_center_size(origin,dest);let center=q.center();let angle=l.rotation.to_radians();let (sin,cos)=angle.sin_cos();
 let mut u=[left,1.-right];let mut v=[top,1.-bottom];if l.flip_x{u.swap(0,1);}if l.flip_y{v.swap(0,1);}
 let mut mesh=egui::Mesh::with_texture(t.id());let color=egui::Color32::from_white_alpha((l.opacity*255.).round()as u8);
 for (pos,uv) in [(q.left_top(),egui::pos2(u[0],v[0])),(q.right_top(),egui::pos2(u[1],v[0])),(q.right_bottom(),egui::pos2(u[1],v[1])),(q.left_bottom(),egui::pos2(u[0],v[1]))]{let d=pos-center;let pos=center+egui::vec2(d.x*cos-d.y*sin,d.x*sin+d.y*cos);mesh.vertices.push(egui::epaint::Vertex{pos,uv,color});}
 mesh.add_triangle(0,1,2);mesh.add_triangle(0,2,3);p.add(egui::Shape::mesh(mesh));
}
