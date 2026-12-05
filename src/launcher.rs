//! Native Windows first-run launcher. The same EXE runs the isolated engine worker.
use eframe::egui;
use serde_json::{Value,json};
use crate::appearance::{self,Appearance,Layer};
use std::{path::PathBuf,process::{Child,Command,Stdio},time::{Duration,Instant},io::Write,sync::{mpsc,Arc,Mutex,atomic::{AtomicIsize,AtomicU16,Ordering}}};
use tray_icon::{TrayIcon,TrayIconBuilder,Icon,menu::{Menu,MenuItem,MenuEvent}};
#[derive(Clone,Copy)]enum TrayAction{Show,Web,Stopped,Exit}
#[derive(Clone,Default)]struct OwnedWorker{child:Arc<Mutex<Option<Child>>>,port:Arc<AtomicU16>}
impl OwnedWorker{
 fn is_some(&self)->bool{self.child.lock().map(|x|x.is_some()).unwrap_or(false)}
 fn is_none(&self)->bool{!self.is_some()}
 fn id(&self)->Option<u32>{self.child.lock().ok()?.as_ref().map(Child::id)}
 fn set(&self,child:Child,port:u16){self.port.store(port,Ordering::Release);if let Ok(mut g)=self.child.lock(){*g=Some(child);}}
 fn reap(&self)->bool{let Ok(mut g)=self.child.lock()else{return false;};if g.as_mut().is_some_and(|c|c.try_wait().ok().flatten().is_some()){*g=None;true}else{false}}
 fn stop(&self){let Ok(mut g)=self.child.lock()else{return;};let Some(mut child)=g.take()else{return;};
  if child.try_wait().ok().flatten().is_some(){return;}
  let port=self.port.load(Ordering::Acquire);
  if let Ok(client)=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(250)).build(){
   let base=format!("http://127.0.0.1:{port}");
   if client.get(format!("{base}/api/health")).send().ok().and_then(|r|r.json::<Value>().ok()).is_some_and(|v|v["engine"]=="lol-sound-engine"&&v["pid"].as_u64()==Some(child.id() as u64)){
    let _=client.post(format!("{base}/api/shutdown")).header("Origin",&base).json(&json!({})).send();
   }
  }
  for _ in 0..10{if child.try_wait().ok().flatten().is_some(){return;}std::thread::sleep(Duration::from_millis(40));}
  let _=child.kill();let _=child.wait();
 }
}
#[link(name="user32")]extern "system"{
 fn ShowWindowAsync(hwnd:*mut std::ffi::c_void,cmd:i32)->i32;
 fn PostMessageW(hwnd:*mut std::ffi::c_void,msg:u32,wparam:usize,lparam:isize)->i32;
 fn InvalidateRect(hwnd:*mut std::ffi::c_void,rect:*const std::ffi::c_void,erase:i32)->i32;
}
fn wake_window(hwnd:&AtomicIsize,ctx:&egui::Context){
 let hwnd=hwnd.load(Ordering::Acquire) as *mut std::ffi::c_void;
 if !hwnd.is_null(){unsafe{ShowWindowAsync(hwnd,9);InvalidateRect(hwnd,std::ptr::null(),0);PostMessageW(hwnd,0,0,0);}}
 ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));ctx.request_repaint();
}
#[derive(Clone,Copy,PartialEq)]enum Page{Overview,Control,Paths,Source,Output,Appearance,Advanced}

#[derive(Clone,Copy,PartialEq,Eq)]
enum Preset{Soft,Solid,Glass,Minimal,Hextech}
impl Preset{
 fn read(v:&Value)->Self{match v.as_str(){Some("solid")=>Self::Solid,Some("glass")=>Self::Glass,Some("minimal")=>Self::Minimal,Some("hextech")=>Self::Hextech,_=>Self::Soft}}
 fn key(self)->&'static str{match self{Self::Soft=>"soft",Self::Solid=>"solid",Self::Glass=>"glass",Self::Minimal=>"minimal",Self::Hextech=>"hextech"}}
 fn name(self)->&'static str{match self{Self::Soft=>"柔和 Soft",Self::Solid=>"實心 Solid",Self::Glass=>"玻璃 Glass",Self::Minimal=>"極簡 Minimal",Self::Hextech=>"海克斯 Hextech"}}
 fn description(self)->&'static str{match self{Self::Soft=>"柔和卡片、圓潤控制項",Self::Solid=>"實色、高對比",Self::Glass=>"半透明卡片與藍紫漸層",Self::Minimal=>"低裝飾、細線條",Self::Hextech=>"深藍底、金色邊線與青藍重點"}}
}
#[derive(Clone,Copy)]
struct Palette { bg:egui::Color32, side:egui::Color32, card:egui::Color32, field:egui::Color32, line:egui::Color32, text:egui::Color32, muted:egui::Color32, accent:egui::Color32, selected:egui::Color32, radius:u8, preset:Preset, light:bool }
fn rgb(r:u8,g:u8,b:u8)->egui::Color32{egui::Color32::from_rgb(r,g,b)}
impl Palette {
 fn new(light:bool,preset:Preset)->Self{
 let mut p=if light{Self{bg:rgb(242,245,250),side:rgb(252,253,255),card:rgb(255,255,255),field:rgb(235,240,247),line:rgb(212,222,235),text:rgb(24,38,59),muted:rgb(91,109,132),accent:rgb(37,99,185),selected:rgb(218,233,252),radius:14,preset,light}}else{Self{bg:rgb(13,19,30),side:rgb(19,27,41),card:rgb(25,36,53),field:rgb(16,24,37),line:rgb(48,65,86),text:rgb(233,240,249),muted:rgb(154,173,198),accent:rgb(125,184,255),selected:rgb(38,60,88),radius:14,preset,light}};
 match preset{
  Preset::Soft=>{p.radius=18;},
  Preset::Solid=>{p.radius=9;p.card=if light{rgb(255,255,255)}else{rgb(30,42,59)};},
  Preset::Glass=>{p.radius=18;p.card=if light{egui::Color32::from_rgba_unmultiplied(255,255,255,195)}else{egui::Color32::from_rgba_unmultiplied(29,46,70,186)};p.line=if light{rgb(192,210,235)}else{rgb(76,99,133)};},
  Preset::Minimal=>{p.radius=5;p.card=p.bg;p.side=p.bg;p.field=if light{rgb(232,236,242)}else{rgb(21,29,40)};},
  Preset::Hextech=>{p.radius=14;p.bg=rgb(10,17,25);p.side=rgb(14,25,36);p.card=rgb(17,32,45);p.field=rgb(11,24,34);p.line=rgb(39,59,69);p.text=rgb(239,231,209);p.muted=rgb(164,177,184);p.accent=rgb(76,210,225);p.selected=rgb(25,58,68);p.light=false;}
 }
 p
 }
 fn style(self,ctx:&egui::Context,light:bool){
  let mut s=(*ctx.style()).clone();s.visuals=if light&&self.preset!=Preset::Hextech{egui::Visuals::light()}else{egui::Visuals::dark()};
  s.visuals.panel_fill=self.bg;s.visuals.window_fill=self.card;s.visuals.extreme_bg_color=self.field;s.visuals.faint_bg_color=self.selected;s.visuals.override_text_color=Some(self.text);s.visuals.selection.bg_fill=self.selected;s.visuals.selection.stroke=egui::Stroke::new(1.,self.accent);s.visuals.hyperlink_color=self.accent;
  for v in [&mut s.visuals.widgets.inactive,&mut s.visuals.widgets.hovered,&mut s.visuals.widgets.active,&mut s.visuals.widgets.open]{
   v.bg_fill=self.field;v.weak_bg_fill=self.field;v.bg_stroke=egui::Stroke::new(1.,self.line);v.fg_stroke=egui::Stroke::new(1.,self.text);v.corner_radius=egui::CornerRadius::same(self.radius.min(13));v.expansion=0.;
  }
  s.visuals.widgets.hovered.weak_bg_fill=self.selected;s.visuals.widgets.hovered.bg_fill=self.selected;s.visuals.widgets.hovered.bg_stroke=egui::Stroke::new(1.,self.accent);
  s.visuals.widgets.active.bg_fill=self.selected;s.visuals.widgets.active.weak_bg_fill=self.selected;
  s.visuals.widgets.noninteractive.bg_stroke=egui::Stroke::new(1.,self.line);
  s.spacing.item_spacing=egui::vec2(10.,9.);s.spacing.button_padding=egui::vec2(14.,7.);s.spacing.interact_size=egui::vec2(38.,32.);s.spacing.slider_width=220.;s.spacing.text_edit_width=350.;s.spacing.indent=20.;
  s.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(15.));s.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));s.text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.));s.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(25.));
  ctx.set_style(s);
 }
 fn surface(self,fill:egui::Color32,pad:i8)->egui::Frame{egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.,self.line)).corner_radius(egui::CornerRadius::same(self.radius)).inner_margin(egui::Margin::same(pad))}
}
fn muted(ui:&mut egui::Ui,p:Palette,text:impl Into<String>){ui.label(egui::RichText::new(text.into()).size(13.).color(p.muted));}
fn heading(ui:&mut egui::Ui,p:Palette,title:&str,description:&str){ui.label(egui::RichText::new(title).size(28.).strong().color(p.text));muted(ui,p,description);ui.add_space(7.);}
fn section(ui:&mut egui::Ui,p:Palette,title:&str,description:&str,body:impl FnOnce(&mut egui::Ui)){
 p.surface(p.card,12).show(ui,|ui|{ui.set_min_width(ui.available_width());ui.label(egui::RichText::new(title).size(17.).strong());if !description.is_empty(){muted(ui,p,description);}ui.add_space(4.);body(ui);});ui.add_space(3.);
}
#[derive(Clone,Copy)]enum ActionStyle{Primary,Secondary,Ghost,Danger}
fn action(ui:&mut egui::Ui,p:Palette,label:&str,enabled:bool,kind:ActionStyle)->egui::Response{
 ui.scope(|ui|{
  let (base,hover,pressed,ink,border)=match kind{
   ActionStyle::Primary=>{let ink=if p.light{rgb(255,255,255)}else{rgb(9,27,48)};let hover=if p.light{rgb(29,80,160)}else{rgb(164,207,255)};(p.accent,hover,p.accent.gamma_multiply(0.82),ink,egui::Color32::TRANSPARENT)},
   ActionStyle::Secondary=>(p.field,p.selected,p.selected,p.text,p.line),
   ActionStyle::Ghost=>(egui::Color32::TRANSPARENT,p.selected,p.field,p.text,egui::Color32::TRANSPARENT),
   ActionStyle::Danger=>(if p.light{rgb(255,232,235)}else{rgb(60,30,41)},if p.light{rgb(255,213,219)}else{rgb(89,39,53)},if p.light{rgb(245,199,207)}else{rgb(71,28,41)},if p.light{rgb(150,29,45)}else{rgb(255,169,182)},if p.light{rgb(230,170,179)}else{rgb(121,59,76)})
  };
  let s=ui.style_mut();
  for (v,color) in [(&mut s.visuals.widgets.inactive,base),(&mut s.visuals.widgets.hovered,hover),(&mut s.visuals.widgets.active,pressed)]{
   v.bg_fill=color;v.weak_bg_fill=color;v.fg_stroke=egui::Stroke::new(1.,ink);v.bg_stroke=egui::Stroke::new(1.,border);v.corner_radius=egui::CornerRadius::same(p.radius.min(13));
  }
  s.visuals.widgets.hovered.bg_stroke=egui::Stroke::new(1.,p.accent);s.visuals.widgets.active.bg_stroke=egui::Stroke::new(1.5,p.accent);
  ui.add_enabled(enabled,egui::Button::new(egui::RichText::new(label).strong().color(ink)).min_size(egui::vec2(90.,34.)))
 }).inner
}
fn primary(ui:&mut egui::Ui,p:Palette,label:&str,enabled:bool)->egui::Response{action(ui,p,label,enabled,ActionStyle::Primary)}
fn backdrop(ui:&egui::Ui,p:Palette){
 if p.preset!=Preset::Glass{return;}
 let r=ui.max_rect();let mut mesh=egui::Mesh::default();
 let colors=if p.light{[rgb(222,236,255),rgb(241,231,255),rgb(236,245,251),rgb(211,233,246)]}else{[rgb(15,31,54),rgb(36,31,68),rgb(13,22,40),rgb(20,45,59)]};
 for (pos,color) in [r.left_top(),r.right_top(),r.right_bottom(),r.left_bottom()].into_iter().zip(colors){mesh.colored_vertex(pos,color);}
 mesh.add_triangle(0,1,2);mesh.add_triangle(0,2,3);ui.painter().add(egui::Shape::mesh(mesh));
}
fn toggle(ui:&mut egui::Ui,p:Palette,value:&mut bool,label:&str)->egui::Response{
 ui.horizontal(|ui|{
  let (rect,mut response)=ui.allocate_exact_size(egui::vec2(44.,25.),egui::Sense::click());
  if response.clicked(){response.request_focus();}
  if response.clicked()||(response.has_focus()&&ui.input(|i|i.key_pressed(egui::Key::Space)||i.key_pressed(egui::Key::Enter))){*value=!*value;response.mark_changed();}
  let t=ui.ctx().animate_bool(response.id,*value);
  let fill=if *value{p.accent}else{p.field};
  ui.painter().rect_filled(rect,egui::CornerRadius::same(13),fill);
  ui.painter().rect_stroke(rect,egui::CornerRadius::same(13),egui::Stroke::new(if response.has_focus(){2.}else{1.},if response.has_focus(){p.accent}else{p.line}),egui::StrokeKind::Inside);
  let x=egui::lerp((rect.left()+12.)..=(rect.right()-12.),t);
  ui.painter().circle_filled(egui::pos2(x,rect.center().y),8.5,if *value{rgb(244,250,255)}else{p.muted});
  ui.label(label);response
 }).inner
}
fn brand(ui:&mut egui::Ui,p:Palette){
 ui.horizontal(|ui|{let (r,_)=ui.allocate_exact_size(egui::vec2(39.,39.),egui::Sense::hover());let bg=crate::brand_icon::BACK;let fg=crate::brand_icon::WAVE;ui.painter().rect_filled(r,egui::CornerRadius::same(11),rgb(bg[0],bg[1],bg[2]));for (i,h) in [9.,20.,29.,17.,10.].iter().enumerate(){let x=r.left()+8.6+i as f32*5.7;ui.painter().line_segment([egui::pos2(x,r.center().y-h/2.+1.5),egui::pos2(x,r.center().y+h/2.-1.5)],egui::Stroke::new(3.,rgb(fg[0],fg[1],fg[2])));for y in [r.center().y-h/2.+1.5,r.center().y+h/2.-1.5]{ui.painter().circle_filled(egui::pos2(x,y),1.5,rgb(fg[0],fg[1],fg[2]));}}ui.vertical(|ui|{ui.label(egui::RichText::new("LOL Sound Engine").strong().size(17.));muted(ui,p,"音效管理中心");});});
}
fn style_preview(ui:&mut egui::Ui,light:bool,selected:Preset)->Option<Preset>{
 let mut change=None;
 for preset in [Preset::Soft,Preset::Solid,Preset::Glass,Preset::Minimal,Preset::Hextech]{
  let p=Palette::new(light,preset);
  p.surface(p.card,12).show(ui,|ui|{ui.horizontal_wrapped(|ui|{
   for color in [p.bg,p.card,p.accent,p.line]{let (r,_)=ui.allocate_exact_size(egui::vec2(22.,22.),egui::Sense::hover());ui.painter().rect_filled(r,egui::CornerRadius::same(5),color);ui.painter().rect_stroke(r,egui::CornerRadius::same(5),egui::Stroke::new(1.,p.line),egui::StrokeKind::Inside);}
   if ui.selectable_label(selected==preset,preset.name()).clicked(){change=Some(preset);}
   ui.label(egui::RichText::new(preset.description()).size(12.));
  });});
 }
 change
}
pub fn run()->Result<(),Box<dyn std::error::Error>>{
 let root=std::env::current_exe()?.parent().ok_or("missing executable directory")?.to_path_buf();
 let path=root.join("Settings.jsonc");
 let mut cfg=std::fs::read_to_string(&path).ok().and_then(|s|crate::catalog::parse_jsonc(&s).ok()).unwrap_or_else(||serde_json::from_str(include_str!("../config.example.json")).expect("embedded config"));
 if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&root.join("Data").join("shuffle.json"),".output.json")){if let Ok(v)=serde_json::from_str::<crate::OutputSettings>(&raw){cfg["output"]=json!(v);}}
 if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&root.join("Data").join("shuffle.json"),".source.json")){if let Ok(v)=serde_json::from_str::<crate::game_source::SourceConfig>(&raw){cfg["source"]=json!(v);}}
 let mut fonts=egui::FontDefinitions::default();
 for file in ["C:/Windows/Fonts/msjh.ttc","C:/Windows/Fonts/msyh.ttc","C:/Windows/Fonts/mingliu.ttc","C:/Windows/Fonts/simhei.ttf"]{
  if let Ok(bytes)=std::fs::read(file){fonts.font_data.insert("cjk".into(),egui::FontData::from_owned(bytes).into());fonts.families.entry(egui::FontFamily::Proportional).or_default().push("cjk".into());fonts.families.entry(egui::FontFamily::Monospace).or_default().push("cjk".into());break;}
 }
 let close_to_tray=cfg["launcher"]["close_to_tray"].as_bool().unwrap_or(true);
 let client=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(700)).build()?;
 let (tx,rx)=mpsc::channel();
 let light=cfg["launcher"]["theme"].as_str()==Some("light");
 let preset=Preset::read(&cfg["launcher"]["style"]);
 let custom_title=cfg["launcher"]["custom_title"].as_bool().unwrap_or(true);
 let port_state=crate::background::sibling_path(&root.join("Data").join("shuffle.json"),".port.json");if let Ok(raw)=std::fs::read_to_string(port_state){if let Ok(port)=serde_json::from_str::<u16>(&raw){cfg["server"]["port"]=json!(port);}}
 let port_edit=cfg["server"]["port"].as_u64().unwrap_or(18787) as u16;
 let state=root.join("Data").join("shuffle.json");let mut appearance=Appearance::load(&state);
 if !appearance::path(&state).exists(){appearance.theme=if light{"light"}else{"dark"}.into();appearance.style=preset.key().into();let _=appearance.save(&state);}
 let light=if appearance.linked{appearance.theme=="light"}else{light};let preset=if appearance.linked{Preset::read(&json!(appearance.style))}else{preset};
 let (probe_tx,probe_rx)=mpsc::channel();
 let event_root=PathBuf::from(string(&cfg["paths"]["event_root"]));if !event_root.as_os_str().is_empty()&&event_root.is_relative(){cfg["paths"]["event_root"]=json!(root.join(event_root));}
 let worker=OwnedWorker::default();let hwnd=Arc::new(AtomicIsize::new(0));let (media_tx,media_rx)=mpsc::channel();
 let mut app=Launcher{root,path,cfg,light,preset,custom_title,port_edit,appearance_base:appearance.clone(),appearance,appearance_dirty:false,acrylic_active:false,acrylic_attempt:None,images:crate::native_appearance::Images::default(),asset_doc:None,manual_mode:false,control_volumes:crate::volumes::Volumes::load(&crate::background::sibling_path(&state,".volumes.json")),preview:None,asset_id:String::new(),asset_filter:String::new(),next_assets:Instant::now(),master:None,master_dirty:false,ready:false,snapshot:Value::Null,probe_tx,probe_rx,probe_busy:false,next_probe:Instant::now(),started_at:None,open_when_ready:false,child:worker.clone(),hwnd:hwnd.clone(),media_tx,media_rx,media_busy:false,status:"請先選擇音效資料夾，再啟動引擎。".into(),client,page:Page::Overview,close_to_tray,exit_requested:false,tray:None,tray_rx:rx};
 eframe::run_native("LOL Sound Engine",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1060.,720.]).with_min_inner_size([830.,570.]).with_decorations(!custom_title).with_transparent(true).with_icon(egui::IconData{rgba:crate::brand_icon::rgba(64),width:64,height:64}),..Default::default()},Box::new(move|cc|{cc.egui_ctx.set_fonts(fonts);Palette::new(light,preset).style(&cc.egui_ctx,light);match make_tray(cc.egui_ctx.clone(),tx,worker,hwnd){Ok(tray)=>app.tray=Some(tray),Err(e)=>app.status=format!("系統匣初始化失敗：{e}")};Ok(Box::new(app))})).map_err(|e|e.to_string().into())
}
fn make_tray(ctx:egui::Context,tx:mpsc::Sender<TrayAction>,worker:OwnedWorker,hwnd:Arc<AtomicIsize>)->Result<TrayIcon,Box<dyn std::error::Error>>{
 let menu=Menu::new();let show=MenuItem::new("開啟主視窗",true,None);let web=MenuItem::new("開啟網頁管理面板",true,None);let stop=MenuItem::new("停止音效引擎",true,None);let exit=MenuItem::new("完全退出",true,None);
 menu.append(&show)?;menu.append(&web)?;menu.append(&stop)?;menu.append(&exit)?;
 let ids=[show.id().clone(),web.id().clone(),stop.id().clone(),exit.id().clone()];
 let icon=Icon::from_rgba(crate::brand_icon::rgba(32),32,32)?;
 let tray=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("LOL Sound Engine").with_icon(icon).build()?;
 MenuEvent::set_event_handler(Some(move |event:MenuEvent|{
  let Some(i)=ids.iter().position(|id|id==&event.id)else{return;};
  match i{
   0|1=>{let _=tx.send(if i==0{TrayAction::Show}else{TrayAction::Web});wake_window(&hwnd,&ctx);},
   2|3=>{let worker=worker.clone();let tx=tx.clone();let hwnd=hwnd.clone();let ctx=ctx.clone();std::thread::spawn(move||{worker.stop();let _=tx.send(if i==2{TrayAction::Stopped}else{TrayAction::Exit});if i==3{wake_window(&hwnd,&ctx);}else{ctx.request_repaint();}});},
   _=>{}
  }
 }));
 Ok(tray)
}
struct Probe{pid:u32,ready:bool,snapshot:Value,master:Option<f64>,appearance:Option<Appearance>,volumes:Option<crate::volumes::Volumes>,manual:bool}
struct Launcher{root:PathBuf,path:PathBuf,cfg:Value,light:bool,preset:Preset,custom_title:bool,port_edit:u16,appearance:Appearance,appearance_base:Appearance,appearance_dirty:bool,acrylic_active:bool,acrylic_attempt:Option<(bool,bool,bool)>,images:crate::native_appearance::Images,asset_doc:Option<Value>,manual_mode:bool,control_volumes:crate::volumes::Volumes,preview:Option<LocalPreview>,asset_id:String,asset_filter:String,next_assets:Instant,master:Option<f64>,master_dirty:bool,ready:bool,snapshot:Value,probe_tx:mpsc::Sender<Probe>,probe_rx:mpsc::Receiver<Probe>,probe_busy:bool,next_probe:Instant,started_at:Option<Instant>,open_when_ready:bool,child:OwnedWorker,hwnd:Arc<AtomicIsize>,media_tx:mpsc::Sender<Vec<Result<String,String>>>,media_rx:mpsc::Receiver<Vec<Result<String,String>>>,media_busy:bool,status:String,client:reqwest::blocking::Client,page:Page,close_to_tray:bool,exit_requested:bool,tray:Option<TrayIcon>,tray_rx:mpsc::Receiver<TrayAction>}
const BGM_CATEGORIES:[(&str,&str);6]=[("advantage_12","12分鐘順風"),("disadvantage_12","12分鐘逆風"),("advantage_22","22分鐘順風"),("disadvantage_22","22分鐘逆風"),("advantage_32","32分鐘順風"),("disadvantage_32","32分鐘逆風")];
fn choose_bgm(ui:&mut egui::Ui,label:&str,value:&mut Value,root:&std::path::Path,default:&str){
 ui.label(label);ui.horizontal_wrapped(|ui|{let mut raw=string(value);if ui.add(egui::TextEdit::singleline(&mut raw).desired_width(290.)).changed(){*value=json!(raw);}
 if ui.button("選擇").clicked(){if let Some(p)=rfd::FileDialog::new().set_directory(root).pick_folder(){*value=json!(p);}}if ui.button("使用預設").clicked(){*value=json!(default);}});
}
fn string(v:&Value)->String{v.as_str().unwrap_or("").to_owned()}
impl Launcher{
 fn port(&self)->u16{self.cfg["server"]["port"].as_u64().and_then(|n|u16::try_from(n).ok()).unwrap_or(18787)}
 fn origin(&self)->String{format!("http://127.0.0.1:{}",self.port())}
 fn owns_engine(&self)->bool{let Some(pid)=self.child.id() else{return false;};self.client.get(format!("{}/api/health",self.origin())).send().ok().and_then(|r|r.error_for_status().ok()).and_then(|r|r.json::<Value>().ok()).is_some_and(|v|v["engine"]=="lol-sound-engine"&&v["pid"].as_u64()==Some(pid as u64))}
 fn api(&self,path:&str,body:Option<&Value>)->Result<Value,String>{
  if !self.owns_engine(){return Err("引擎尚未就緒或不是此視窗啟動的程序".into());}
  let url=format!("{}{path}",self.origin());
  let response=match body{Some(v)=>self.client.post(url).header("Origin",self.origin()).json(v).send(),None=>self.client.get(url).send()}.map_err(|e|e.to_string())?;
  let ok=response.status().is_success();let v=response.json::<Value>().map_err(|e|e.to_string())?;
  if ok{Ok(v)}else{Err(v["error"].as_str().unwrap_or("操作失敗").into())}
 }
 fn reload_after_import(&mut self)->Result<(),String>{
  let raw=std::fs::read_to_string(&self.path).map_err(|e|e.to_string())?;self.cfg=crate::catalog::parse_jsonc(&raw)?;
  let state=self.state_path();for (key,suffix) in [("output",".output.json"),("source",".source.json"),("server_port",".port.json")]{if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&state,suffix)){if let Ok(v)=serde_json::from_str::<Value>(&raw){if key=="server_port"{self.cfg["server"]["port"]=v;}else{self.cfg[key]=v;}}}}
  let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if !root.as_os_str().is_empty()&&root.is_relative(){self.cfg["paths"]["event_root"]=json!(self.root.join(root));}
  self.port_edit=self.port();self.close_to_tray=self.cfg["launcher"]["close_to_tray"].as_bool().unwrap_or(true);self.light=self.cfg["launcher"]["theme"]=="light";self.preset=Preset::read(&self.cfg["launcher"]["style"]);self.appearance_dirty=false;self.sync_appearance(Appearance::load(&state));self.asset_doc=None;Ok(())
 }
 fn export_settings(&mut self)->Result<(),String>{if self.child.is_some(){return Err("請先停止引擎".into());}let Some(target)=rfd::FileDialog::new().set_file_name("LOL_Sound_Engine_Settings.json").add_filter("Settings bundle",&["json"]).save_file()else{return Ok(())};self.save_ui()?;crate::settings_backup::export(&self.root,&target)}
 fn import_settings(&mut self)->Result<String,String>{if self.child.is_some(){return Err("請先停止引擎".into());}let Some(source)=rfd::FileDialog::new().add_filter("Settings bundle",&["json"]).pick_file()else{return Ok("已取消".into())};if rfd::MessageDialog::new().set_title("匯入／還原設定").set_description("匯入會替換同名設定文件，先自動備份現況。素材本身不會被修改。").set_buttons(rfd::MessageButtons::YesNo).show()!=rfd::MessageDialogResult::Yes{return Ok("已取消".into());}let backup=crate::settings_backup::import(&self.root,&source)?;self.reload_after_import()?;Ok(format!("已匯入設定，原設定備份：{}",backup.display()))}
 fn state_path(&self)->PathBuf{self.root.join("Data").join("shuffle.json")}
 fn palette(&self)->Palette{let mut p=Palette::new(self.light,self.preset);if let Some([r,g,b])=self.appearance.accent{p.accent=rgb(r,g,b);}p.card=p.card.gamma_multiply(self.appearance.card_opacity);if self.acrylic_active{p.bg=p.bg.gamma_multiply(0.35);p.side=p.side.gamma_multiply(0.55);}p}
 fn sync_appearance(&mut self,a:Appearance){if self.appearance_dirty||!a.valid(){return;}self.appearance_base=a.clone();self.appearance=a;if self.appearance.linked{self.light=self.appearance.theme=="light";self.preset=Preset::read(&json!(self.appearance.style));}}
 fn save_appearance(&mut self)->Result<(),String>{if self.appearance.linked{self.appearance.theme=if self.light{"light"}else{"dark"}.into();self.appearance.style=self.preset.key().into();}if !self.appearance.valid(){return Err("外觀設定無效".into());}if self.ready{self.api("/api/appearance",Some(&json!({"expected":self.appearance_base,"appearance":self.appearance})))?;}else{if self.child.is_some(){return Err("請先等待服務就緒".into());}if Appearance::load(&self.state_path())!=self.appearance_base{return Err("外觀已變更，請重新載入".into());}self.appearance.save(&self.state_path())?;}self.appearance_base=self.appearance.clone();self.appearance_dirty=false;self.save_ui()}
 fn add_wallpaper(&mut self,ctx:&egui::Context)->Result<(),String>{
  if self.media_busy{return Err("正在匯入背景素材".into());}
  let Some(paths)=rfd::FileDialog::new().add_filter("背景素材",&["png","jpg","jpeg","webp","mp4","webm"]).pick_files()else{return Ok(());};
  self.media_busy=true;let tx=self.media_tx.clone();let state=self.state_path();let ctx=ctx.clone();
  std::thread::spawn(move||{let results=paths.iter().map(|p|appearance::add_file(&state,p)).collect();let _=tx.send(results);ctx.request_repaint();});Ok(())
 }
 fn select_rule_file(&mut self,path:&std::path::Path)->Result<usize,String>{
  if self.child.is_some(){return Err("請先停止引擎".into());}
  let absolute=path.canonicalize().map_err(|e|format!("找不到原始規則：{e}"))?;
  if !absolute.is_file(){return Err("請選擇 JSONC 檔案".into());}
  let doc=crate::official_preset::document(&absolute)?;let count=doc["parsed"]["events"].as_object().ok_or("缺少 events")?.len();
  if doc["preview_only"]==true{crate::rule_inspect::inspect(&doc["parsed"],&PathBuf::from(string(&self.cfg["paths"]["event_root"])))?;}
  self.cfg["launcher"]["rules_mode"]=json!("custom");self.cfg["launcher"]["custom_rules_path"]=json!(absolute);self.cfg["paths"]["events_file"]=json!(absolute);self.asset_doc=None;
  self.save_ui()?;self.next_assets=Instant::now();Ok(count)
 }
 fn volume_path(&self)->PathBuf{crate::background::sibling_path(&self.state_path(),".volumes.json")}
 fn read_control_volumes(&mut self){
  if self.ready{if let Ok(v)=self.api("/api/volumes",None){if let Ok(v)=serde_json::from_value(v){self.control_volumes=v;}}}
  else if self.child.is_none(){self.control_volumes=crate::volumes::Volumes::load(&self.volume_path());}
 }
 fn mixer_footer(&mut self,ui:&mut egui::Ui,p:Palette){
  let mut command:Option<(&str,Value)>=None;let mut gain_edit=None;let mut gain_live=None;
  let snap=&self.snapshot;let ready=self.ready;let volumes=&self.control_volumes;
  let collapsed_id=egui::Id::new("mixer.collapsed");
  let mut collapsed=ui.data_mut(|d|d.get_temp::<bool>(collapsed_id)).unwrap_or(false);
  ui.horizontal(|ui|{ui.label(egui::RichText::new("MIXER").size(12.).color(p.muted).strong());ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{if ui.small_button(if collapsed{"展開 ▾"}else{"收合 ▴"}).clicked(){collapsed=!collapsed;ui.data_mut(|d|d.insert_temp(collapsed_id,collapsed));}});});
  if !collapsed{let gap=6.0_f32;let total=ui.available_width();let card_width=((total-2.0*gap)/3.0).floor().max(1.0);ui.scope(|ui|{ui.spacing_mut().item_spacing.x=gap;ui.columns(3,|cols|{
   for (idx,ch) in ["exception","main","background"].into_iter().enumerate(){
    let ui=&mut cols[idx];let bg=ch=="background";let mut cp=p;
    cp.accent=match ch{"exception"=>rgb(183,161,235),"background"=>rgb(105,205,185),_=>p.accent};
    let deck=snap["event_decks"].as_array().and_then(|a|a.iter().find(|d|d["channel"]==ch&&d["retiring"]!=true));
    let obs=&snap["preview_obs"];let win=&snap["preview_windows"];
    let has_obs=!bg&&obs["channel"]==ch;let has_win=!bg&&win["channel"]==ch;
    let select_id=egui::Id::new(("mixer",ch,"source"));
    let mut target=ui.data_mut(|d|d.get_temp::<String>(select_id)).unwrap_or_default();
    if (target=="obs"&&!has_obs)||(target=="windows"&&!has_win)||target.is_empty(){target=if deck.is_some()||bg{"live"}else if has_obs{"obs"}else if has_win{"windows"}else{"live"}.into();}
    if target=="live"&&!bg&&deck.is_none(){if has_obs{target="obs".into();}else if has_win{target="windows".into();}}
    ui.push_id(("mixer",ch),|ui|{
     egui::Frame::new().fill(p.card).stroke(egui::Stroke::new(1.0_f32,p.line)).corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::same(7)).show(ui,|ui|{
      // Frame margin and border must be budgeted OUTSIDE its inner width.
      let inner=(card_width-16.0).max(1.0);
      ui.set_width(inner);ui.set_max_width(inner);ui.spacing_mut().item_spacing=egui::vec2(3.,2.);
      ui.add_sized([inner,15.],egui::Label::new(egui::RichText::new(ch.to_uppercase()).size(12.).color(cp.accent).strong()).truncate());
      if !bg&&(deck.is_some()||has_obs||has_win){
       egui::ComboBox::from_id_salt("play_source").width((inner-6.0).max(1.0)).selected_text(match target.as_str(){"obs"=>"OBS","windows"=>"Windows",_=>"正式播放"}).show_ui(ui,|ui|{
        if deck.is_some(){ui.selectable_value(&mut target,"live".into(),"正式播放");}
        if has_obs{ui.selectable_value(&mut target,"obs".into(),"OBS 試聽");}
        if has_win{ui.selectable_value(&mut target,"windows".into(),"Windows 試聽");}
       });
      }else{ui.allocate_ui_with_layout(egui::vec2(inner,20.),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.add(egui::Label::new(if bg{"背景音樂"}else{"播放來源：待命"}).truncate());});}
      ui.data_mut(|d|d.insert_temp(select_id,target.clone()));
      let preview=match target.as_str(){"obs"=>Some(obs),"windows"=>Some(win),_=>None};
      let id=deck.and_then(|d|d["id"].as_str()).unwrap_or("");
      let name=if let Some(v)=preview{v["name"].as_str()}else if bg{snap["track_name"].as_str()}else{deck.and_then(|d|d["name"].as_str())};
      let pos=if let Some(v)=preview{v["position_ms"].as_u64()}else if bg{snap["background_position_ms"].as_u64()}else{snap["playback_positions"][id].as_u64()}.unwrap_or(0);
      let dur=if let Some(v)=preview{v["duration_ms"].as_u64()}else if bg{snap["background_duration_ms"].as_u64()}else{snap["playback_durations"][id].as_u64()}.unwrap_or(0);
      let paused=if let Some(v)=preview{v["paused"]==true}else if bg{snap["background_paused"]==true}else{deck.is_some_and(|d|d["paused"]==true)};
      let active=ready&&name.is_some();
      let make_command=|action:&str,extra:Value|{let (route,mut body)=if preview.is_some(){("/api/listen",json!({"target":target,"action":action}))}else{("/api/transport",json!({"channel":ch,"action":action}))};if let Some(fields)=extra.as_object(){for (k,v) in fields{body[k]=v.clone();}}(route,body)};
      ui.add_sized([inner,19.],egui::Label::new(name.unwrap_or("待命中")).truncate()).on_hover_text(name.unwrap_or("待命中"));
      let seek_id=egui::Id::new(("mixer",ch,target.as_str(),"seek"));let mut value=ui.data_mut(|d|d.get_temp::<f64>(seek_id)).unwrap_or(pos as f64);
      let width=inner;let resp=ui.push_id(("seek",target.as_str()),|ui|visible_slider(ui,cp,&mut value,dur.max(1) as f64,active&&dur>0,width)).inner;
      if resp.changed()&&resp.dragged(){ui.data_mut(|d|d.insert_temp(seek_id,value));}if resp.drag_stopped()||(resp.changed()&&!resp.dragged()){ui.data_mut(|d|d.remove::<f64>(seek_id));command=Some(make_command("seek",json!({"position_ms":value as u64})));}
      muted(ui,p,format!("{:02}:{:02} / {:02}:{:02}",value as u64/60000,value as u64/1000%60,dur/60000,dur/1000%60));
      ui.horizontal(|ui|{
       let w=((inner-4.0*3.0)/5.0).floor().max(1.0);
       if mixer_button(ui,active,"−5",w,"倒退 5 秒").clicked(){command=Some(make_command("jump",json!({"delta_ms":-5000})));}
       if mixer_button(ui,active,if paused{"▶"}else{"Ⅱ"},w,if paused{"繼續"}else{"暫停"}).clicked(){command=Some(make_command(if paused{"resume"}else{"pause"},json!({})));}
       if mixer_button(ui,active,"+5",w,"快轉 5 秒").clicked(){command=Some(make_command("jump",json!({"delta_ms":5000})));}
       if mixer_button(ui,active,"■",w,"停止").clicked(){command=Some(make_command("stop",json!({})));}
       if mixer_button(ui,bg&&ready,if bg{"»"}else{"·"},w,if bg{"下一首"}else{"無下一首"}).clicked(){command=Some(make_command("next",json!({})));}
      });
      let mut v=match ch{"main"=>volumes.main,"exception"=>volumes.exception,_=>volumes.background};
      let vol_id=egui::Id::new(("mixer",ch,"volume"));v=ui.data_mut(|d|d.get_temp::<f64>(vol_id)).unwrap_or(v);
      ui.horizontal(|ui|{let width=(inner-55.0-3.0).max(1.0);let resp=ui.push_id("volume",|ui|visible_slider(ui,cp,&mut v,100.,ready||self.child.is_none(),width)).inner;
       let mut numeric=v;let number=ui.add_enabled_ui(ready||self.child.is_none(),|ui|ui.add_sized([55.,22.],egui::DragValue::new(&mut numeric).range(0.0..=100.0).fixed_decimals(0).suffix("%"))).inner;
       if number.changed(){v=numeric;gain_edit=Some(json!({"scope":"track","channel":ch,"volume":v}));}
       if resp.changed()&&resp.dragged(){ui.data_mut(|d|d.insert_temp(vol_id,v));if live_due(ui,vol_id){gain_live=Some(json!({"scope":"track","channel":ch,"volume":v}));}}if resp.drag_stopped()||(resp.changed()&&!resp.dragged()){ui.data_mut(|d|d.remove::<f64>(vol_id));gain_edit=Some(json!({"scope":"track","channel":ch,"volume":v}));}
      });
      let gain=if let Some(v)=preview{v["gain"].as_f64()}else if bg{snap["gain"].as_f64()}else{deck.and_then(|d|d["gain"].as_f64())}.unwrap_or(0.);
      muted(ui,p,format!("有效音量 {:.1}%",gain*100.));
     });
    });
   }
  });});}
  ui.horizontal(|ui|{ui.label("MASTER");let id=egui::Id::new("mixer.master.volume");let mut v=ui.data_mut(|d|d.get_temp::<f64>(id)).unwrap_or(self.control_volumes.master);let width=(ui.available_width()-65.).min(400.);let resp=ui.push_id("master_volume",|ui|visible_slider(ui,p,&mut v,100.,self.ready||self.child.is_none(),width)).inner;let mut numeric=v;if ui.add_enabled(self.ready||self.child.is_none(),egui::DragValue::new(&mut numeric).range(0.0..=100.0).fixed_decimals(0).suffix("%")).changed(){gain_edit=Some(json!({"scope":"master","volume":numeric}));}if resp.changed()&&resp.dragged(){ui.data_mut(|d|d.insert_temp(id,v));if live_due(ui,id){gain_live=Some(json!({"scope":"master","volume":v}));}}if resp.drag_stopped()||(resp.changed()&&!resp.dragged()){ui.data_mut(|d|d.remove::<f64>(id));gain_edit=Some(json!({"scope":"master","volume":v}));}});
  if let Some((route,v))=command{self.status=self.api(route,Some(&v)).map(|_|"播放控制已送出".into()).unwrap_or_else(|e|e);}
  if let Some(v)=gain_edit{self.status=self.apply_gain(v).map(|_|"音量已保存".into()).unwrap_or_else(|e|e);}else if let Some(v)=gain_live{if let Err(e)=self.apply_gain_mode(v,false){self.status=e;}}
 }
 fn apply_gain(&mut self,v:Value)->Result<(),String>{self.apply_gain_mode(v,true)}
 fn apply_gain_mode(&mut self,v:Value,persist:bool)->Result<(),String>{
  if self.ready{let result=self.api(if persist{"/api/volumes"}else{"/api/volumes/live"},Some(&v))?;self.control_volumes=serde_json::from_value(result["volumes"].clone()).map_err(|e|e.to_string())?;}
  else if self.child.is_none(){let path=self.volume_path();let mut volumes=if persist{crate::volumes::Volumes::load(&path)}else{self.control_volumes.clone()};volumes.apply(serde_json::from_value(v).map_err(|e|e.to_string())?).map_err(str::to_owned)?;if persist{if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}crate::background::save_state(&volumes,&path).map_err(|e|e.to_string())?;}self.control_volumes=volumes;}
  else{return Err("引擎尚未就緒".into());}
  self.master=Some(self.control_volumes.master);
  if let Some(preview)=&self.preview{preview.sink.set_volume(self.control_volumes.gain(preview.channel,&preview.id,Some(&preview.key)) as f32);}Ok(())
 }
 fn apply_output(&mut self)->Result<(),String>{
  if self.ready{self.api("/api/output",Some(&self.cfg["output"]))?;}
  else if self.child.is_some(){return Err("引擎尚未就緒".into());}
  else{let path=crate::background::sibling_path(&self.state_path(),".output.json");if let Some(parent)=path.parent(){std::fs::create_dir_all(parent).map_err(|e|e.to_string())?;}crate::background::save_state(&self.cfg["output"],&path).map_err(|e|e.to_string())?;}
  self.save_ui()
 }
 fn control_action(&mut self,action:ControlAction)->Result<(),String>{
  match action{
   ControlAction::Volume{id,key,volume,live}=>{self.apply_gain_mode(json!({"scope":"file","name":id,"file":key,"volume":volume}),!live)?;},
   ControlAction::Preview{id,key,file,channel}=>{
    self.preview=None;
    let file=PathBuf::from(file);if !file.is_file()||!crate::catalog::valid_mp3(&file){return Err("MP3 不存在".into());}
    let source=rodio::Decoder::new(std::io::BufReader::new(std::fs::File::open(&file).map_err(|e|e.to_string())?)).map_err(|e|e.to_string())?;
    let wanted=self.cfg["output"]["device"].as_str();let (device,_,_)=crate::native_audio::resolve_device(wanted).ok_or("找不到音訊輸出裝置")?;let (stream,handle)=rodio::OutputStream::try_from_device(&device).map_err(|e|e.to_string())?;
    let sink=rodio::Sink::try_new(&handle).map_err(|e|e.to_string())?;
    sink.set_volume(self.control_volumes.gain(channel,&id,Some(&key)) as f32);sink.append(source);
    self.preview=Some(LocalPreview{sink,_stream:stream,id,key,channel});
   },
   ControlAction::StreamPreview{id,key,target}=>{self.preview=None;self.api("/api/listen",Some(&json!({"target":target,"action":"play","event":id,"file":key})))?;},
   ControlAction::StreamStop{target}=>{self.api("/api/listen",Some(&json!({"target":target,"action":"stop"})))?;},
   ControlAction::Stop=>{self.preview=None;}
  }
  Ok(())
 }
 fn edit_v3_folder(&mut self,pool:&str,reset:bool)->Result<(),String>{
  if self.child.is_some(){return Err("請先停止引擎".into());}
  let path=crate::official_preset::active_path(&self.root,&self.cfg);
  let doc=crate::official_preset::document(&path)?;
  let raw=doc["text"].as_str().ok_or("缺少原始規則")?;
  let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));
  let folder=if reset{None}else{let mut dialog=rfd::FileDialog::new();let current=crate::rule_inspect::inspect(&doc["parsed"],&root).ok().and_then(|v|v["events"].as_array()?.iter().flat_map(|e|e["pools"].as_array().into_iter().flatten()).find(|p|p["id"]==pool)?.get("directory")?.as_str().map(PathBuf::from));let start=current.filter(|p|p.is_dir()).or_else(||root.is_dir().then_some(root));if let Some(start)=start{dialog=dialog.set_directory(start);}let Some(dir)=dialog.pick_folder()else{return Ok(())};Some(dir)};
  crate::event_store::save_v3_pool_folder(&path,raw,pool,folder.as_deref())?;
  self.asset_doc=None;self.next_assets=Instant::now();Ok(())
 }
 fn pick_assets(&mut self,folder:bool)->Result<(),String>{
  let path=crate::official_preset::active_path(&self.root,&self.cfg);
  if !self.ready&&self.child.is_some(){return Err("請等待引擎就緒".into());}
  let doc=if self.ready{self.api("/api/preview/event-document",None)?}else{crate::official_preset::ensure_selected(&self.root,&self.cfg)?;crate::official_preset::document(&path)?};if doc["error"].is_string(){return Err("請先修復 Events.jsonc".into());}
  let root=PathBuf::from(string(&self.cfg["paths"]["event_root"])).canonicalize().map_err(|e|e.to_string())?;
  let mut audio=doc["parsed"]["events"][&self.asset_id]["audio"].clone();if !audio.is_object(){return Err("請先選擇事件".into());}
  let relative=|p:PathBuf|->Result<String,String>{let p=p.canonicalize().map_err(|e|e.to_string())?;Ok(if let Ok(rel)=p.strip_prefix(&root){if rel.as_os_str().is_empty(){".".into()}else{rel.to_string_lossy().replace('\\',"/")}}else{p.to_string_lossy().into_owned()})};
  if folder{let Some(p)=rfd::FileDialog::new().set_directory(&root).pick_folder()else{return Ok(())};audio["folder_path"]=json!(relative(p)?);audio["mode"]=json!(if audio["file_paths"].as_array().is_some_and(|v|!v.is_empty()){"mixed"}else{"folder"});}
  else{let Some(paths)=rfd::FileDialog::new().set_directory(&root).add_filter("MP3",&["mp3"]).pick_files()else{return Ok(())};let paths=paths.into_iter().map(relative).collect::<Result<Vec<_>,_>>()?;audio["file_paths"]=json!(paths);audio["mode"]=json!(if audio["folder_path"].is_string(){"mixed"}else{"files"});}
  // Only the audio object's comments may be reformatted; native user explicitly confirms.
  if !rfd::MessageDialog::new().set_title("保存素材").set_description("保存所選素材？此事件 audio 區塊會重新格式化，其他設定與註解保留。").set_buttons(rfd::MessageButtons::YesNo).show().eq(&rfd::MessageDialogResult::Yes){return Ok(());}
  if self.ready{
   self.api("/api/assets",Some(&json!({"expected":doc["text"],"id":self.asset_id,"audio":audio})))?;
  }else{
   let raw=doc["text"].as_str().ok_or("missing document")?;
   let updated=crate::jsonc_edit::audio(raw,&self.asset_id,&audio)?;
   let mut store=crate::event_store::Store::open(path.clone())?;
   store.save(raw,&updated).map_err(|e|match e{crate::event_store::SaveError::Conflict=>"規則已修改，請重新讀取".into(),crate::event_store::SaveError::Invalid(s)|crate::event_store::SaveError::Io(s)=>s})?;
  }
  self.asset_doc=Some(crate::official_preset::document(&path)?);Ok(())
 }
 fn apply_port(&mut self)->Result<(),String>{
  let port=self.port_edit;if port==self.port(){return Ok(());}
  if port<1024||[8787,2999].contains(&port)||self.cfg["server"]["api_manager_port"].as_u64()==Some(port as u64){return Err("Port 保留或與 API 衝突".into());}
  if self.child.is_some(){self.api("/api/port",Some(&json!({"port":port})))?;self.child.port.store(port,Ordering::Release);self.ready=false;self.next_probe=Instant::now();}
  else{let probe=std::net::TcpListener::bind(("127.0.0.1",port)).map_err(|e|e.to_string())?;drop(probe);crate::background::save_state(&port,&crate::background::sibling_path(&self.root.join("Data").join("shuffle.json"),".port.json")).map_err(|e|e.to_string())?;}
  self.cfg["server"]["port"]=json!(port);self.save_ui()?;Ok(())
 }
 fn sync_live(&mut self){
  if self.child.is_none(){return;}
  if let Ok(v)=self.api("/api/source",None){if v["source"].is_object(){self.cfg["source"]=v["source"].clone();}}
  if let Ok(v)=self.api("/api/output",None){self.cfg["output"]=json!({"obs":v["obs"],"native":v["native"],"device":v["device"]});}
 }
 fn launch_browser(&mut self){match Command::new("explorer.exe").arg(format!("{}/",self.origin())).spawn(){Ok(_)=>self.status="已開啟網頁管理面板".into(),Err(e)=>self.status=format!("無法開啟瀏覽器：{e}")}}
 fn open_web(&mut self){
  if self.ready&&self.owns_engine(){self.launch_browser();return;}
  if self.child.is_none(){if let Err(e)=self.start(){self.status=format!("無法啟動引擎：{e}");return;}}
  self.open_when_ready=true;self.next_probe=Instant::now();self.status="等待本機服務就緒後開啟網頁…".into();
 }
 fn probe(&mut self,ctx:&egui::Context){
  while let Ok(p)=self.probe_rx.try_recv(){self.probe_busy=false;if self.child.id()!=Some(p.pid){continue;}
   self.ready=p.ready;self.manual_mode=p.manual;if p.ready{if let Some(v)=p.volumes{self.control_volumes=v;}if let Some(a)=p.appearance{self.sync_appearance(a);}self.snapshot=p.snapshot;if !self.master_dirty{self.master=p.master.or(self.master);}if self.open_when_ready{self.open_when_ready=false;self.launch_browser();}}
  }
  if self.child.is_none(){self.ready=false;return;}
  if self.open_when_ready&&self.started_at.is_some_and(|t|t.elapsed()>Duration::from_secs(15))&&!self.ready{self.open_when_ready=false;self.status="本機服務未就緒，請查看 Data/engine.log".into();}
  if self.probe_busy||Instant::now()<self.next_probe{return;}
  let Some(pid)=self.child.id()else{return;};
  self.next_probe=Instant::now()+Duration::from_millis(if self.ready{500}else{1500});self.probe_busy=true;
  let tx=self.probe_tx.clone();let client=self.client.clone();let origin=self.origin();let ctx=ctx.clone();
  std::thread::spawn(move||{
   let get=|path:&str|client.get(format!("{origin}{path}")).send().ok().and_then(|r|r.error_for_status().ok()).and_then(|r|r.json::<Value>().ok());
   let health=get("/api/health").unwrap_or(Value::Null);let ready=health["engine"]=="lol-sound-engine"&&health["pid"].as_u64()==Some(pid as u64);let manual=ready&&health["manual_v3"]==true;
   let snapshot=if ready{get("/api/background-preview").unwrap_or(Value::Null)}else{Value::Null};
   let volumes:Option<crate::volumes::Volumes>=if ready{get("/api/volumes").and_then(|v|serde_json::from_value(v).ok())}else{None};let master=volumes.as_ref().map(|v|v.master);
   let appearance=if ready{get("/api/appearance").and_then(|v|serde_json::from_value(v).ok())}else{None};let _=tx.send(Probe{pid,ready,snapshot,master,appearance,volumes,manual});ctx.request_repaint();
  });
 }
 fn failure_text(&self)->String{
  let path=self.root.join("Data").join("engine.log");
  let tail=std::fs::read_to_string(&path).ok().and_then(|s|s.lines().rev().find(|l|!l.trim().is_empty()).map(|l|l.chars().take(350).collect::<String>()));
  match tail{Some(s)=>format!("引擎已退出：{s}"),None=>"引擎已退出，請查看 Data/engine.log".into()}
 }
 fn change_event_root(&mut self,new:&std::path::Path)->Result<String,String>{
  if self.child.is_some(){return Err("請先停止引擎".into());}
  if !new.is_absolute()||!new.is_dir(){return Err("請選擇存在的絕對資料夾".into());}
  let old=PathBuf::from(string(&self.cfg["paths"]["event_root"]));
  let path=crate::official_preset::active_path(&self.root,&self.cfg);
  let mut next=self.cfg.clone();crate::path_migration::settings(&mut next,&old,new);
  let mut count=0;
  if path.is_file(){
   let doc=crate::official_preset::document(&path)?;let raw=doc["text"].as_str().ok_or("缺少原始規則")?;
   let plan=crate::path_migration::plan(raw,&old,new)?;
   if plan.count>0{
    let message=format!("{}\n{} → {}\n將同步修改 {} 個素材路徑，保留優先級、音量、註解與外部資料夾，並建立備份。",if plan.inferred{"從原始規則推斷舊總目錄"}else{"同步原始 Events.jsonc"},plan.old.display(),new.display(),plan.count);
    if !rfd::MessageDialog::new().set_title("同步音效總目錄").set_description(&message).set_buttons(rfd::MessageButtons::YesNo).show().eq(&rfd::MessageDialogResult::Yes){return Ok("已取消，未修改任何設定".into());}
    crate::path_migration::settings(&mut next,&plan.old,new);
   }
   count=plan.count;crate::official_preset::sync_path(&self.root,&mut next);
   crate::event_store::commit_root_migration(&path,raw,&plan.text,&self.path,&next)?;
  }else{
   if !path.as_os_str().is_empty()&&!crate::official_preset::is_official(&self.root,&self.cfg){return Err("找不到選定的自訂規則，未修改總目錄".into());}
   crate::official_preset::sync_path(&self.root,&mut next);crate::jsonc_edit::save_settings(&self.path,&next)?;
  }
  self.cfg=next;self.asset_doc=None;self.next_assets=Instant::now();self.preview=None;
  Ok(format!("總目錄已保存，Events.jsonc 同步更新 {count} 個路徑"))
 }
 fn save_ui(&mut self)->Result<(),String>{
  self.cfg["launcher"]["theme"]=json!(if self.light{"light"}else{"dark"});
  self.cfg["launcher"]["style"]=json!(self.preset.key());
  self.cfg["launcher"]["custom_title"]=json!(self.custom_title);
  self.cfg["launcher"]["close_to_tray"]=json!(self.close_to_tray);
  crate::official_preset::sync_path(&self.root,&mut self.cfg);
  crate::jsonc_edit::save_settings(&self.path,&self.cfg)
 }
 fn reset_stopped(&mut self){
  self.manual_mode=false;self.master=None;self.master_dirty=false;self.ready=false;self.open_when_ready=false;self.snapshot=Value::Null;
  let state=self.state_path();
  for (key,suffix) in [("output",".output.json"),("source",".source.json")]{if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&state,suffix)){if let Ok(v)=serde_json::from_str::<Value>(&raw){self.cfg[key]=v;}}}
 }
 fn stop(&mut self){self.child.stop();self.reset_stopped();}
 fn start(&mut self)->Result<(),Box<dyn std::error::Error>>{
  self.preview=None;
  if self.child.is_some(){return Err("請先停止引擎".into());}
  let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if !root.is_absolute(){return Err("請選擇音效總目錄".into());}
  let port=self.port();if port<1024||port==8787||port==2999{return Err("請選擇未保留的 Port".into());}
  let probe=std::net::TcpListener::bind(("127.0.0.1",port))?;drop(probe);
  let event_file=crate::official_preset::ensure_selected(&self.root,&self.cfg)?;
  crate::official_preset::sync_path(&self.root,&mut self.cfg);
  let doc=crate::official_preset::document(&event_file)?;let manual=doc["preview_only"]==true;
  if manual{crate::rule_inspect::manual_catalog(&doc["parsed"],&root)?;std::fs::create_dir_all(&root)?;}else{let catalog=crate::catalog::Catalog::load(&event_file)?;catalog.create_folders(&root)?;}
  self.cfg["paths"]["events_file"]=json!(event_file);
  let default=string(&self.cfg["paths"]["bgm_default"]);
  if default.is_empty()||default=="./assets/bgm/default"{let p=root.join("背景音樂").join("整局");std::fs::create_dir_all(&p)?;self.cfg["paths"]["bgm_default"]=json!(p);}
  for (k,n) in BGM_CATEGORIES{let raw=string(&self.cfg["paths"]["bgm_categories"][k]);if raw.is_empty()||raw==format!("./assets/bgm/{k}"){let p=root.join("背景音樂").join(n);std::fs::create_dir_all(&p)?;self.cfg["paths"]["bgm_categories"][k]=json!(p);}}

  std::fs::create_dir_all(self.root.join("Data"))?;
  let shuffle=self.root.join("Data").join("shuffle.json");self.cfg["paths"]["shuffle_state"]=json!(shuffle);
  self.cfg["paths"]["sound_player_html"]=json!(self.root.join("web").join("Sound_Player.html"));
  self.cfg["paths"]["sound_manager_html"]=json!(self.root.join("web").join("Sound_Manager.html"));
  if self.cfg["source"].is_null(){self.cfg["source"]=json!({"mode":"official","manager_file":null,"fallback_official":true,"riot_certificate":null});}
  self.cfg["launcher"]["theme"]=json!(if self.light{"light"}else{"dark"});
  self.cfg["launcher"]["style"]=json!(self.preset.key());
  self.cfg["launcher"]["custom_title"]=json!(self.custom_title);
  self.cfg["launcher"]["close_to_tray"]=json!(self.close_to_tray);
  crate::jsonc_edit::save_settings(&self.path,&self.cfg)?;
  // The persisted output state is authoritative; explicitly apply the user's launcher settings.
  crate::background::save_state(&self.cfg["output"],&crate::background::sibling_path(&shuffle,".output.json"))?;
  crate::background::save_state(&self.cfg["source"],&crate::background::sibling_path(&shuffle,".source.json"))?;
  crate::Config::load(&self.path)?;
  let log=std::fs::File::create(self.root.join("Data").join("engine.stderr.log"))?;
  let live=manual&&self.cfg["source"]["mode"]=="custom";
  let mut command=Command::new(std::env::current_exe()?);command.arg("--config").arg(&self.path);if live{command.arg("--v3-live");}else if manual{command.arg("--manual-v3");}self.child.set(command.stdout(Stdio::from(log.try_clone()?)).stderr(Stdio::from(log)).spawn()?,port);
  self.ready=false;self.master_dirty=false;self.started_at=Some(Instant::now());self.next_probe=Instant::now();
  Ok(())
 }
}
impl Drop for Launcher{fn drop(&mut self){self.stop();}}
fn nav_icon(painter:&egui::Painter,r:egui::Rect,page:Page,color:egui::Color32){
 let s=egui::Stroke::new(1.65,color);let c=r.center();let pt=|x:f32,y:f32|egui::pos2(c.x+x,c.y+y);
 let line=|a:(f32,f32),b:(f32,f32)|{painter.line_segment([pt(a.0,a.1),pt(b.0,b.1)],s);};
 let rect=|x:f32,y:f32,w:f32,h:f32|{painter.rect_stroke(egui::Rect::from_min_size(pt(x,y),egui::vec2(w,h)),egui::CornerRadius::same(2),s,egui::StrokeKind::Inside);};
 match page{
 Page::Overview=>{for (x,y) in [(-8.,-8.),(1.,-8.),(-8.,1.),(1.,1.)]{rect(x,y,7.,7.);}},
 Page::Paths=>{painter.add(egui::Shape::line(vec![pt(-8.,6.),pt(-8.,-6.),pt(-2.,-6.),pt(0.,-3.),pt(8.,-3.),pt(8.,6.),pt(-8.,6.)],s));},
 Page::Source=>{painter.circle_stroke(pt(-5.,0.),3.,s);painter.circle_stroke(pt(5.,0.),3.,s);line((-2.,0.),(2.,0.));line((-5.,-6.),(-5.,-3.));line((5.,3.),(5.,6.));},
 Page::Control=>{for (x,h) in [(-7.,3.),(-3.,7.),(1.,5.),(5.,8.)]{line((x,-h),(x,h));}},
 Page::Output=>{painter.add(egui::Shape::line(vec![pt(-8.,-3.),pt(-4.,-3.),pt(1.,-7.),pt(1.,7.),pt(-4.,3.),pt(-8.,3.),pt(-8.,-3.)],s));painter.add(egui::Shape::line(vec![pt(4.,-5.),pt(7.,-2.),pt(7.,2.),pt(4.,5.)],s));},
 Page::Appearance=>{painter.circle_stroke(c,7.,s);painter.circle_filled(pt(-2.,-2.),1.3,color);painter.circle_filled(pt(3.,-1.),1.3,color);painter.circle_filled(pt(0.,3.),1.3,color);},
 Page::Advanced=>{for y in [-5.,0.,5.]{line((-8.,y),(8.,y));painter.circle_filled(pt(if y==0.{3.}else{-3.},y),2.3,color);}}
 }
}
fn navigation(ui:&mut egui::Ui,p:Palette,page:Page,label:&str,active:bool)->bool{
 let (r,res)=ui.allocate_exact_size(egui::vec2(ui.available_width(),39.),egui::Sense::click());
 let f=ui.ctx().animate_bool(res.id,active||res.hovered());
 if f>0.{ui.painter().rect_filled(r,egui::CornerRadius::same(9),p.selected.gamma_multiply(f));}
 if active{ui.painter().rect_filled(egui::Rect::from_min_size(egui::pos2(r.left()+2.,r.top()+9.),egui::vec2(3.,21.)),egui::CornerRadius::same(2),p.accent);}
 let color=if active{p.accent}else{p.text};
 nav_icon(ui.painter(),egui::Rect::from_center_size(egui::pos2(r.left()+23.,r.center().y),egui::vec2(19.,19.)),page,color);
 ui.painter().text(egui::pos2(r.left()+43.,r.center().y),egui::Align2::LEFT_CENTER,label,egui::FontId::proportional(14.),color);
 if res.has_focus(){ui.painter().rect_stroke(r,egui::CornerRadius::same(9),egui::Stroke::new(1.,p.accent),egui::StrokeKind::Inside);}
 res.clicked()
}
fn title_bar(ctx:&egui::Context,p:Palette){
 egui::TopBottomPanel::top("custom_title").exact_height(38.).frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::symmetric(10,2))).show(ctx,|ui|{
  let r=ui.max_rect();let max=ctx.input(|i|i.viewport().maximized.unwrap_or(false));
  let drag=egui::Rect::from_min_max(r.min,egui::pos2((r.right()-140.).max(r.left()),r.bottom()));
  let res=ui.interact(drag,egui::Id::new("title_drag"),egui::Sense::click_and_drag());
  if res.double_clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));}else if res.drag_started(){ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);}
  ui.painter().text(egui::pos2(r.left()+7.,r.center().y),egui::Align2::LEFT_CENTER,"LOL Sound Engine",egui::FontId::proportional(12.),p.muted);
  for (i,label) in ["最小化","最大化 / 還原","關閉"].iter().enumerate(){
   let rr=egui::Rect::from_min_size(egui::pos2(r.right()-132.+44.*i as f32,r.top()),egui::vec2(42.,r.height()));
   let b=ui.interact(rr,egui::Id::new(("caption",i)),egui::Sense::click()).on_hover_text(*label);
   if b.hovered(){ui.painter().rect_filled(rr,egui::CornerRadius::same(6),if i==2{rgb(164,49,65)}else{p.selected});}
   let c=rr.center();let s=egui::Stroke::new(1.4,p.text);let point=|x:f32,y:f32|c+egui::vec2(x,y);
   match i{0=>{ui.painter().line_segment([point(-5.,1.),point(5.,1.)],s);},1=>{if max{let rear=egui::Rect::from_center_size(c+egui::vec2(1.5,-1.5),egui::vec2(8.,8.));let front=egui::Rect::from_center_size(c+egui::vec2(-1.5,1.5),egui::vec2(8.,8.));ui.painter().rect_stroke(rear,egui::CornerRadius::ZERO,s,egui::StrokeKind::Inside);ui.painter().rect_filled(front,egui::CornerRadius::ZERO,if b.hovered(){p.selected}else{p.bg});ui.painter().rect_stroke(front,egui::CornerRadius::ZERO,s,egui::StrokeKind::Inside);}else{ui.painter().rect_stroke(egui::Rect::from_center_size(c,egui::vec2(10.,9.)),egui::CornerRadius::ZERO,s,egui::StrokeKind::Inside);}},_=>{ui.painter().line_segment([point(-5.,-5.),point(5.,5.)],s);ui.painter().line_segment([point(5.,-5.),point(-5.,5.)],s);}}
   if b.clicked(){ctx.send_viewport_cmd(match i{0=>egui::ViewportCommand::Minimized(true),1=>egui::ViewportCommand::Maximized(!max),_=>egui::ViewportCommand::Close});}
  }
 });
}
fn resize_edges(ctx:&egui::Context){
 use egui::viewport::ResizeDirection as D;
 if ctx.input(|i|i.viewport().maximized.unwrap_or(false)){return;}
 let r=ctx.screen_rect();let n=5.;let c=11.;
 let edge=ctx.input(|i|i.pointer.hover_pos()).and_then(|p|{
  let l=p.x<=r.left()+n;let t=p.y<=r.top()+n;let rr=p.x>=r.right()-n;let b=p.y>=r.bottom()-n;
  if (l||p.x<r.left()+c)&&(t||p.y<r.top()+c)&&(l||t){Some((D::NorthWest,egui::CursorIcon::ResizeNwSe))}
  else if (rr||p.x>r.right()-c)&&(t||p.y<r.top()+c)&&(rr||t){Some((D::NorthEast,egui::CursorIcon::ResizeNeSw))}
  else if (l||p.x<r.left()+c)&&(b||p.y>r.bottom()-c)&&(l||b){Some((D::SouthWest,egui::CursorIcon::ResizeNeSw))}
  else if (rr||p.x>r.right()-c)&&(b||p.y>r.bottom()-c)&&(rr||b){Some((D::SouthEast,egui::CursorIcon::ResizeNwSe))}
  else if l{Some((D::West,egui::CursorIcon::ResizeHorizontal))}else if rr{Some((D::East,egui::CursorIcon::ResizeHorizontal))}else if t{Some((D::North,egui::CursorIcon::ResizeVertical))}else if b{Some((D::South,egui::CursorIcon::ResizeVertical))}else{None}
 });
 if let Some((direction,cursor))=edge{ctx.set_cursor_icon(cursor);if ctx.input(|i|i.pointer.primary_pressed()){ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(direction));}}
}

impl eframe::App for Launcher{
 fn clear_color(&self,_:&egui::Visuals)->[f32;4]{if self.acrylic_active{[0.,0.,0.,0.]}else{let c=Palette::new(self.light,self.preset).bg;[c.r() as f32/255.,c.g() as f32/255.,c.b() as f32/255.,1.]}}
 fn update(&mut self,ctx:&egui::Context,frame:&mut eframe::Frame){
  {use raw_window_handle::{HasWindowHandle,RawWindowHandle};if let Ok(h)=frame.window_handle(){if let RawWindowHandle::Win32(h)=h.as_raw(){self.hwnd.store(h.hwnd.get(),Ordering::Release);}}}
  while let Ok(results)=self.media_rx.try_recv(){self.media_busy=false;let mut errors=vec![];let mut count=0;for result in results{match result{Ok(id)=>{self.appearance.layers.push(Layer{id,..Default::default()});self.appearance_dirty=true;count+=1;},Err(e)=>errors.push(e)}}self.status=if errors.is_empty(){format!("已加入 {count} 個背景素材")}else{format!("已加入 {count} 個背景素材；{}",errors.join("；"))};}
  while let Ok(action)=self.tray_rx.try_recv(){match action{
   TrayAction::Show=>{ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Focus);},
   TrayAction::Web=>self.open_web(),TrayAction::Stopped=>{if self.child.is_none(){self.reset_stopped();self.status="引擎已停止".into();}},
   TrayAction::Exit=>{self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);return;}
  }}
  if ctx.input(|i|i.viewport().close_requested())&&!self.exit_requested&&self.close_to_tray&&self.tray.is_some(){self.images.pause(true);ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));return;}
  if self.child.reap(){self.master=None;self.master_dirty=false;self.ready=false;self.open_when_ready=false;self.status=self.failure_text();}
  self.probe(ctx);
  if self.preview.as_ref().is_some_and(|p|p.sink.empty()){self.preview=None;}
  if matches!(self.page,Page::Paths|Page::Control)&&(self.asset_doc.is_none()||Instant::now()>=self.next_assets){self.next_assets=Instant::now()+Duration::from_secs(2);let path=crate::official_preset::active_path(&self.root,&self.cfg);let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));self.asset_doc=Some(match crate::official_preset::document(&path){Ok(mut doc)=>{let inspected=if doc["preview_only"]==true{crate::rule_inspect::inspect(&doc["parsed"],&root)}else{crate::rule_inspect::inspect_basic(&doc["parsed"],&root)};match inspected{Ok(v)=>doc["inspection"]=v,Err(e)=>doc["error"]=json!(e)}doc},Err(e)=>json!({"error":e})});}
  ctx.request_repaint_after(Duration::from_millis(350));
  let acrylic=(self.appearance.acrylic,self.light,self.custom_title);
  if self.acrylic_attempt!=Some(acrylic){self.acrylic_attempt=Some(acrylic);match crate::native_appearance::acrylic(frame,acrylic.0,acrylic.1,acrylic.2){Ok(())=>self.acrylic_active=acrylic.0,Err(e)=>{self.acrylic_active=false;if acrylic.0{self.status=e;}}}}
  self.images.pause(ctx.input(|i|i.viewport().minimized==Some(true)));
  let p=self.palette();p.style(ctx,self.light);
  if self.custom_title{let mut caption=Palette::new(self.light,self.preset);caption.accent=p.accent;title_bar(ctx,caption);}
  egui::SidePanel::left("navigation").exact_width(205.).resizable(false).frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin::same(17))).show(ctx,|ui|{
   brand(ui,p);ui.add_space(22.);muted(ui,p,"管理中心");
   for (page,name) in [(Page::Overview,"總覽"),(Page::Control,"音效控制"),(Page::Paths,"音效資源"),(Page::Source,"事件來源"),(Page::Output,"音訊輸出"),(Page::Appearance,"外觀設定"),(Page::Advanced,"進階設定")]{if navigation(ui,p,page,name,self.page==page){if self.page!=page{self.preview=None;if page==Page::Control{self.read_control_volumes();}}self.page=page;if matches!(page,Page::Source|Page::Output){self.sync_live();}}}
   ui.with_layout(egui::Layout::bottom_up(egui::Align::Min),|ui|{ui.horizontal(|ui|{let (r,_)=ui.allocate_exact_size(egui::vec2(9.,9.),egui::Sense::hover());ui.painter().circle_filled(r.center(),4.,if self.ready{rgb(57,190,139)}else if self.child.is_some(){rgb(226,180,82)}else{p.muted});ui.label(if self.ready{if self.manual_mode{"V3 手動測試"}else{"服務已就緒"}}else if self.child.is_some(){"啟動中"}else{"引擎未啟動"});});});
  });
  egui::TopBottomPanel::bottom("footer").frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin::symmetric(16,8))).show(ctx,|ui|{
   ui.horizontal_wrapped(|ui|{
    if primary(ui,p,"啟動引擎",self.child.is_none()).clicked(){self.status=match self.start(){Ok(())=>"引擎程序已啟動，請檢查連線。".into(),Err(e)=>e.to_string()};}
    if action(ui,p,"停止引擎",self.child.is_some(),ActionStyle::Danger).clicked(){self.stop();self.status="引擎已停止".into();}
    if action(ui,p,"開啟網頁管理面板",true,ActionStyle::Secondary).clicked(){self.open_web();}
   });muted(ui,p,&self.status);
   if self.manual_mode{muted(ui,p,"V3 手動測試模式：自動遊戲事件未啟用。");}
   self.mixer_footer(ui,p);
  });
  egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(18))).show(ctx,|ui|{
   if !self.acrylic_active{backdrop(ui,p);}
   let state=self.state_path();self.images.paint(ui,&state,&self.appearance);
   egui::ScrollArea::vertical().id_salt(("page",self.page as u8)).auto_shrink([false,false]).show(ui,|ui|{
    let running=self.child.is_some();
    match self.page{
     Page::Overview=>{
      heading(ui,p,"總覽","音效引擎與播放狀態");
      p.surface(p.card,14).show(ui,|ui|{
       ui.set_min_width(ui.available_width());ui.horizontal(|ui|{
        let (r,_)=ui.allocate_exact_size(egui::vec2(43.,43.),egui::Sense::hover());ui.painter().rect_filled(r,egui::CornerRadius::same(13),p.selected);nav_icon(ui.painter(),r,Page::Output,p.accent);
        ui.vertical(|ui|{muted(ui,p,"ENGINE STATUS");ui.label(egui::RichText::new(if self.ready{"引擎運行中"}else if running{"正在啟動"}else{"引擎已停止"}).size(22.).strong().color(if self.ready{p.accent}else{p.text}));});
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{let label=if self.ready{"已連線"}else if running{"等待服務"}else{"離線"};ui.label(egui::RichText::new(label).size(12.).color(if self.ready{rgb(70,194,143)}else{p.muted}));});
       });
       let names=self.snapshot["event_decks"].as_array().map(|a|a.iter().filter_map(|d|d["name"].as_str()).collect::<Vec<_>>().join(" · ")).unwrap_or_default();
       let msg=if !self.ready{"啟動後可直接管理音效，不必手動重新整理網頁。".to_owned()}else if !names.is_empty(){format!("播放中：{names}")}else if let Some(t)=self.snapshot["track_name"].as_str(){format!("背景音樂：{t}")}else{"尚無播放中的音效".to_owned()};muted(ui,p,msg);
      });
      ui.columns(2,|cols|{
       section(&mut cols[0],p,"事件來源","",|ui|{ui.label(egui::RichText::new(if self.cfg["source"]["mode"]=="custom"{"作者自訂 API"}else{"LOL 官方 API"}).size(18.).strong());muted(ui,p,if self.snapshot["api_connected"]==true&&self.ready{"遊戲 API 已連線"}else{"等待遊戲"});if action(ui,p,"調整來源",true,ActionStyle::Ghost).clicked(){self.page=Page::Source;self.sync_live();}});
       section(&mut cols[1],p,"音訊輸出","",|ui|{let obs=self.cfg["output"]["obs"].as_bool().unwrap_or(false);let native=self.cfg["output"]["native"].as_bool().unwrap_or(true);ui.label(egui::RichText::new(match (obs,native){(true,true)=>"OBS + 原生",(true,false)=>"OBS",(false,true)=>"Windows 原生",_=>"已停用"}).size(18.).strong());muted(ui,p,"目前設定");if action(ui,p,"調整輸出",true,ActionStyle::Ghost).clicked(){self.page=Page::Output;self.sync_live();}});
      });
      section(ui,p,"總音量","",|ui|{
       ui.horizontal_wrapped(|ui|{
        if let Some(mut volume)=self.master{
         let res=ui.add_enabled(self.ready,egui::Slider::new(&mut volume,0.0..=100.0).step_by(1.).suffix("%"));if res.changed(){self.master=Some(volume);self.master_dirty=true;}
         if action(ui,p,"套用",self.ready&&self.master_dirty,ActionStyle::Primary).clicked()||res.drag_stopped(){if self.master_dirty&&self.ready{match self.api("/api/volumes",Some(&json!({"scope":"master","volume":volume}))){Ok(_)=>{self.master_dirty=false;self.status="音量已套用並保存".into();},Err(e)=>self.status=e}}}
        }else{muted(ui,p,"引擎就緒後自動讀取音量");}
       });
      });
      section(ui,p,"OBS 播放網址","",|ui|{let url=format!("{}/player",self.origin());ui.horizontal_wrapped(|ui|{ui.label(egui::RichText::new(&url).monospace().color(p.accent).size(12.));if action(ui,p,"複製",true,ActionStyle::Ghost).clicked(){ctx.copy_text(url);self.status=if self.ready{"已複製 OBS 網址".into()}else{"已複製；引擎啟動後網址才可使用".into()};}});});
     },
     Page::Control=>{
      heading(ui,p,"音效控制","依事件類型收合，直接調整每首音效的音量");
      ui.horizontal_wrapped(|ui|{
       ui.add(egui::TextEdit::singleline(&mut self.asset_filter).hint_text("搜尋事件、音效池或檔名").desired_width(300.));
       if ui.button("重新讀取").clicked(){self.asset_doc=None;self.next_assets=Instant::now();self.read_control_volumes();}
       if ui.add_enabled(self.preview.is_some(),egui::Button::new("停止試聽")).clicked(){self.preview=None;}
      });
      let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));
      let editable=self.ready||!running;
      let playing=self.preview.as_ref().map(|p|(p.id.as_str(),p.key.as_str()));
      if let Some(doc)=self.asset_doc.as_ref(){
       let action=sound_control(ui,p,doc,&self.asset_filter,&root,&self.control_volumes,editable,playing,self.ready,&self.snapshot);
       if let Some(action)=action{self.status=match self.control_action(action){Ok(())=>"音效控制已套用".into(),Err(e)=>e};}
      }
     },
     Page::Paths=>{
      heading(ui,p,"音效資源","選擇總目錄，讓引擎管理事件與背景音樂資料夾。");
      section(ui,p,"音效總目錄","選擇後同步原始 Events.jsonc 的素材路徑；相對路徑跟隨總目錄。",|ui|{
       ui.add_enabled_ui(!running,|ui|{
        let id=egui::Id::new("event_root_draft");let mut path=ui.data_mut(|d|d.get_temp::<String>(id)).unwrap_or_else(||string(&self.cfg["paths"]["event_root"]));
        let edit=ui.add(egui::TextEdit::singleline(&mut path).hint_text("選擇音效資料夾").desired_width(ui.available_width()));
        if edit.changed(){ui.data_mut(|d|d.insert_temp(id,path.clone()));}
        let apply=edit.lost_focus()&&ui.input(|i|i.key_pressed(egui::Key::Enter));
        let picked=if primary(ui,p,"選擇資料夾",true).clicked(){rfd::FileDialog::new().pick_folder()}else{None};
        let target=picked.or_else(||(primary(ui,p,"套用總目錄並同步 JSONC",true).clicked()||apply).then(||PathBuf::from(&path)));
        if let Some(target)=target{self.status=self.change_event_root(&target).unwrap_or_else(|e|e);ui.data_mut(|d|d.remove::<String>(id));}
       });
       if running{muted(ui,p,"修改總目錄前請停止引擎。");}
       if ui.button("開啟音效總目錄").clicked(){let path=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if path.is_dir(){let _=Command::new("explorer.exe").arg(path).spawn();}}
      });
      section(ui,p,"事件規則檔","直接引用原始 JSONC；不複製檔案。停止引擎後可選擇其他規則。",|ui|{
       let active=crate::official_preset::active_path(&self.root,&self.cfg);muted(ui,p,if active.as_os_str().is_empty(){"尚未選擇自訂規則檔".into()}else{active.display().to_string()});
       if ui.add_enabled(!running,egui::Button::new("選擇自訂 Events.jsonc（直接引用）")).clicked(){
        if let Some(source)=rfd::FileDialog::new().add_filter("JSONC",&["jsonc","json"]).pick_file(){
         self.status=match self.select_rule_file(&source){Ok(n)=>format!("已引用原始規則（{n} 個音效事件）"),Err(e)=>e};
        }
       }
       if ui.add_enabled(!running&&!string(&self.cfg["source"]["manager_file"]).is_empty(),egui::Button::new("使用 API Manager 同目錄 Events.jsonc")).clicked(){
        let manager=PathBuf::from(string(&self.cfg["source"]["manager_file"]));
        self.status=match manager.parent().map(|p|p.join("Events.jsonc")){Some(path)=>match self.select_rule_file(&path){Ok(n)=>format!("已引用 API Manager 共用規則（{n} 個音效事件）"),Err(e)=>e},None=>"請先選擇 API Manager".into()};
       }
       if ui.button("開啟規則目錄").clicked(){if let Some(dir)=active.parent(){let _=Command::new("explorer.exe").arg(dir).spawn();}}
       if ui.add_enabled(!running,egui::Button::new("建立所有事件音效資料夾")).clicked(){self.status=match crate::official_preset::ensure_selected(&self.root,&self.cfg).and_then(|p|crate::official_preset::create_folders(&p,&PathBuf::from(string(&self.cfg["paths"]["event_root"])))){Ok(ids)=>format!("已建立／確認 {} 個事件資料夾",ids.len()),Err(e)=>e};}
      });
      section(ui,p,"背景音樂資料夾","可獨立指定七種 BGM 路徑，留空使用音效總目錄下的預設資料夾。",|ui|{
       let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));ui.add_enabled_ui(!running,|ui|{
        choose_bgm(ui,"整局",&mut self.cfg["paths"]["bgm_default"],&root,"./assets/bgm/default");
        for (key,name) in BGM_CATEGORIES{choose_bgm(ui,name,&mut self.cfg["paths"]["bgm_categories"][key],&root,&format!("./assets/bgm/{key}"));}
       });if running{muted(ui,p,"停止引擎後修改，重新啟動套用。");}
      });
      section(ui,p,"個別事件素材","自動讀取目前規則，依 MAIN／EXCEPTION 分類。可在停止引擎時設定素材。",|ui|{
       ui.horizontal_wrapped(|ui|{ui.add(egui::TextEdit::singleline(&mut self.asset_filter).hint_text("搜尋事件名稱／ID").desired_width(250.));if ui.button("重新讀取").clicked(){self.asset_doc=None;self.next_assets=Instant::now();}});
       if let Some(doc)=self.asset_doc.as_ref(){if let Some(e)=doc["error"].as_str(){muted(ui,p,format!("規則載入失敗：{e}"));return;}if doc["preview_only"]==true{let edit=v3_resources(ui,p,doc,&self.asset_filter,!running);if let Some((pool,reset))=edit{self.status=match self.edit_v3_folder(&pool,reset){Ok(())=>"素材設定已處理".into(),Err(e)=>e};}return;}}
       let rows:Vec<(String,Value)>=self.asset_doc.as_ref().and_then(|d|d["parsed"]["events"].as_object()).map(|o|o.iter().map(|(k,v)|(k.clone(),v.clone())).collect()).unwrap_or_default();
       let filter=self.asset_filter.trim().to_lowercase();let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));let editable=self.ready||!running;
       muted(ui,p,format!("共 {} 個事件",rows.len()));
       for channel in ["main","exception"]{
        ui.label(egui::RichText::new(channel.to_uppercase()).strong());
        for (id,d) in rows.iter().filter(|(id,d)|d["channel"]==channel&&(filter.is_empty()||id.to_lowercase().contains(&filter)||string(&d["display_name"]).to_lowercase().contains(&filter))){
         ui.push_id(id,|ui|{
          p.surface(p.field,8).show(ui,|ui|{
           ui.horizontal_wrapped(|ui|{ui.label(egui::RichText::new(string(&d["display_name"])).strong());muted(ui,p,format!("{id} · Level {}{}",d["priority"],if d["enabled"]==false{" · 停用"}else{""}));});
           let folder=d["audio"]["folder_path"].as_str().map(|s|root.join(s));
           if let Some(dir)=&folder{muted(ui,p,dir.display().to_string());}
           let count=d["audio"]["file_paths"].as_array().map_or(0,Vec::len);
           if count>0{muted(ui,p,format!("另外指定 {count} 首 MP3"));}
           ui.horizontal_wrapped(|ui|{
            if ui.add_enabled(folder.as_ref().is_some_and(|p|p.is_dir()),egui::Button::new("開啟資料夾")).clicked(){if let Some(dir)=&folder{let _=Command::new("explorer.exe").arg(dir).spawn();}}
            if ui.add_enabled(editable,egui::Button::new("變更資料夾")).clicked(){self.asset_id=id.clone();self.status=match self.pick_assets(true){Ok(())=>"素材操作完成".into(),Err(e)=>e};}
            if ui.add_enabled(editable,egui::Button::new("選擇 MP3")).clicked(){self.asset_id=id.clone();self.status=match self.pick_assets(false){Ok(())=>"素材操作完成".into(),Err(e)=>e};}
           });
          });
         });
        }
       }
       if rows.is_empty(){muted(ui,p,"目前無事件或規則無效；請套用官方範本或匯入自訂規則。");}
      });
      section(ui,p,"遊戲音樂音量","選用：唯讀 game.cfg，跟隨遊戲音樂音量。",|ui|{muted(ui,p,string(&self.cfg["paths"]["lol_game_cfg"]));if ui.add_enabled(!running,egui::Button::new("選擇 game.cfg")).clicked(){if let Some(p)=rfd::FileDialog::new().pick_file(){self.cfg["paths"]["lol_game_cfg"]=json!(p);}}});
     },
     Page::Source=>{
      heading(ui,p,"事件來源","兩種 API 共用同一套事件與音效規則。");
      section(ui,p,"選擇 API","預設直接使用 Riot 官方本機 API。",|ui|{
       let mut mode=string(&self.cfg["source"]["mode"]);if mode.is_empty(){mode="official".into();}
       ui.radio_value(&mut mode,"official".into(),"LOL 官方 API（2999）");muted(ui,p,"獨立運行，不需要 Python。");
       ui.radio_value(&mut mode,"custom".into(),"作者自訂 API Manager");muted(ui,p,"使用既有 API Manager 的本機資料快取。");self.cfg["source"]["mode"]=json!(mode);
       if mode=="custom"{muted(ui,p,string(&self.cfg["source"]["manager_file"]));if ui.add_enabled(!running,egui::Button::new("選擇 Python 檔案")).clicked(){if let Some(p)=rfd::FileDialog::new().add_filter("Python",&["py","pyw"]).pick_file(){self.cfg["source"]["manager_file"]=json!(p);}}}
       let mut fallback=self.cfg["source"]["fallback_official"].as_bool().unwrap_or(true);toggle(ui,p,&mut fallback,"無法連線時回退官方 API");self.cfg["source"]["fallback_official"]=json!(fallback);
       if running{if primary(ui,p,"即時套用來源",true).clicked(){self.status=match self.api("/api/source",Some(&json!({"mode":mode,"fallback_official":fallback}))){Ok(_)=>"來源已套用".into(),Err(e)=>e};}if ui.button("重新讀取引擎設定").clicked(){self.sync_live();}}
      });
      section(ui,p,"事件規則範本","API 來源與音效規則分開；官方模式不用另外匯入 JSON。",|ui|{
       let was_official=crate::official_preset::is_official(&self.root,&self.cfg);let mut official=was_official;
       ui.add_enabled_ui(!running,|ui|{ui.radio_value(&mut official,true,"官方基礎事件範本");ui.radio_value(&mut official,false,"自訂 Events.jsonc");});
       if official!=was_official{crate::official_preset::select_mode(&self.root,&mut self.cfg,official);self.asset_doc=None;self.next_assets=Instant::now();self.status=match self.save_ui(){Ok(())=>"規則來源已保存".into(),Err(e)=>e};}
       let mode=if official{"official"}else{"custom"};
       let path=crate::official_preset::active_path(&self.root,&self.cfg);muted(ui,p,if path.as_os_str().is_empty(){"尚未選擇自訂規則檔".into()}else{path.display().to_string()});
       if ui.add_enabled(!running,egui::Button::new("選擇原始 JSONC 檔案")).clicked(){if let Some(path)=rfd::FileDialog::new().add_filter("JSONC",&["jsonc","json"]).pick_file(){self.status=match self.select_rule_file(&path){Ok(n)=>format!("已引用原始規則（{n} 個音效事件）"),Err(e)=>e};}}
       muted(ui,p,if mode=="official"{"官方範本：自動建目錄、放 MP3 即可，沒有音檔則略過。"}else{"自訂規則：在音效資源選取原始 Events.jsonc，不複製，也不覆蓋官方範本。"});
       if ui.add_enabled(!running,egui::Button::new("套用範本並建立資料夾")).clicked(){
        let path=crate::official_preset::active_path(&self.root,&self.cfg);
        let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));
        self.status=if !root.is_absolute(){"請先選擇音效總目錄".into()}else{match crate::official_preset::ensure_selected(&self.root,&self.cfg).and_then(|p|crate::catalog::Catalog::load(&p)).and_then(|c|c.create_folders(&root)){Ok(ids)=>{self.asset_doc=None;match self.save_ui(){Ok(())=>format!("已建立／確認 {} 個事件資料夾",ids.len()),Err(e)=>e}},Err(e)=>e}};
       }
      });
      section(ui,p,"官方新事件探索","記錄新 EventName 與欄位型態，不記錄玩家名稱或原始值。停止引擎後可加入目前規則。",|ui|{
       let found=crate::official_preset::read_discoveries(&crate::official_preset::discoveries_path(&self.root));
       if found.is_empty(){muted(ui,p,"尚未發現未收錄的事件。");}
       let path=crate::official_preset::active_path(&self.root,&self.cfg);
       let existing=crate::catalog::Catalog::load(&path).ok();
       for (name,fields) in found{
        ui.label(egui::RichText::new(&name).strong());muted(ui,p,fields.iter().map(|(k,v)|format!("{k}: {v}")).collect::<Vec<_>>().join(" · "));
        let mapped=existing.as_ref().is_some_and(|c|c.events.values().any(|d|d.trigger.as_ref().is_some_and(|t|t.event==name)));
        if ui.add_enabled(!running&&!mapped,egui::Button::new(if mapped{"已加入"}else{"建立事件及資料夾"})).clicked(){
         let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));
         self.status=if !root.is_absolute(){"請先選擇音效總目錄".into()}else{match crate::official_preset::ensure_selected(&self.root,&self.cfg).and_then(|p|crate::official_preset::add_discovered(&p,&root,&name)){Ok(id)=>{self.asset_doc=None;format!("已新增 {id}")},Err(e)=>e}};
        }
       }
      });
     },
     Page::Output=>{
      heading(ui,p,"音訊輸出","獨立控制 Windows 原生音訊與 OBS 播放。");
      section(ui,p,"輸出模式","兩種播放模式可各自啟用。",|ui|{
       let mut obs=self.cfg["output"]["obs"].as_bool().unwrap_or(false);let mut native=self.cfg["output"]["native"].as_bool().unwrap_or(true);
       toggle(ui,p,&mut native,"Windows 原生音訊");muted(ui,p,"透過 WASAPI 播放，不需要瀏覽器。");toggle(ui,p,&mut obs,"OBS Browser Source");muted(ui,p,"適合直播或錄影時使用。");self.cfg["output"]["obs"]=json!(obs);self.cfg["output"]["native"]=json!(native);
       if obs&&native{muted(ui,p,"雙輸出可能造成重複聽到音效。");}
      });
      section(ui,p,"音訊裝置","可跟隨 Windows 預設，或指定輸出裝置。",|ui|{
       let mut device=string(&self.cfg["output"]["device"]);egui::ComboBox::from_id_salt("output_device").width(ui.available_width().min(450.)).selected_text(if device.is_empty(){"Windows 預設"}else{device.as_str()}).show_ui(ui,|ui|{ui.selectable_value(&mut device,String::new(),"Windows 預設");for name in crate::native_audio::devices(){ui.selectable_value(&mut device,name.clone(),name);}});self.cfg["output"]["device"]=if device.is_empty(){Value::Null}else{json!(device)};
       if primary(ui,p,"儲存並套用",self.ready||!running).clicked(){self.preview=None;self.status=match self.apply_output(){Ok(())=>"輸出設定已保存；請確認實際裝置狀態".into(),Err(e)=>e};}if running&&ui.button("重新讀取引擎設定").clicked(){self.sync_live();}if self.ready&&ui.button("查看實際輸出裝置").clicked(){self.status=self.api("/api/output",None).map(|v|string(&v["native_status"])).unwrap_or_else(|e|e);}
      });
     },
     Page::Appearance=>{
      heading(ui,p,"外觀設定","選擇適合自己的介面風格。");
      section(ui,p,"視窗標題列","自訂標題列與主題一致；可切回 Windows 原生標題列。",|ui|{if toggle(ui,p,&mut self.custom_title,"使用自訂標題列").changed(){ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(!self.custom_title));}});
      section(ui,p,"主題","EXE 主題會保存於本機 Settings.jsonc。",|ui|{
       let before=self.light;ui.horizontal(|ui|{ui.selectable_value(&mut self.light,false,"深色主題");ui.selectable_value(&mut self.light,true,"淺色主題");});
       if before!=self.light{self.appearance_dirty=true;Palette::new(self.light,self.preset).style(ctx,self.light);}
       if let Some(next)=style_preview(ui,self.light,self.preset){self.preset=next;self.appearance_dirty=true;Palette::new(self.light,self.preset).style(ctx,self.light);}
       if self.preset==Preset::Hextech{muted(ui,p,"海克斯使用固定深色配色；其他風格可切換深淺。");}
       if primary(ui,p,"保存外觀",true).clicked(){self.status=match self.save_appearance(){Ok(())=>"外觀已保存並同步".into(),Err(e)=>e};}
      });
      section(ui,p,"透明度與強調色","Windows 11 Acrylic 由 DWM 提供，失敗時保留原本不透明介面。",|ui|{
       if toggle(ui,p,&mut self.appearance.linked,"EXE 與網頁主題同步").changed(){self.appearance_dirty=true;}
       if toggle(ui,p,&mut self.appearance.acrylic,"Windows Acrylic 毛玻璃").changed(){self.appearance_dirty=true;}
       if ui.add(egui::Slider::new(&mut self.appearance.card_opacity,0.15..=1.).text("卡片不透明度")).changed(){self.appearance_dirty=true;}
       let mut custom=self.appearance.accent.is_some();if toggle(ui,p,&mut custom,"自訂強調色").changed(){self.appearance.accent=custom.then_some([p.accent.r(),p.accent.g(),p.accent.b()]);self.appearance_dirty=true;}
       if let Some(mut color)=self.appearance.accent{if ui.color_edit_button_srgb(&mut color).changed(){self.appearance.accent=Some(color);self.appearance_dirty=true;}}
       if ui.button("重新載入共用設定").clicked(){self.appearance_dirty=false;let a=Appearance::load(&self.state_path());self.sync_appearance(a);}
      });
      section(ui,p,"背景圖層","圖片與影片圖層，支援大型檔案及多圖層。",|ui|{
       if primary(ui,p,if self.media_busy{"匯入中…"}else{"新增圖片／影片"},!self.media_busy).clicked(){self.status=match self.add_wallpaper(ctx){Ok(())=>if self.media_busy{"正在串流匯入背景素材".into()}else{"已取消".into()},Err(e)=>e};}
       let mut remove=None;let mut up=None;let mut changed=false;
       for (i,l) in self.appearance.layers.iter_mut().enumerate(){ui.group(|ui|{ui.horizontal_wrapped(|ui|{ui.label(if appearance::is_video(&l.id){"影片圖層"}else{"圖片圖層"});if let Some(e)=self.images.error(&l.id){ui.colored_label(egui::Color32::LIGHT_RED,format!("影片解碼失敗：{e}"));}if ui.button("上移").clicked(){up=Some(i);}if ui.button("移除").clicked(){remove=Some(i);}});
        egui::ComboBox::from_id_salt(("wall_fit",i)).selected_text(&l.fit).show_ui(ui,|ui|{for mode in ["cover","contain","stretch","original"]{changed|=ui.selectable_value(&mut l.fit,mode.to_owned(),mode).changed();}});
        let mut zoom=l.zoom*100.;ui.horizontal(|ui|{if ui.add(egui::Slider::new(&mut zoom,10.0..=400.).step_by(1.).suffix("%").text("縮放比例")).changed(){l.zoom=zoom/100.;changed=true;}if ui.button("100%").clicked(){l.zoom=1.;changed=true;}});
        for (label,v) in ["水平位置","垂直位置"].into_iter().zip(l.offset.iter_mut()){let mut pct=*v*100.;if ui.add(egui::Slider::new(&mut pct,-100.0..=100.).step_by(1.).suffix("%").text(label)).changed(){*v=pct/100.;changed=true;}}
        if ui.button("置中").clicked(){l.offset=[0.;2];changed=true;}
        changed|=ui.add(egui::Slider::new(&mut l.opacity,0.0..=1.).text("透明度")).changed();changed|=ui.add(egui::Slider::new(&mut l.rotation,-180.0..=180.).text("旋轉")).changed();for (label,v) in ["上","右","下","左"].into_iter().zip(l.crop.iter_mut()){changed|=ui.add(egui::Slider::new(v,0.0..=0.45).text(format!("{label}裁切"))).changed();}
        changed|=toggle(ui,p,&mut l.flip_x,"水平翻轉").changed();changed|=toggle(ui,p,&mut l.flip_y,"垂直翻轉").changed();
       });}
       if let Some(i)=remove{self.appearance.layers.remove(i);changed=true;}else if let Some(i)=up.filter(|i|*i>0){self.appearance.layers.swap(i,i-1);changed=true;}
       egui::ComboBox::from_id_salt("wallpaper_audio_target").selected_text(if self.appearance.video_audio_target=="desktop"{"桌面控制中心"}else{"網頁控制中心"}).show_ui(ui,|ui|{changed|=ui.selectable_value(&mut self.appearance.video_audio_target,"desktop".to_owned(),"桌面播放影片音訊").changed();changed|=ui.selectable_value(&mut self.appearance.video_audio_target,"web".to_owned(),"網頁播放影片音訊").changed();});changed|=toggle(ui,p,&mut self.appearance.video_muted,"背景影片靜音").changed();changed|=ui.add(egui::Slider::new(&mut self.appearance.video_volume,0.0..=1.).text("影片獨立音量")).changed();self.appearance_dirty|=changed;
       if primary(ui,p,"保存所有外觀",true).clicked(){self.status=match self.save_appearance(){Ok(())=>"外觀已保存並同步".into(),Err(e)=>e};}
      });
     },
     Page::Advanced=>{
      heading(ui,p,"進階設定","管理本機服務、視窗行為及設定保存。");
      section(ui,p,"本機服務","預設 18787，避免干擾原本的 8787。",|ui|{
       ui.horizontal(|ui|{ui.label("本機 Port");ui.add(egui::DragValue::new(&mut self.port_edit).range(1024..=65535));if action(ui,p,"套用 Port",self.port_edit!=self.port(),ActionStyle::Primary).clicked(){self.status=match self.apply_port(){Ok(())=>"Port 已切換；OBS 請更新網址".into(),Err(e)=>e};}});
       muted(ui,p,"先綁定新 Port；若失敗保留舊服務。OBS 瀏覽器來源需更新網址。");
      });
      section(ui,p,"設定備份與還原","停止引擎後匯出／匯入本機設定。保留 JSONC 原文，媒體素材本身不包含在備份。",|ui|{
       ui.horizontal_wrapped(|ui|{
        if action(ui,p,"匯出設定",!running,ActionStyle::Secondary).clicked(){self.status=match self.export_settings(){Ok(())=>"匯出操作完成".into(),Err(e)=>e};}
        if action(ui,p,"匯入／還原設定",!running,ActionStyle::Secondary).clicked(){self.status=match self.import_settings(){Ok(s)=>s,Err(e)=>e};}
        if ui.button("開啟備份目錄").clicked(){let path=self.root.join("Data");let _=std::fs::create_dir_all(&path);let _=Command::new("explorer.exe").arg(path).spawn();}
       });
      });
      section(ui,p,"視窗行為","引擎可在系統匣背景運行。",|ui|{if self.tray.is_some(){toggle(ui,p,&mut self.close_to_tray,"關閉視窗時縮至系統匣");if ui.button("縮至系統匣").clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));}}else{muted(ui,p,"系統匣不可用，關閉視窗會停止引擎。");}if primary(ui,p,"保存介面與設定",true).clicked(){if running{self.sync_live();}self.status=match self.save_ui(){Ok(())=>"已保存".into(),Err(e)=>e};}if action(ui,p,"完全退出",true,ActionStyle::Danger).clicked(){self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);}});
     }
    }
   });
  });
  if self.custom_title{resize_edges(ctx);}
 }
}


struct LocalPreview{sink:rodio::Sink,_stream:rodio::OutputStream,id:String,key:String,channel:crate::events::Channel}
enum ControlAction{Volume{id:String,key:String,volume:f64,live:bool},Preview{id:String,key:String,file:String,channel:crate::events::Channel},StreamPreview{id:String,key:String,target:String},StreamStop{target:String},Stop}
fn sound_group(row:&Value)->String{
 if let Some(s)=row["ui_group"].as_str().filter(|s|!s.trim().is_empty()){return s.into();}
 if row["channel"]=="exception"{return "EXCEPTION 例外音效".into();}
 let source=string(&row["source"]).to_lowercase();
 if source.contains("baron")||source.contains("elder")||source=="dragonkill"||source=="heraldkill"||source=="hordekill"{"巴龍／遠古巨龍與野區物件".into()}
 else if source.contains("turret")||source.contains("inhib")||source.contains("nexus"){"防禦塔／兵營／門牙".into()}
 else if source=="championkill"||source.contains("multikill")||source.contains("triple_kill")||source=="firstblood"{"擊殺事件".into()}
 else if source.starts_with("decision."){"特殊戰況".into()}
 else{"其他 MAIN 事件".into()}
}
fn group_rows<'a>(rows:&'a [Value],filter:&str)->Vec<(String,Vec<&'a Value>)>{
 let needle=filter.trim().to_lowercase();
 let mut groups:std::collections::BTreeMap<String,Vec<&Value>>=std::collections::BTreeMap::new();
 for row in rows{let group=sound_group(row);if needle.is_empty()||group.to_lowercase().contains(&needle)||row.to_string().to_lowercase().contains(&needle){groups.entry(group).or_default().push(row);}}
 let order=["擊殺事件","防禦塔／兵營／門牙","巴龍／遠古巨龍與野區物件","特殊戰況","其他 MAIN 事件","EXCEPTION 例外音效"];
 let mut groups:Vec<_>=groups.into_iter().collect();
 groups.sort_by_key(|(name,_)|order.iter().position(|x|*x==name.as_str()).unwrap_or(order.len()));
 for (_,rows) in &mut groups{rows.sort_by(|a,b|a["priority"].as_f64().unwrap_or(0.).total_cmp(&b["priority"].as_f64().unwrap_or(0.)).then_with(||string(&a["id"]).cmp(&string(&b["id"]))));}
 groups
}
fn pool_label(row:&Value,pool:&Value)->String{
 match pool["variant"].as_str(){Some("female")=>"Female 版".into(),Some("non_female")=>"一般版".into(),_=>if row["pools"].as_array().is_some_and(|p|p.len()>1){string(&pool["id"])}else{String::new()}}
}
fn event_title(row:&Value)->String{
 let name=string(&row["display_name"]);if let Some(level)=row["priority"].as_f64(){format!("{name} · Level {level}")}else{name}
}
fn sound_control(ui:&mut egui::Ui,p:Palette,doc:&Value,filter:&str,root:&std::path::Path,volumes:&crate::volumes::Volumes,editable:bool,playing:Option<(&str,&str)>,ready:bool,snapshot:&Value)->Option<ControlAction>{
 let mut action=None;
 if doc["preview_only"]==true{muted(ui,p,"V3 自訂規則：Custom 來源啟用自動事件測試引擎；試聽不觸發正式仲裁。");}
 if let Some(e)=doc["error"].as_str(){ui.label(egui::RichText::new(e).color(rgb(233,140,115)));return None;}
 let Some(rows)=doc["inspection"]["events"].as_array()else{return None;};
 for (group,rows) in group_rows(rows,filter){
  let count=rows.len();
  p.surface(p.card,12).show(ui,|ui|{
   ui.set_min_width(ui.available_width());
   egui::CollapsingHeader::new(format!("{group}   ·   {count} 個事件")).id_salt(("sound_controls",&group)).default_open(group=="擊殺事件"||!filter.is_empty()).show(ui,|ui|{
    for row in rows{
     let id=string(&row["id"]);ui.push_id(&id,|ui|{
      ui.add_space(5.);ui.label(egui::RichText::new(event_title(row)).size(14.).strong()).on_hover_text(&id);
      if let Some(pools)=row["pools"].as_array(){for pool in pools{
       let label=pool_label(row,pool);
       if !label.is_empty(){ui.label(egui::RichText::new(label).size(12.).color(p.accent));}
       let Some(files)=pool["files"].as_array()else{continue;};
       if files.is_empty(){muted(ui,p,"未找到 MP3，請至音效資源指定資料夾。");}
       for file in files{
        let path=string(&file["path"]);let filename=std::path::Path::new(&path).file_name().and_then(|s|s.to_str()).unwrap_or(&path);
        let key=crate::volumes::file_key(root,std::path::Path::new(&path));let stored=key.as_ref().and_then(|k|volumes.files.get(&id)?.get(k)).copied().unwrap_or(100.);
        let channel=if row["channel"]=="exception"{crate::events::Channel::Exception}else{crate::events::Channel::Main};
        ui.push_id((&pool["id"].to_string(),&path),|ui|{
         egui::Frame::new().inner_margin(egui::Margin::symmetric(4,5)).show(ui,|ui|{
          ui.horizontal_wrapped(|ui|{
           let name_width=(ui.available_width()*0.32).clamp(125.,260.);
           ui.allocate_ui_with_layout(egui::vec2(name_width,22.),egui::Layout::left_to_right(egui::Align::Center),|ui|{ui.set_min_width(name_width);ui.add(egui::Label::new(egui::RichText::new(filename).size(13.)).truncate()).on_hover_text(&path);});
           let slider_id=egui::Id::new(("file.volume",&id,&pool["id"].to_string(),&path));
           let mut volume=ui.data_mut(|d|d.get_temp::<f64>(slider_id)).unwrap_or(stored);
           let active=editable&&key.is_some()&&file["exists"]==true;
           let resp=ui.push_id("file_gain",|ui|visible_slider(ui,p,&mut volume,100.,active,150.)).inner;
           let mut numeric=volume;let number=ui.add_enabled(active,egui::DragValue::new(&mut numeric).range(0.0..=100.0).fixed_decimals(0).suffix("%"));
           if number.changed(){if let Some(key)=key.as_ref(){action=Some(ControlAction::Volume{id:id.clone(),key:key.clone(),volume:numeric,live:false});}}
           if resp.changed()&&resp.dragged(){ui.data_mut(|d|d.insert_temp(slider_id,volume));if live_due(ui,slider_id){if let Some(key)=key.as_ref(){action=Some(ControlAction::Volume{id:id.clone(),key:key.clone(),volume,live:true});}}}
           if resp.drag_stopped()||(resp.changed()&&!resp.dragged()){
            ui.data_mut(|d|d.remove::<f64>(slider_id));
            if let Some(key)=key.as_ref(){action=Some(ControlAction::Volume{id:id.clone(),key:key.clone(),volume,live:false});}
           }
           let is_playing=key.as_deref().is_some_and(|k|playing==Some((id.as_str(),k)));
           for target in ["obs","windows"]{
            let stream_playing=key.as_ref().is_some_and(|k|snapshot[format!("preview_{target}")]["event"]==id&&snapshot[format!("preview_{target}")]["file"]==*k);
            let local=target=="windows"&&!ready;
            let label=if target=="obs"{if stream_playing{"停止 OBS"}else{"串流試聽"}}else if stream_playing||local&&is_playing{"停止音訊"}else{"音訊試聽"};
            if ui.add_enabled(active&&(ready||local),egui::Button::new(label).min_size(egui::vec2(82.,24.))).clicked(){
             if stream_playing{action=Some(ControlAction::StreamStop{target:target.into()});}
             else if local&&is_playing{action=Some(ControlAction::Stop);}
             else if let Some(key)=key.as_ref(){action=Some(if local{ControlAction::Preview{id:id.clone(),key:key.clone(),file:path.clone(),channel}}else{ControlAction::StreamPreview{id:id.clone(),key:key.clone(),target:target.into()}});}
            }
           }
          });
         });
        });
       }
      }}
     });
    }
   });
  });
  ui.add_space(6.);
 }
 action
}
fn v3_resources(ui:&mut egui::Ui,p:Palette,doc:&Value,filter:&str,editable:bool)->Option<(String,bool)>{
 let mut edit=None;
 muted(ui,p,"指定各事件音效池的資料夾，直接保存至原始 Events.jsonc。");
 let Some(rows)=doc["inspection"]["events"].as_array()else{return None;};
 for (group,rows) in group_rows(rows,filter){
  p.surface(p.card,12).show(ui,|ui|{
   egui::CollapsingHeader::new(group.clone()).id_salt(("sound_resources",&group)).default_open(true).show(ui,|ui|{
    for row in rows{
     let id=string(&row["id"]);
     ui.label(egui::RichText::new(event_title(row)).strong());
     if let Some(pools)=row["pools"].as_array(){for pool in pools{
      let pool_id=string(&pool["id"]);let label=pool_label(row,pool);
      ui.push_id((&id,&pool_id),|ui|{
       p.surface(p.field,8).show(ui,|ui|{
        ui.horizontal_wrapped(|ui|{if !label.is_empty(){ui.label(egui::RichText::new(&label).strong());}muted(ui,p,&pool_id);muted(ui,p,format!("{} 首 MP3",pool["files"].as_array().map_or(0,Vec::len)));});
        let folder=pool["directory"].as_str().map(str::to_owned).or_else(||pool["files"].as_array()?.first()?.get("path")?.as_str().and_then(|s|std::path::Path::new(s).parent()).map(|p|p.display().to_string()));
        ui.horizontal_wrapped(|ui|{
         ui.label(folder.as_deref().unwrap_or("未設定資料夾"));
         if ui.add_enabled(editable,egui::Button::new("選擇／變更資料夾")).clicked(){edit=Some((pool_id.clone(),false));}
         if ui.add_enabled(folder.as_ref().is_some_and(|d|std::path::Path::new(d).is_dir()),egui::Button::new("開啟")).clicked(){if let Some(dir)=&folder{let _=Command::new("explorer.exe").arg(dir).spawn();}}
         if ui.add_enabled(editable&&pool["folder_override"].is_string(),egui::Button::new("恢復原始")).clicked(){edit=Some((pool_id.clone(),true));}
        });
        if let Some(warnings)=pool["warnings"].as_array(){for w in warnings{muted(ui,p,string(w));}}
       });
      });
     }}
     ui.add_space(5.);
    }
   });
  });
  ui.add_space(6.);
 }
 edit
}

fn mixer_button(ui:&mut egui::Ui,enabled:bool,label:&str,width:f32,tip:&str)->egui::Response{
 // A compact fixed-size control, not a minimum-size pill whose text can expand a column.
 ui.add_enabled_ui(enabled,|ui|ui.add_sized([width,22.],egui::Button::new(egui::RichText::new(label).size(11.)).wrap_mode(egui::TextWrapMode::Truncate))).inner.on_hover_text(tip)
}
fn live_due(ui:&mut egui::Ui,id:egui::Id)->bool{
 let stamp=id.with("live_throttle");let now=Instant::now();
 ui.data_mut(|d|{if d.get_temp::<Instant>(stamp).is_none_or(|at|now.saturating_duration_since(at)>=Duration::from_millis(100)){d.insert_temp(stamp,now);true}else{false}})
}
fn visible_slider(ui:&mut egui::Ui,p:Palette,value:&mut f64,max:f64,enabled:bool,width:f32)->egui::Response{
 let (r,mut response)=ui.allocate_exact_size(egui::vec2(width.max(1.),18.),if enabled{egui::Sense::click_and_drag()}else{egui::Sense::hover()});
 let pad=(r.width()*0.2).min(7.);let x0=r.left()+pad;let x1=(r.right()-pad).max(x0+0.1);let y=r.center().y;
 if enabled&&(response.clicked()||response.dragged()){if let Some(pos)=response.interact_pointer_pos(){let next=(((pos.x-x0)/(x1-x0)).clamp(0.,1.) as f64*max).round();if (*value-next).abs()>f64::EPSILON{*value=next;response.mark_changed();}}}
 let x=x0+(x1-x0)*(*value/max.max(1.)).clamp(0.,1.) as f32;
 let pen=ui.painter();pen.line_segment([egui::pos2(x0,y),egui::pos2(x1,y)],egui::Stroke::new(3.0_f32,p.muted.gamma_multiply(0.55)));pen.line_segment([egui::pos2(x0,y),egui::pos2(x,y)],egui::Stroke::new(3.0_f32,if enabled{p.accent}else{p.muted}));pen.circle_filled(egui::pos2(x,y),4.5,p.text);
 response
}
