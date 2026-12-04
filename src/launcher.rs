//! Native Windows first-run launcher. The same EXE runs the isolated engine worker.
use eframe::egui;
use serde_json::{Value,json};
use std::{path::PathBuf,process::{Child,Command},time::Duration,io::Write};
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
 let app=Launcher{root,path,cfg,child:None,status:"請先選擇音效資料夾，再啟動引擎。".into()};
 eframe::run_native("LOL Sound Engine",eframe::NativeOptions{viewport:egui::ViewportBuilder::default().with_inner_size([780.,560.]).with_min_inner_size([590.,420.]),..Default::default()},Box::new(move|cc|{cc.egui_ctx.set_fonts(fonts);cc.egui_ctx.set_visuals(egui::Visuals::dark());Ok(Box::new(app))})).map_err(|e|e.to_string().into())
}
struct Launcher{root:PathBuf,path:PathBuf,cfg:Value,child:Option<Child>,status:String}
fn string(v:&Value)->String{v.as_str().unwrap_or("").to_owned()}
impl Launcher{
 fn port(&self)->u16{self.cfg["server"]["port"].as_u64().and_then(|n|u16::try_from(n).ok()).unwrap_or(18787)}
 fn stop(&mut self){
  if let Some(mut child)=self.child.take(){
   if child.try_wait().ok().flatten().is_none(){
    let addr=std::net::SocketAddr::from(([127,0,0,1],self.port()));
    if let Ok(mut s)=std::net::TcpStream::connect_timeout(&addr,Duration::from_millis(300)){let _=s.set_write_timeout(Some(Duration::from_millis(300)));let _=write!(s,"POST /api/shutdown HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",self.port());}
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
  if self.child.as_mut().is_some_and(|c|c.try_wait().ok().flatten().is_some()){self.child=None;self.status="引擎已停止或啟動失敗。".into();}
  ctx.request_repaint_after(Duration::from_millis(500));
  egui::CentralPanel::default().show(ctx,|ui|{
   ui.heading("LOL Sound Engine");ui.label("原生設定介面 · 開發預覽");ui.separator();
   egui::ScrollArea::vertical().show(ui,|ui|{
    let running=self.child.is_some();
    ui.add_enabled_ui(!running,|ui|{
     ui.heading("音效路徑");
     ui.horizontal(|ui|{let mut path=string(&self.cfg["paths"]["event_root"]);if ui.text_edit_singleline(&mut path).changed(){self.cfg["paths"]["event_root"]=json!(path);}if ui.button("選擇資料夾").on_hover_text("選擇總目錄；啟動時依事件定義建立中文資料夾").clicked(){if let Some(p)=rfd::FileDialog::new().pick_folder(){self.cfg["paths"]["event_root"]=json!(p);}}});
     ui.horizontal(|ui|{ui.label("game.cfg（選用）");if ui.button("選擇檔案").clicked(){if let Some(p)=rfd::FileDialog::new().pick_file(){self.cfg["paths"]["lol_game_cfg"]=json!(p);}}ui.label(string(&self.cfg["paths"]["lol_game_cfg"]));});
     ui.separator();ui.heading("遊戲事件來源");
     let mut mode=string(&self.cfg["source"]["mode"]);if mode.is_empty(){mode="official".into();}
     ui.radio_value(&mut mode,"official".into(),"LOL 官方 API（2999）");ui.radio_value(&mut mode,"custom".into(),"作者自訂 API Manager");self.cfg["source"]["mode"]=json!(mode);
     if mode=="custom"{
      if ui.button("選擇 API Manager .py / .pyw").on_hover_text("不執行或修改 Python；辨識 MANAGER_PORT 並連線").clicked(){if let Some(p)=rfd::FileDialog::new().add_filter("Python",&["py","pyw"]).pick_file(){self.cfg["source"]["manager_file"]=json!(p);}}
      ui.label(string(&self.cfg["source"]["manager_file"]));
      let mut fallback=self.cfg["source"]["fallback_official"].as_bool().unwrap_or(true);ui.checkbox(&mut fallback,"無法連線時回退官方 API");self.cfg["source"]["fallback_official"]=json!(fallback);
     }
     ui.separator();ui.heading("音訊輸出");
     let mut obs=self.cfg["output"]["obs"].as_bool().unwrap_or(false);let mut native=self.cfg["output"]["native"].as_bool().unwrap_or(true);
     ui.checkbox(&mut obs,"OBS Browser Source");ui.checkbox(&mut native,"Windows 原生音訊");self.cfg["output"]["obs"]=json!(obs);self.cfg["output"]["native"]=json!(native);
     let mut device=string(&self.cfg["output"]["device"]);egui::ComboBox::from_label("音訊輸出裝置").selected_text(if device.is_empty(){"Windows 預設"}else{device.as_str()}).show_ui(ui,|ui|{ui.selectable_value(&mut device,String::new(),"Windows 預設");for name in crate::native_audio::devices(){ui.selectable_value(&mut device,name.clone(),name);}});self.cfg["output"]["device"]=if device.is_empty(){Value::Null}else{json!(device)};
     let mut port=self.port();ui.horizontal(|ui|{ui.label("本機 Port");ui.add(egui::DragValue::new(&mut port).range(1024..=65535));});self.cfg["server"]["port"]=json!(port);
    });
    ui.separator();
    ui.horizontal(|ui|{
     if ui.add_enabled(!running,egui::Button::new("啟動引擎")).clicked(){self.status=match self.start(){Ok(())=>"引擎已啟動，請查看網頁狀態。".into(),Err(e)=>e.to_string()};}
     if ui.add_enabled(running,egui::Button::new("停止引擎")).clicked(){self.stop();self.status="引擎已停止".into();}
     if ui.add_enabled(running,egui::Button::new("開啟網頁管理面板")).clicked(){let _=Command::new("explorer.exe").arg(format!("http://127.0.0.1:{}/",self.port())).spawn();}
    });
    let url=format!("http://127.0.0.1:{}/player",self.port());ui.horizontal(|ui|{ui.label(&url);if ui.button("複製 OBS 網址").clicked(){ctx.copy_text(url);}});
    ui.label(&self.status);ui.small("預覽版：不修改既有 8787 服務。設定變更需停止並重新啟動引擎。");
   });
  });
 }
}
