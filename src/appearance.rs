//! Shared local-only appearance document and managed media store.
use serde::{Deserialize,Serialize};
use std::{path::{Path,PathBuf},fs,io::{self,Read,Write}};
#[derive(Clone,PartialEq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Appearance{pub theme:String,pub style:String,pub linked:bool,pub accent:Option<[u8;3]>,pub card_opacity:f32,pub acrylic:bool,pub layers:Vec<Layer>,pub video_volume:f32,pub video_muted:bool,pub video_audio_target:String}
impl Default for Appearance{fn default()->Self{Self{theme:"dark".into(),style:"soft".into(),linked:true,accent:None,card_opacity:1.,acrylic:false,layers:vec![],video_volume:0.2,video_muted:true,video_audio_target:"desktop".into()}}}
#[derive(Clone,PartialEq,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Layer{pub id:String,pub fit:String,pub opacity:f32,pub zoom:f32,pub offset:[f32;2],pub rotation:f32,pub crop:[f32;4],pub flip_x:bool,pub flip_y:bool}
impl Default for Layer{fn default()->Self{Self{id:String::new(),fit:"cover".into(),opacity:1.,zoom:1.,offset:[0.;2],rotation:0.,crop:[0.;4],flip_x:false,flip_y:false}}}
pub fn media_ext(id:&str)->Option<&str>{let (key,ext)=id.split_once('.')?;if key.len()!=32||!key.bytes().all(|x|x.is_ascii_hexdigit())||!matches!(ext,"png"|"jpg"|"jpeg"|"webp"|"mp4"|"webm"){return None;}Some(ext)}
pub fn is_video(id:&str)->bool{matches!(media_ext(id),Some("mp4"|"webm"))}
pub fn root(state:&Path)->PathBuf{state.parent().unwrap_or(Path::new(".")).join("AppearanceMedia")}
pub fn path(state:&Path)->PathBuf{crate::background::sibling_path(state,".appearance.json")}
impl Appearance{
 pub fn valid(&self)->bool{matches!(self.theme.as_str(),"light"|"dark")&&matches!(self.style.as_str(),"soft"|"solid"|"glass"|"minimal"|"hextech")&&(0.15..=1.).contains(&self.card_opacity)&&(0.0..=1.).contains(&self.video_volume)&&matches!(self.video_audio_target.as_str(),"desktop"|"web")&&self.layers.iter().all(|l|media_ext(&l.id).is_some()&&matches!(l.fit.as_str(),"cover"|"contain"|"stretch"|"original")&&(0.0..=1.).contains(&l.opacity)&&(0.1..=4.0).contains(&l.zoom)&&l.offset.iter().all(|v|(-1.0..=1.0).contains(v))&&(-180.0..=180.0).contains(&l.rotation)&&l.crop.iter().all(|v|(0.0..=0.45).contains(v)))}
 pub fn load(state:&Path)->Self{let p=path(state);[p.clone(),crate::background::sibling_path(&p,".bak")].iter().find_map(|p|fs::read_to_string(p).ok().and_then(|s|serde_json::from_str::<Self>(&s).ok()).filter(Self::valid)).unwrap_or_default()}
 pub fn save(&self,state:&Path)->Result<(),String>{if !self.valid(){return Err("invalid appearance settings".into());}crate::background::save_state(self,&path(state)).map_err(|e|e.to_string())}
}
pub fn asset(state:&Path,id:&str)->Option<PathBuf>{media_ext(id)?;let root=root(state).canonicalize().ok()?;let p=root.join(id).canonicalize().ok()?;(p.starts_with(&root)&&p.is_file()).then_some(p)}
pub fn new_id(ext:&str)->Result<String,String>{
 let id=format!("{}.{}",uuid::Uuid::new_v4().simple(),ext.to_ascii_lowercase());media_ext(&id).ok_or("unsupported media format")?;Ok(id)
}
pub fn valid_header(ext:&str,bytes:&[u8])->bool{match ext.to_ascii_lowercase().as_str(){"png"=>bytes.starts_with(b"\x89PNG\r\n\x1a\n"),"jpg"|"jpeg"=>bytes.starts_with(&[0xff,0xd8,0xff]),"webp"=>bytes.get(..4)==Some(b"RIFF")&&bytes.get(8..12)==Some(b"WEBP"),"mp4"=>bytes.get(4..8)==Some(b"ftyp"),"webm"=>bytes.starts_with(&[0x1a,0x45,0xdf,0xa3]),_=>false}}
pub struct PartialMedia(pub PathBuf);
impl Drop for PartialMedia{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
pub fn add_file(state:&Path,source:&Path)->Result<String,String>{
 let ext=source.extension().and_then(|s|s.to_str()).ok_or("unknown media format")?;let id=new_id(ext)?;
 let mut src=fs::File::open(source).map_err(|e|e.to_string())?;let mut header=[0u8;12];let mut n=0;
 while n<header.len(){let read=src.read(&mut header[n..]).map_err(|e|e.to_string())?;if read==0{break;}n+=read;}
 if !valid_header(ext,&header[..n]){return Err("unsupported or invalid media format".into());}
 let root=root(state);fs::create_dir_all(&root).map_err(|e|e.to_string())?;
 let temp=PartialMedia(root.join(format!("{id}.part")));let mut dst=fs::OpenOptions::new().write(true).create_new(true).open(&temp.0).map_err(|e|e.to_string())?;
 dst.write_all(&header[..n]).and_then(|_|io::copy(&mut src,&mut dst).map(|_|())).and_then(|_|dst.sync_all()).map_err(|e|e.to_string())?;drop(dst);
 fs::rename(&temp.0,root.join(&id)).map_err(|e|e.to_string())?;Ok(id)
}
#[cfg(test)]mod tests{use super::*;#[test]fn rejects_paths_and_limits(){assert!(media_ext("../x.png").is_none());let mut a=Appearance::default();assert!(a.valid());a.card_opacity=0.;assert!(!a.valid());a.card_opacity=1.;a.layers.push(Layer{id:"12345678901234567890123456789012.mp4".into(),..Default::default()});assert!(a.valid());a.layers.push(a.layers[0].clone());assert!(a.valid());for _ in 0..20{a.layers.push(a.layers[0].clone());}assert!(a.valid());}}

#[cfg(test)]mod zoom_tests{use super::*;#[test]fn old_layer_defaults_and_zoom_roundtrip(){let mut l:Layer=serde_json::from_str(r#"{"id":"12345678901234567890123456789012.png","fit":"cover","opacity":1,"rotation":0,"crop":[0,0,0,0],"flip_x":false,"flip_y":false}"#).unwrap();assert_eq!(l.zoom,1.);assert_eq!(l.offset,[0.;2]);l.zoom=2.5;l.offset=[0.2,-0.4];let mut a=Appearance::default();a.layers.push(l.clone());assert!(a.valid());assert_eq!(serde_json::from_str::<Layer>(&serde_json::to_string(&l).unwrap()).unwrap().zoom,2.5);a.layers[0].zoom=4.01;assert!(!a.valid());a.layers[0].zoom=1.;a.layers[0].offset=[1.1,0.];assert!(!a.valid());}}
