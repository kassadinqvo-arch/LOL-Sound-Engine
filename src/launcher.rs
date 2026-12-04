//! Native Windows first-run launcher. The same EXE runs the isolated engine worker.
use eframe::egui;
use serde_json::{Value,json};
use std::{path::PathBuf,process::{Child,Command},time::Duration,io::Write,sync::mpsc};
use tray_icon::{TrayIcon,TrayIconBuilder,Icon,menu::{Menu,MenuItem,MenuEvent}};
#[derive(Clone,Copy)]enum TrayAction{Show,Web,Stop,Exit}
#[derive(Clone,Copy,PartialEq)]enum Page{Overview,Paths,Source,Output,Appearance,Advanced}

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
  Preset::Hextech=>{p.radius=6;p.bg=rgb(9,17,27);p.side=rgb(14,25,36);p.card=rgb(17,32,45);p.field=rgb(11,24,34);p.line=rgb(112,91,53);p.text=rgb(239,231,209);p.muted=rgb(164,177,184);p.accent=rgb(76,210,225);p.selected=rgb(25,58,68);p.light=false;}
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
  s.spacing.item_spacing=egui::vec2(12.,12.);s.spacing.button_padding=egui::vec2(16.,10.);s.spacing.interact_size=egui::vec2(42.,36.);s.spacing.slider_width=220.;s.spacing.text_edit_width=350.;s.spacing.indent=20.;
  s.text_styles.insert(egui::TextStyle::Body,egui::FontId::proportional(15.));s.text_styles.insert(egui::TextStyle::Button,egui::FontId::proportional(14.));s.text_styles.insert(egui::TextStyle::Small,egui::FontId::proportional(12.));s.text_styles.insert(egui::TextStyle::Heading,egui::FontId::proportional(25.));
  ctx.set_style(s);
 }
 fn surface(self,fill:egui::Color32,pad:i8)->egui::Frame{egui::Frame::new().fill(fill).stroke(egui::Stroke::new(1.,self.line)).corner_radius(egui::CornerRadius::same(self.radius)).inner_margin(egui::Margin::same(pad))}
}
fn muted(ui:&mut egui::Ui,p:Palette,text:impl Into<String>){ui.label(egui::RichText::new(text.into()).size(13.).color(p.muted));}
fn heading(ui:&mut egui::Ui,p:Palette,title:&str,description:&str){ui.label(egui::RichText::new(title).size(28.).strong().color(p.text));muted(ui,p,description);ui.add_space(7.);}
fn section(ui:&mut egui::Ui,p:Palette,title:&str,description:&str,body:impl FnOnce(&mut egui::Ui)){
 p.surface(p.card,18).show(ui,|ui|{ui.set_min_width(ui.available_width());ui.label(egui::RichText::new(title).size(17.).strong());if !description.is_empty(){muted(ui,p,description);}ui.add_space(4.);body(ui);});ui.add_space(3.);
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
  ui.add_enabled(enabled,egui::Button::new(egui::RichText::new(label).strong().color(ink)).min_size(egui::vec2(110.,40.)))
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
 let mut app=Launcher{root,path,cfg,light,preset,master:None,child:None,status:"請先選擇音效資料夾，再啟動引擎。".into(),client,page:Page::Overview,close_to_tray,exit_requested:false,tray:None,tray_rx:rx};
 eframe::run_native("LOL Sound Engine",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([1060.,720.]).with_min_inner_size([830.,570.]).with_icon(egui::IconData{rgba:crate::brand_icon::rgba(64),width:64,height:64}),..Default::default()},Box::new(move|cc|{cc.egui_ctx.set_fonts(fonts);Palette::new(light,preset).style(&cc.egui_ctx,light);match make_tray(cc.egui_ctx.clone(),tx){Ok(tray)=>app.tray=Some(tray),Err(e)=>app.status=format!("系統匣初始化失敗：{e}")};Ok(Box::new(app))})).map_err(|e|e.to_string().into())
}
fn make_tray(ctx:egui::Context,tx:mpsc::Sender<TrayAction>)->Result<TrayIcon,Box<dyn std::error::Error>>{
 let menu=Menu::new();let show=MenuItem::new("開啟主視窗",true,None);let web=MenuItem::new("開啟網頁管理面板",true,None);let stop=MenuItem::new("停止音效引擎",true,None);let exit=MenuItem::new("完全退出",true,None);
 menu.append(&show)?;menu.append(&web)?;menu.append(&stop)?;menu.append(&exit)?;
 let ids=[show.id().clone(),web.id().clone(),stop.id().clone(),exit.id().clone()];
 let icon=Icon::from_rgba(crate::brand_icon::rgba(32),32,32)?;
 let tray=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("LOL Sound Engine").with_icon(icon).build()?;
 MenuEvent::set_event_handler(Some(move |event:MenuEvent|{
  if let Some(i)=ids.iter().position(|id|id==&event.id){let _=tx.send([TrayAction::Show,TrayAction::Web,TrayAction::Stop,TrayAction::Exit][i]);ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));ctx.request_repaint();}
 }));
 Ok(tray)
}
struct Launcher{root:PathBuf,path:PathBuf,cfg:Value,light:bool,preset:Preset,master:Option<f64>,child:Option<Child>,status:String,client:reqwest::blocking::Client,page:Page,close_to_tray:bool,exit_requested:bool,tray:Option<TrayIcon>,tray_rx:mpsc::Receiver<TrayAction>}
fn string(v:&Value)->String{v.as_str().unwrap_or("").to_owned()}
impl Launcher{
 fn port(&self)->u16{self.cfg["server"]["port"].as_u64().and_then(|n|u16::try_from(n).ok()).unwrap_or(18787)}
 fn origin(&self)->String{format!("http://127.0.0.1:{}",self.port())}
 fn owns_engine(&self)->bool{let Some(child)=&self.child else{return false;};self.client.get(format!("{}/api/health",self.origin())).send().ok().and_then(|r|r.error_for_status().ok()).and_then(|r|r.json::<Value>().ok()).is_some_and(|v|v["engine"]=="lol-sound-engine"&&v["pid"].as_u64()==Some(child.id() as u64))}
 fn api(&self,path:&str,body:Option<&Value>)->Result<Value,String>{
  if !self.owns_engine(){return Err("引擎尚未就緒或不是此視窗啟動的程序".into());}
  let url=format!("{}{path}",self.origin());
  let response=match body{Some(v)=>self.client.post(url).header("Origin",self.origin()).json(v).send(),None=>self.client.get(url).send()}.map_err(|e|e.to_string())?;
  let ok=response.status().is_success();let v=response.json::<Value>().map_err(|e|e.to_string())?;
  if ok{Ok(v)}else{Err(v["error"].as_str().unwrap_or("操作失敗").into())}
 }
 fn sync_live(&mut self){
  if self.child.is_none(){return;}
  if let Ok(v)=self.api("/api/source",None){if v["source"].is_object(){self.cfg["source"]=v["source"].clone();}}
  if let Ok(v)=self.api("/api/output",None){self.cfg["output"]=json!({"obs":v["obs"],"native":v["native"],"device":v["device"]});}
 }
 fn open_web(&self){if self.child.is_some(){let _=Command::new("explorer.exe").arg(format!("{}/",self.origin())).spawn();}}
 fn save_ui(&mut self)->Result<(),String>{
  self.cfg["launcher"]["theme"]=json!(if self.light{"light"}else{"dark"});
  self.cfg["launcher"]["style"]=json!(self.preset.key());
  self.cfg["launcher"]["close_to_tray"]=json!(self.close_to_tray);
  crate::background::save_state(&self.cfg,&self.path).map_err(|e|e.to_string())
 }
 fn stop(&mut self){
  self.sync_live();self.master=None;
  let owned=self.owns_engine();
  if let Some(mut child)=self.child.take(){
   if child.try_wait().ok().flatten().is_none(){
    let addr=std::net::SocketAddr::from(([127,0,0,1],self.port()));
    if owned{if let Ok(mut s)=std::net::TcpStream::connect_timeout(&addr,Duration::from_millis(300)){let _=s.set_write_timeout(Some(Duration::from_millis(300)));let _=write!(s,"POST /api/shutdown HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",self.port());}}
    for _ in 0..10{if child.try_wait().ok().flatten().is_some(){return;}std::thread::sleep(Duration::from_millis(50));}
    let _=child.kill();let _=child.wait();
   }
  }
 }
 fn start(&mut self)->Result<(),Box<dyn std::error::Error>>{
  if self.child.is_some(){return Err("請先停止引擎".into());}
  let root=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if !root.is_absolute(){return Err("請選擇音效總目錄".into());}
  let port=self.port();if port<1024||port==8787||port==2999{return Err("請選擇其他預覽 Port".into());}
  let probe=std::net::TcpListener::bind(("127.0.0.1",port))?;drop(probe);
  let event_file=self.root.join("Events.jsonc");
  if !event_file.exists(){let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&event_file)?;f.write_all(include_str!("../Events.example.jsonc").as_bytes())?;}
  let catalog=crate::catalog::Catalog::load(&event_file)?;catalog.create_folders(&root)?;
  let bgm=root.join("背景音樂").join("整局");std::fs::create_dir_all(&bgm)?;
  self.cfg["paths"]["events_file"]=json!(event_file);
  self.cfg["paths"]["bgm_default"]=json!(bgm);
  for (k,n) in [("advantage_12","12分鐘順風"),("disadvantage_12","12分鐘逆風"),("advantage_22","22分鐘順風"),("disadvantage_22","22分鐘逆風"),("advantage_32","32分鐘順風"),("disadvantage_32","32分鐘逆風")]{let p=root.join("背景音樂").join(n);std::fs::create_dir_all(&p)?;self.cfg["paths"]["bgm_categories"][k]=json!(p);}
  std::fs::create_dir_all(self.root.join("Data"))?;
  let shuffle=self.root.join("Data").join("shuffle.json");self.cfg["paths"]["shuffle_state"]=json!(shuffle);
  self.cfg["paths"]["sound_player_html"]=json!(self.root.join("web").join("Sound_Player.html"));
  self.cfg["paths"]["sound_manager_html"]=json!(self.root.join("web").join("Sound_Manager.html"));
  if self.cfg["source"].is_null(){self.cfg["source"]=json!({"mode":"official","manager_file":null,"fallback_official":true,"riot_certificate":null});}
  self.cfg["launcher"]["theme"]=json!(if self.light{"light"}else{"dark"});
  self.cfg["launcher"]["style"]=json!(self.preset.key());
  self.cfg["launcher"]["close_to_tray"]=json!(self.close_to_tray);
  crate::background::save_state(&self.cfg,&self.path)?;
  // The persisted output state is authoritative; explicitly apply the user's launcher settings.
  crate::background::save_state(&self.cfg["output"],&crate::background::sibling_path(&shuffle,".output.json"))?;
  crate::background::save_state(&self.cfg["source"],&crate::background::sibling_path(&shuffle,".source.json"))?;
  self.child=Some(Command::new(std::env::current_exe()?).arg("--config").arg(&self.path).spawn()?);
  Ok(())
 }
}
impl Drop for Launcher{fn drop(&mut self){self.stop();}}
impl eframe::App for Launcher{
 fn update(&mut self,ctx:&egui::Context,_:&mut eframe::Frame){
  while let Ok(action)=self.tray_rx.try_recv(){match action{
   TrayAction::Show=>{ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Focus);},
   TrayAction::Web=>self.open_web(),TrayAction::Stop=>{self.stop();self.status="引擎已停止".into();},
   TrayAction::Exit=>{self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
  }}
  if ctx.input(|i|i.viewport().close_requested())&&!self.exit_requested&&self.close_to_tray&&self.tray.is_some(){ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));return;}
  if self.child.as_mut().is_some_and(|c|c.try_wait().ok().flatten().is_some()){self.child=None;self.master=None;self.status="引擎已停止或啟動失敗。".into();}
  ctx.request_repaint_after(Duration::from_millis(500));
  let p=Palette::new(self.light,self.preset);
  egui::SidePanel::left("navigation").exact_width(224.).resizable(false).frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin::same(17))).show(ctx,|ui|{
   brand(ui,p);ui.add_space(22.);muted(ui,p,"管理中心");
   for (page,tag,name) in [(Page::Overview,"01","總覽"),(Page::Paths,"02","音效資源"),(Page::Source,"03","事件來源"),(Page::Output,"04","音訊輸出"),(Page::Appearance,"05","外觀設定"),(Page::Advanced,"06","進階設定")]{
    let active=self.page==page;
    let button=egui::Button::new(egui::RichText::new(format!("{tag}   {name}")).size(15.).color(if active{p.accent}else{p.text})).fill(if active{p.selected}else{egui::Color32::TRANSPARENT}).stroke(egui::Stroke::NONE).min_size(egui::vec2(ui.available_width(),43.));
    if ui.add(button).clicked(){self.page=page;if matches!(page,Page::Source|Page::Output){self.sync_live();}}
   }
   ui.with_layout(egui::Layout::bottom_up(egui::Align::Min),|ui|{muted(ui,p,"v0.1.0  /  開發預覽");ui.separator();let running=self.child.is_some();ui.horizontal(|ui|{let (r,_)=ui.allocate_exact_size(egui::vec2(9.,9.),egui::Sense::hover());ui.painter().circle_filled(r.center(),4.,if running{rgb(57,190,139)}else{p.muted});ui.label(if running{"引擎程序已啟動"}else{"引擎未啟動"});});});
  });
  egui::TopBottomPanel::bottom("footer").frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin::symmetric(22,12))).show(ctx,|ui|{
   ui.horizontal_wrapped(|ui|{
    if primary(ui,p,"啟動引擎",self.child.is_none()).clicked(){self.status=match self.start(){Ok(())=>"引擎程序已啟動，請檢查連線。".into(),Err(e)=>e.to_string()};}
    if action(ui,p,"停止引擎",self.child.is_some(),ActionStyle::Danger).clicked(){self.stop();self.status="引擎已停止".into();}
    if action(ui,p,"開啟網頁管理面板",self.child.is_some(),ActionStyle::Secondary).clicked(){self.open_web();}
   });muted(ui,p,&self.status);
  });
  egui::CentralPanel::default().frame(egui::Frame::new().fill(p.bg).inner_margin(egui::Margin::same(25))).show(ctx,|ui|{
   backdrop(ui,p);
   egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
    let running=self.child.is_some();
    match self.page{
     Page::Overview=>{
      heading(ui,p,"總覽","管理遊戲事件、音效播放及本機服務。");
      section(ui,p,"音效引擎","Windows 原生音訊 · OBS Browser Source",|ui|{
       ui.horizontal(|ui|{ui.vertical(|ui|{ui.label(egui::RichText::new(if running{"引擎程序已啟動"}else{"尚未啟動"}).size(25.).strong().color(if running{p.accent}else{p.text}));muted(ui,p,if running{"使用下方檢查按鈕確認服務是否就緒。"}else{"先設定音效總目錄，再啟動引擎。"});});});
       let (rect,_)=ui.allocate_exact_size(egui::vec2(ui.available_width(),31.),egui::Sense::hover());
       for i in 0..46{let x=rect.left()+rect.width()*(i as f32+0.5)/46.;let h=5.+((i as f32*1.7).sin()*(i as f32*0.23).cos()).abs()*23.;ui.painter().line_segment([egui::pos2(x,rect.center().y-h/2.),egui::pos2(x,rect.center().y+h/2.)],egui::Stroke::new(2.5,if running{p.accent}else{p.line}));}
       if ui.add_enabled(running,egui::Button::new("檢查引擎連線")).clicked(){self.status=if self.owns_engine(){"引擎已就緒".into()}else{"引擎尚未就緒".into()};}
      });
      ui.columns(2,|cols|{
       section(&mut cols[0],p,"事件來源","目前設定",|ui|{ui.label(egui::RichText::new(if self.cfg["source"]["mode"]=="custom"{"作者自訂 API"}else{"LOL 官方 API"}).size(19.).strong());if ui.button("調整來源").clicked(){self.page=Page::Source;self.sync_live();}});
       section(&mut cols[1],p,"音訊輸出","目前設定",|ui|{let obs=self.cfg["output"]["obs"].as_bool().unwrap_or(false);let native=self.cfg["output"]["native"].as_bool().unwrap_or(true);ui.label(egui::RichText::new(match (obs,native){(true,true)=>"OBS + 原生",(true,false)=>"OBS",(false,true)=>"Windows 原生",_=>"已停用"}).size(19.).strong());if ui.button("調整輸出").clicked(){self.page=Page::Output;self.sync_live();}});
      });
      section(ui,p,"總音量","由中央音效引擎統一套用，與網頁共用。",|ui|{
       if ui.add_enabled(running,egui::Button::new("讀取目前音量")).clicked(){match self.api("/api/volumes",None){Ok(v)=>self.master=v["master"].as_f64(),Err(e)=>self.status=e}}
       if let Some(mut volume)=self.master{let res=ui.add_enabled(running,egui::Slider::new(&mut volume,0.0..=100.0).step_by(1.).suffix("%"));if res.changed(){self.master=Some(volume);}if ui.add_enabled(running,egui::Button::new("套用音量")).clicked(){self.status=match self.api("/api/volumes",Some(&json!({"scope":"master","volume":volume}))){Ok(_)=>"音量已套用並保存".into(),Err(e)=>e};}}
      });
      section(ui,p,"OBS 播放網址","本機限定，無需 OBS WebSocket 密碼。",|ui|{let url=format!("{}/player",self.origin());ui.horizontal_wrapped(|ui|{ui.label(egui::RichText::new(&url).monospace().color(p.accent));if action(ui,p,"複製網址",true,ActionStyle::Ghost).clicked(){ctx.copy_text(url);self.status="已複製 OBS 網址".into();}});});
     },
     Page::Paths=>{
      heading(ui,p,"音效資源","選擇總目錄，讓引擎管理事件與背景音樂資料夾。");
      section(ui,p,"音效總目錄","啟動引擎時自動建立中文事件及背景音樂分類。",|ui|{
       ui.add_enabled_ui(!running,|ui|{let mut path=string(&self.cfg["paths"]["event_root"]);if ui.add(egui::TextEdit::singleline(&mut path).hint_text("選擇音效資料夾").desired_width(ui.available_width())).changed(){self.cfg["paths"]["event_root"]=json!(path);}if primary(ui,p,"選擇資料夾",true).clicked(){if let Some(p)=rfd::FileDialog::new().pick_folder(){self.cfg["paths"]["event_root"]=json!(p);}}});
       if running{muted(ui,p,"修改總目錄前請停止引擎。");}
       if ui.button("開啟音效總目錄").clicked(){let path=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if path.is_dir(){let _=Command::new("explorer.exe").arg(path).spawn();}}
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
       if running{if primary(ui,p,"即時套用輸出",true).clicked(){self.status=match self.api("/api/output",Some(&self.cfg["output"])){Ok(_)=>"輸出已套用".into(),Err(e)=>e};}if ui.button("重新讀取引擎設定").clicked(){self.sync_live();}}
      });
     },
     Page::Appearance=>{
      heading(ui,p,"外觀設定","選擇適合自己的介面風格。");
      section(ui,p,"主題","EXE 主題會保存於本機 Settings.jsonc。",|ui|{
       let before=self.light;ui.horizontal(|ui|{ui.selectable_value(&mut self.light,false,"深色主題");ui.selectable_value(&mut self.light,true,"淺色主題");});
       if before!=self.light{Palette::new(self.light,self.preset).style(ctx,self.light);}
       if let Some(next)=style_preview(ui,self.light,self.preset){self.preset=next;Palette::new(self.light,self.preset).style(ctx,self.light);}
       if self.preset==Preset::Hextech{muted(ui,p,"海克斯使用固定深色配色；其他風格可切換深淺。");}
       if primary(ui,p,"保存外觀",true).clicked(){if running{self.sync_live();}self.status=match self.save_ui(){Ok(())=>"外觀已保存".into(),Err(e)=>e};}
      });
      section(ui,p,"背景","Glass 使用應用程式內半透明卡片與漸層背景。自訂圖片、影片仍待開發。",|ui|{muted(ui,p,"原生 Glass 不是 Windows Acrylic 桌面模糊；不影響音效引擎。");});
     },
     Page::Advanced=>{
      heading(ui,p,"進階設定","管理本機服務、視窗行為及設定保存。");
      section(ui,p,"本機服務","預覽版保留 18787，避免干擾原本的 8787。",|ui|{
       ui.add_enabled_ui(!running,|ui|{let mut port=self.port();ui.horizontal(|ui|{ui.label("本機 Port");ui.add(egui::DragValue::new(&mut port).range(1024..=65535));});self.cfg["server"]["port"]=json!(port);});if running{muted(ui,p,"修改 Port 前請停止引擎。");}
      });
      section(ui,p,"視窗行為","引擎可在系統匣背景運行。",|ui|{if self.tray.is_some(){toggle(ui,p,&mut self.close_to_tray,"關閉視窗時縮至系統匣");if ui.button("縮至系統匣").clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));}}else{muted(ui,p,"系統匣不可用，關閉視窗會停止引擎。");}if primary(ui,p,"保存介面與設定",true).clicked(){if running{self.sync_live();}self.status=match self.save_ui(){Ok(())=>"已保存".into(),Err(e)=>e};}if action(ui,p,"完全退出",true,ActionStyle::Danger).clicked(){self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);}});
     }
    }
   });
  });
 }
}
