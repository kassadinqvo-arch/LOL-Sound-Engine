//! Native Windows first-run launcher. The same EXE runs the isolated engine worker.
use eframe::egui;
use serde_json::{Value,json};
use std::{path::PathBuf,process::{Child,Command},time::Duration,io::Write,sync::mpsc};
use tray_icon::{TrayIcon,TrayIconBuilder,Icon,menu::{Menu,MenuItem,MenuEvent}};
#[derive(Clone,Copy)]enum TrayAction{Show,Web,Stop,Exit}
#[derive(Clone,Copy,PartialEq)]enum Page{Overview,Paths,Source,Output,Advanced}

pub fn run()->Result<(),Box<dyn std::error::Error>>{
 let root=std::env::current_exe()?.parent().ok_or("missing executable directory")?.to_path_buf();
 let path=root.join("Settings.jsonc");
 let mut cfg=std::fs::read_to_string(&path).ok().and_then(|s|crate::catalog::parse_jsonc(&s).ok()).unwrap_or_else(||serde_json::from_str(include_str!("../config.example.json")).expect("embedded config"));
 if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&root.join("Data").join("shuffle.json"),".output.json")){if let Ok(v)=serde_json::from_str::<crate::OutputSettings>(&raw){cfg["output"]=json!(v);}}
 if let Ok(raw)=std::fs::read_to_string(crate::background::sibling_path(&root.join("Data").join("shuffle.json"),".source.json")){if let Ok(v)=serde_json::from_str::<crate::game_source::SourceConfig>(&raw){cfg["source"]=json!(v);}}
 let mut fonts=egui::FontDefinitions::default();
 for file in ["C:/Windows/Fonts/msyh.ttc","C:/Windows/Fonts/mingliu.ttc","C:/Windows/Fonts/simhei.ttf"]{
  if let Ok(bytes)=std::fs::read(file){fonts.font_data.insert("cjk".into(),egui::FontData::from_owned(bytes).into());fonts.families.entry(egui::FontFamily::Proportional).or_default().push("cjk".into());fonts.families.entry(egui::FontFamily::Monospace).or_default().push("cjk".into());break;}
 }
 let close_to_tray=cfg["launcher"]["close_to_tray"].as_bool().unwrap_or(true);
 let client=reqwest::blocking::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(700)).build()?;
 let (tx,rx)=mpsc::channel();
 let mut app=Launcher{root,path,cfg,child:None,status:"請先選擇音效資料夾，再啟動引擎。".into(),client,page:Page::Overview,close_to_tray,exit_requested:false,tray:None,tray_rx:rx};
 eframe::run_native("LOL Sound Engine",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([780.,560.]).with_min_inner_size([590.,420.]),..Default::default()},Box::new(move|cc|{cc.egui_ctx.set_fonts(fonts);cc.egui_ctx.set_visuals(egui::Visuals::dark());match make_tray(cc.egui_ctx.clone(),tx){Ok(tray)=>app.tray=Some(tray),Err(e)=>app.status=format!("系統匣初始化失敗：{e}")};Ok(Box::new(app))})).map_err(|e|e.to_string().into())
}
fn make_tray(ctx:egui::Context,tx:mpsc::Sender<TrayAction>)->Result<TrayIcon,Box<dyn std::error::Error>>{
 let menu=Menu::new();let show=MenuItem::new("開啟主視窗",true,None);let web=MenuItem::new("開啟網頁管理面板",true,None);let stop=MenuItem::new("停止音效引擎",true,None);let exit=MenuItem::new("完全退出",true,None);
 menu.append(&show)?;menu.append(&web)?;menu.append(&stop)?;menu.append(&exit)?;
 let ids=[show.id().clone(),web.id().clone(),stop.id().clone(),exit.id().clone()];
 let mut rgba=vec![0u8;32*32*4];for y in 0..32{for x in 0..32{let i=(y*32+x)*4;let inside=(x as i32-15).pow(2)+(y as i32-15).pow(2)<225;if inside{rgba[i..i+4].copy_from_slice(&[25,43,72,255]);let bar=match x{6..=9=>5,12..=15=>10,18..=21=>8,24..=25=>4,_=>0};if bar>0&&(y as i32-15).abs()<=bar{rgba[i..i+4].copy_from_slice(&[147,197,253,255]);}}}}
 let icon=Icon::from_rgba(rgba,32,32)?;
 let tray=TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip("LOL Sound Engine").with_icon(icon).build()?;
 MenuEvent::set_event_handler(Some(move |event:MenuEvent|{
  if let Some(i)=ids.iter().position(|id|id==&event.id){let _=tx.send([TrayAction::Show,TrayAction::Web,TrayAction::Stop,TrayAction::Exit][i]);ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));ctx.request_repaint();}
 }));
 Ok(tray)
}
struct Launcher{root:PathBuf,path:PathBuf,cfg:Value,child:Option<Child>,status:String,client:reqwest::blocking::Client,page:Page,close_to_tray:bool,exit_requested:bool,tray:Option<TrayIcon>,tray_rx:mpsc::Receiver<TrayAction>}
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
  self.cfg["launcher"]["close_to_tray"]=json!(self.close_to_tray);
  crate::background::save_state(&self.cfg,&self.path).map_err(|e|e.to_string())
 }
 fn stop(&mut self){
  self.sync_live();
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
   TrayAction::Web=>self.open_web(),
   TrayAction::Stop=>{self.stop();self.status="引擎已停止".into();},
   TrayAction::Exit=>{self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
  }}
  if ctx.input(|i|i.viewport().close_requested())&&!self.exit_requested&&self.close_to_tray&&self.tray.is_some(){
   ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));return;
  }
  if self.child.as_mut().is_some_and(|c|c.try_wait().ok().flatten().is_some()){self.child=None;self.status="引擎已停止或啟動失敗。".into();}
  ctx.request_repaint_after(Duration::from_millis(500));
  egui::TopBottomPanel::top("header").show(ctx,|ui|{
   ui.heading("LOL Sound Engine");ui.label("原生設定介面 · 開發預覽");
   ui.horizontal_wrapped(|ui|{
    for (page,name) in [(Page::Overview,"總覽"),(Page::Paths,"音效路徑"),(Page::Source,"遊戲事件來源"),(Page::Output,"音訊輸出"),(Page::Advanced,"進階設定")]{
     if ui.selectable_label(self.page==page,name).clicked(){self.page=page;if matches!(page,Page::Source|Page::Output){self.sync_live();}}
    }
   });
  });
  egui::TopBottomPanel::bottom("footer").show(ctx,|ui|{
   ui.horizontal_wrapped(|ui|{
    if ui.add_enabled(self.child.is_none(),egui::Button::new("啟動引擎")).clicked(){self.status=match self.start(){Ok(())=>"引擎已啟動，請查看網頁狀態。".into(),Err(e)=>e.to_string()};}
    if ui.add_enabled(self.child.is_some(),egui::Button::new("停止引擎")).clicked(){self.stop();self.status="引擎已停止".into();}
    if ui.add_enabled(self.child.is_some(),egui::Button::new("開啟網頁管理面板")).clicked(){self.open_web();}
   });
   ui.label(&self.status);
  });
  egui::CentralPanel::default().show(ctx,|ui|{
   egui::ScrollArea::vertical().show(ui,|ui|{
    let running=self.child.is_some();
    match self.page{
     Page::Overview=>{
      ui.heading("引擎總覽");ui.label(if running{"引擎程序正在運行"}else{"引擎尚未啟動"});
      ui.label(format!("本機服務：{}",self.origin()));
      let url=format!("{}/player",self.origin());ui.horizontal(|ui|{ui.label(&url);if ui.button("複製 OBS 網址").clicked(){ctx.copy_text(url);}});
      if ui.add_enabled(running,egui::Button::new("檢查引擎連線")).clicked(){self.status=if self.owns_engine(){"引擎已就緒".into()}else{"引擎尚未就緒".into()};}
      ui.small("預覽版不修改既有 8787 服務。");
     },
     Page::Paths=>{
      ui.heading("音效路徑");
      ui.add_enabled_ui(!running,|ui|{
       ui.horizontal(|ui|{let mut path=string(&self.cfg["paths"]["event_root"]);if ui.text_edit_singleline(&mut path).changed(){self.cfg["paths"]["event_root"]=json!(path);}if ui.button("選擇資料夾").on_hover_text("選擇總目錄；啟動時依事件定義建立中文資料夾").clicked(){if let Some(p)=rfd::FileDialog::new().pick_folder(){self.cfg["paths"]["event_root"]=json!(p);}}});
       ui.horizontal_wrapped(|ui|{ui.label("game.cfg（選用）");if ui.button("選擇檔案").clicked(){if let Some(p)=rfd::FileDialog::new().pick_file(){self.cfg["paths"]["lol_game_cfg"]=json!(p);}}ui.label(string(&self.cfg["paths"]["lol_game_cfg"]));});
      });
      if running{ui.small("修改總目錄前請停止引擎。");}
      if ui.button("開啟音效總目錄").clicked(){let path=PathBuf::from(string(&self.cfg["paths"]["event_root"]));if path.is_dir(){let _=Command::new("explorer.exe").arg(path).spawn();}}
     },
     Page::Source=>{
      ui.heading("遊戲事件來源");
      let mut mode=string(&self.cfg["source"]["mode"]);if mode.is_empty(){mode="official".into();}
      ui.radio_value(&mut mode,"official".into(),"LOL 官方 API（2999）");ui.radio_value(&mut mode,"custom".into(),"作者自訂 API Manager");self.cfg["source"]["mode"]=json!(mode);
      if mode=="custom"{
       if ui.add_enabled(!running,egui::Button::new("選擇 API Manager .py / .pyw")).on_hover_text("不執行或修改 Python；辨識 MANAGER_PORT 並連線").clicked(){if let Some(p)=rfd::FileDialog::new().add_filter("Python",&["py","pyw"]).pick_file(){self.cfg["source"]["manager_file"]=json!(p);}}
       ui.label(string(&self.cfg["source"]["manager_file"]));
      }
      let mut fallback=self.cfg["source"]["fallback_official"].as_bool().unwrap_or(true);ui.checkbox(&mut fallback,"無法連線時回退官方 API");self.cfg["source"]["fallback_official"]=json!(fallback);
      if running{if ui.button("即時套用來源").clicked(){let body=json!({"mode":mode,"fallback_official":fallback});self.status=match self.api("/api/source",Some(&body)){Ok(_)=>"來源已套用".into(),Err(e)=>e};}if ui.button("重新讀取引擎設定").clicked(){self.sync_live();}}
     },
     Page::Output=>{
      ui.heading("音訊輸出");
      let mut obs=self.cfg["output"]["obs"].as_bool().unwrap_or(false);let mut native=self.cfg["output"]["native"].as_bool().unwrap_or(true);
      ui.checkbox(&mut obs,"OBS Browser Source");ui.checkbox(&mut native,"Windows 原生音訊");self.cfg["output"]["obs"]=json!(obs);self.cfg["output"]["native"]=json!(native);
      let mut device=string(&self.cfg["output"]["device"]);egui::ComboBox::from_label("音訊輸出裝置").selected_text(if device.is_empty(){"Windows 預設"}else{device.as_str()}).show_ui(ui,|ui|{ui.selectable_value(&mut device,String::new(),"Windows 預設");for name in crate::native_audio::devices(){ui.selectable_value(&mut device,name.clone(),name);}});self.cfg["output"]["device"]=if device.is_empty(){Value::Null}else{json!(device)};
      if obs&&native{ui.small("雙輸出可能造成重複聽到音效。");}
      if running{if ui.button("即時套用輸出").clicked(){self.status=match self.api("/api/output",Some(&self.cfg["output"])){Ok(_)=>"輸出已套用".into(),Err(e)=>e};}if ui.button("重新讀取引擎設定").clicked(){self.sync_live();}}
     },
     Page::Advanced=>{
      ui.heading("進階設定");
      ui.add_enabled_ui(!running,|ui|{let mut port=self.port();ui.horizontal(|ui|{ui.label("本機 Port");ui.add(egui::DragValue::new(&mut port).range(1024..=65535));});self.cfg["server"]["port"]=json!(port);});
      if self.tray.is_some(){ui.checkbox(&mut self.close_to_tray,"關閉視窗時縮至系統匣");}else{ui.label("系統匣不可用，關閉視窗會停止引擎。");}
      if ui.button("保存介面與設定").clicked(){if running{self.sync_live();}self.status=match self.save_ui(){Ok(())=>"已保存".into(),Err(e)=>e};}
      if self.tray.is_some()&&ui.button("縮至系統匣").clicked(){ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));}
      if ui.button("完全退出").clicked(){self.exit_requested=true;self.stop();ctx.send_viewport_cmd(egui::ViewportCommand::Close);}
      ui.small("Port 與音效總目錄變更仍需重新啟動。");
     }
    }
   });
  });
 }
}
