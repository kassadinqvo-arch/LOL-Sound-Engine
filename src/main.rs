#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod background;
mod events;
mod profiles;
mod lifecycle;
mod catalog;
mod event_store;
mod official_preset;
mod decisions;
mod rule_inspect;
mod expressions;
mod v3_rules;
mod v3_context;
mod v3_audio;
mod v3_runtime;
mod engine_diagnostics;
mod game_source;
mod rules;
mod volumes;
mod resources;
mod delayed;
mod bgm_policy;
mod jsonc_edit;
mod path_migration;
mod appearance;
use volumes::{Volumes,Edit as VolumeEdit};
#[cfg(windows)] mod native_audio;
#[cfg(windows)] mod launcher;
#[cfg(windows)] mod brand_icon;
#[cfg(windows)] mod native_appearance;
#[cfg(windows)] mod native_video;
#[cfg(windows)] mod settings_backup;
use std::sync::atomic::{AtomicBool,AtomicU16,Ordering};
use event_store::{Store,SaveError};
use catalog::Catalog;
use std::collections::HashMap;
use background::ShuffleBag;
use profiles::Profiles;
use lifecycle::Journal;
use events::{Channel, DeckView, Envelope, Mixer, Sound};
use std::collections::BTreeMap;

use axum::{body::Body, extract::{ws::{Message, WebSocket, WebSocketUpgrade}, Path as RoutePath, Query, OriginalUri, Request, State}, http::{HeaderMap, StatusCode}, middleware::{self, Next}, response::{Html, IntoResponse, Response}, routing::get, Json, Router};
use background::{background_gain, music_volume, scan_mp3, session_action, ApiStatus, SessionAction, Category, CategoryHistory, VolumeScale};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};
use tokio::sync::{watch, Mutex};
use tower::ServiceExt;
use tower_http::services::ServeFile;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    paths: Paths,
    server: Server,
    background: Background,
    #[serde(default)]
    event_sounds: BTreeMap<String, Sound>,
    #[serde(default)]
    source: Option<game_source::SourceConfig>,
    #[serde(default)] output: OutputSettings,
    #[serde(default,rename="launcher")] _launcher: Value,
}
#[derive(Clone,Deserialize,Serialize)]
#[serde(default,deny_unknown_fields)]
struct OutputSettings{obs:bool,native:bool,device:Option<String>}
impl Default for OutputSettings{fn default()->Self{Self{obs:true,native:false,device:None}}}
#[derive(Deserialize)]
struct Paths {
    sound_player_html: PathBuf,
    sound_manager_html: PathBuf,
    bgm_default: PathBuf,
    #[serde(default)]
    bgm_categories: CategoryPaths,
    lol_game_cfg: PathBuf,
    shuffle_state: PathBuf,
    #[serde(default)]
    event_root: Option<PathBuf>,
    #[serde(default)]
    handoff_profiles: Option<PathBuf>,
    #[serde(default)]
    events_file: Option<PathBuf>,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CategoryPaths {
    advantage_12: Option<PathBuf>,
    disadvantage_12: Option<PathBuf>,
    advantage_22: Option<PathBuf>,
    disadvantage_22: Option<PathBuf>,
    advantage_32: Option<PathBuf>,
    disadvantage_32: Option<PathBuf>,
}
impl CategoryPaths {
    fn path(&self,category:Category)->Option<&Path>{match category{Category::FullGame=>None,Category::Ahead12=>self.advantage_12.as_deref(),Category::Behind12=>self.disadvantage_12.as_deref(),Category::Ahead22=>self.advantage_22.as_deref(),Category::Behind22=>self.disadvantage_22.as_deref(),Category::Ahead32=>self.advantage_32.as_deref(),Category::Behind32=>self.disadvantage_32.as_deref()}}
    fn resolve(&mut self, root: &Path) -> Result<(), &'static str> {
        for p in [&mut self.advantage_12, &mut self.disadvantage_12, &mut self.advantage_22, &mut self.disadvantage_22, &mut self.advantage_32, &mut self.disadvantage_32].into_iter().flatten() {
            if p.as_os_str().is_empty() { return Err("empty category path"); }
            if p.is_relative() { *p = root.join(&*p); }
        }
        Ok(())
    }
}
#[derive(Deserialize)]
struct Server { port: u16, api_manager_port: u16, #[serde(default)] vima_final_cross_port:Option<u16> }
#[derive(Deserialize)]
struct Background { volume_scale: VolumeScale, fade_in_ms: u64, fade_out_ms: u64, duck_in_ms: u64, duck_out_ms: u64 }
impl Config {
    fn load(path: &Path) -> Result<Self, Box<dyn std::error::Error>> {
        let mut c: Self = serde_json::from_value(catalog::parse_jsonc(&std::fs::read_to_string(path)?)?)?;
        let root = path.parent().ok_or("missing config parent")?;
        for p in [&mut c.paths.sound_player_html,&mut c.paths.sound_manager_html,&mut c.paths.bgm_default,&mut c.paths.lol_game_cfg,&mut c.paths.shuffle_state] {
            if p.as_os_str().is_empty() { return Err("empty path".into()); }
            if p.is_relative() { *p = root.join(&*p); }
        }
        c.paths.bgm_categories.resolve(root)?;
        if let Some(p)=&mut c.paths.event_root {
            if p.as_os_str().is_empty() {return Err("empty event root".into());}
            if p.is_relative(){*p=root.join(&*p);}
        }
        if let Some(p)=&mut c.paths.handoff_profiles {if p.is_relative(){*p=root.join(&*p);}}
        if let Some(p)=&mut c.paths.events_file {if p.as_os_str().is_empty(){return Err("empty events_file".into());}if p.is_relative(){*p=root.join(&*p);}if c.paths.event_root.is_none(){return Err("event_root required for events_file".into());}}
        if !c.event_sounds.is_empty() && c.paths.event_root.is_none(){return Err("event_root required for event_sounds".into());}
        for (name,sound) in &c.event_sounds {
            if name.trim()!=name || name.is_empty() || name.len()>128 || !sound.volume.is_finite() || !(0.0..=1.0).contains(&sound.volume) || sound.file.as_os_str().is_empty() || !sound.file.extension().and_then(|x|x.to_str()).is_some_and(|x|x.eq_ignore_ascii_case("mp3")) {return Err("invalid event sound".into());}
        }
        if let Some(s)=&mut c.source {for p in [&mut s.manager_file,&mut s.riot_certificate].into_iter().flatten(){if p.is_relative(){*p=root.join(&*p);}}if let Some(port)=s.manager_file.as_deref().and_then(game_source::discover_port){c.server.api_manager_port=port;}}
        // This is a preview, not the legacy replacement. Never bind its production port.
        if c.server.port == 8787 || c.server.port == 0 || c.server.port == c.server.api_manager_port {
            return Err("preview port must differ from legacy and API ports".into());
        }
        if [c.background.fade_in_ms,c.background.fade_out_ms,c.background.duck_in_ms,c.background.duck_out_ms].iter().any(|n| *n > 30000) {
            return Err("fade durations must be 0..30000 ms".into());
        }
        Ok(c)
    }
}

#[derive(Clone, Serialize)]
struct Snapshot {
    epoch: String,
    session: Option<String>,
    track_id: Option<String>,
    track_name: Option<String>,
    category:Category,
    desired_category:Category,
    game_time:Option<f64>,
    kill_difference:Option<i64>,
    base: Option<f64>,
    gain: f64,
    active: bool,
    fade_ms: u64,
    api_connected: bool,
    event_decks: Vec<DeckView>,
    playback_positions:BTreeMap<String,u64>,
    background_position_ms:u64,
    background_duration_ms:u64,
    background_paused:bool,
    background_seek:Option<(u64,u64)>,
    playback_durations:BTreeMap<String,u64>,
    preview_obs:Option<PreviewView>,preview_windows:Option<PreviewView>,
    native_clock:bool,
    source: Option<String>,
}
#[derive(Clone,Serialize)]
struct PreviewView{id:String,event:String,file:String,name:String,gain:f64,channel:Channel,position_ms:u64,duration_ms:u64,paused:bool,seek:Option<(u64,u64)>}
#[derive(Clone)]
struct PreviewItem{view:PreviewView,path:PathBuf,channel:Channel}
struct Runtime {
    snap: Snapshot,
    bag: CategoryHistory,
    bgm_policy:bgm_policy::Policy,
    last_config: Option<String>,
    next_retry: Instant,
    mixer: Mixer,
    journal: Journal,
    pending_cross: Option<PendingCross>,
    pool_state:PoolState,
    volumes:Volumes,
    delayed:delayed::Delayed,
    last_sync:Instant,
    preview_obs:Option<PreviewItem>,preview_windows:Option<PreviewItem>,
}
struct PendingCross{name:String,file:PathBuf,volume:f64,at:Instant,fade:u64,envelope:Option<Envelope>,late_rule:Option<Option<events::Rule>>}
#[derive(Clone,Default,Serialize,Deserialize)]
struct PoolState{bags:HashMap<String,ShuffleBag>,cursors:HashMap<String,usize>}
impl PoolState{fn load(p:&Path)->Self{[p.to_path_buf(),background::sibling_path(p,".bak")].iter().find_map(|p|std::fs::read_to_string(p).ok().and_then(|s|serde_json::from_str(&s).ok())).unwrap_or_default()}}
struct App {
    config: Config,
    live_port:AtomicU16,port_path:PathBuf,port_lock:Mutex<()>,listener_tx:tokio::sync::mpsc::UnboundedSender<tokio::net::TcpListener>,
    pool_state_path:PathBuf,
    volume_path:PathBuf,
    appearance_lock:Mutex<()>,
    bgm_policy_path:PathBuf,
    resources:Arc<std::sync::Mutex<resources::Resources>>,
    runtime: Mutex<Runtime>,
    updates: watch::Sender<Snapshot>,
    player: Mutex<()>,
    shutdown: watch::Sender<bool>,
    event_store: Mutex<Option<Store>>,
    manual_v3:bool,
    v3_live:bool,
    v3:Mutex<v3_runtime::Engine>,
    obs_on:AtomicBool,native_on:AtomicBool,native_ready:AtomicBool,output_path:PathBuf,output_lock:Mutex<()>,
    native_device:std::sync::Mutex<Option<String>>,native_status:std::sync::Mutex<String>,
    source_config:Mutex<Option<game_source::SourceConfig>>,source_path:PathBuf,
    rules:Mutex<rules::Rules>,rule_dispatch:Mutex<()>,
}
impl App {
    fn port(&self)->u16{self.live_port.load(Ordering::Acquire)}
    fn sync_events(&self,rt:&mut Runtime){
        let was_busy=!rt.snap.event_decks.is_empty();
        let busy=rt.mixer.busy();
        let mut next=rt.mixer.views();
        for d in &mut next{let key=self.config.paths.event_root.as_ref().zip(rt.mixer.file(&d.id)).and_then(|(root,file)|volumes::file_key(root,&file));d.gain*=rt.volumes.gain(d.channel,&d.name,key.as_deref());}
        for d in &rt.snap.event_decks {
            if let Some(n)=next.iter().find(|n|n.id==d.id){if n.retiring&&n.gain==0.0&&d.gain!=0.0{rt.journal.emit("FADING",n,Some("PREEMPTED_SAFE_HANDOFF"),None);}}
            else {rt.journal.emit("INTERRUPTED",d,Some("REPLACED_OR_STOPPED"),next.iter().find(|n|n.channel==d.channel&&!n.retiring).map(|n|n.name.as_str()));}
        }
        rt.snap.playback_positions.retain(|id,_|next.iter().any(|d|d.id==*id));rt.snap.playback_durations.retain(|id,_|next.iter().any(|d|d.id==*id));
        rt.snap.event_decks=next;
        if rt.snap.active && was_busy!=busy {
            rt.snap.gain=background_gain(rt.snap.base.unwrap_or(0.0),busy,false,false)*rt.volumes.bg();
            rt.snap.fade_ms=if busy{self.config.background.duck_in_ms}else{self.config.background.duck_out_ms};
        }
    }
    fn refresh_volume(&self,rt:&mut Runtime){self.sync_events(rt);self.sync_previews(rt);for d in &mut rt.snap.event_decks{if d.gain>0.0||!d.retiring{d.fade_ms=100;}}rt.snap.gain=if rt.snap.active{background_gain(rt.snap.base.unwrap_or(0.0),rt.mixer.busy(),false,false)*rt.volumes.bg()}else{0.0};rt.snap.fade_ms=100;self.publish(rt);}
    fn sync_previews(&self,rt:&mut Runtime){for item in [&mut rt.preview_obs,&mut rt.preview_windows].into_iter().flatten(){item.view.gain=rt.volumes.gain(item.channel,&item.view.event,Some(&item.view.file));}rt.snap.preview_obs=rt.preview_obs.as_ref().map(|p|p.view.clone());rt.snap.preview_windows=rt.preview_windows.as_ref().map(|p|p.view.clone());}
    fn publish(&self, rt: &Runtime) { self.updates.send_replace(rt.snap.clone()); }
    fn bgm_path(&self,category:Category)->&Path{self.config.paths.bgm_categories.path(category).unwrap_or(&self.config.paths.bgm_default)}
    fn select(&self, rt: &mut Runtime) {
        rt.snap.background_position_ms=0;rt.snap.background_duration_ms=0;rt.snap.background_seek=None;rt.snap.background_paused=false;
        rt.snap.track_name = None;
        rt.snap.track_id = None;
        let desired=rt.snap.desired_category;
        let mut category=if desired!=Category::FullGame&&self.config.paths.bgm_categories.path(desired).is_none(){Category::FullGame}else{desired};
        let mut songs=scan_mp3(self.bgm_path(category)).unwrap_or_default();
        if songs.is_empty()&&category!=Category::FullGame{category=Category::FullGame;songs=scan_mp3(self.bgm_path(category)).unwrap_or_default();}
        rt.snap.category=category;
        if let Some(song)=rt.bag.next(category, &songs) {
            if let Err(e)=rt.bag.save(&self.config.paths.shuffle_state) { eprintln!("shuffle persistence failed: {e}"); }
            rt.snap.track_name=Some(song);
            rt.snap.track_id=Some(uuid::Uuid::new_v4().to_string());
        }
        rt.next_retry=Instant::now()+Duration::from_secs(5);
    }
}
async fn run_inputs(app: Arc<App>) {
    let client=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(1)).build().expect("HTTP client");
    let url=format!("http://127.0.0.1:{}/api/status",app.config.server.api_manager_port);
    let mut reader=None;let mut reader_cert=None;let mut identity=game_source::MatchIdentity::default();let mut last_ok=Instant::now();
    let mut cursor=game_source::Cursor::default();let mut decisions=decisions::Decisions::default();
    let discovery_path=app.config.paths.shuffle_state.parent().unwrap_or(std::path::Path::new(".")).join("DiscoveredEvents.json");
    let mut discovered=official_preset::read_discoveries(&discovery_path);
    let mut discovery_catalog:Option<std::sync::Arc<Catalog>>=None;let mut known=std::collections::HashSet::new();
    let mut v3_status=String::new();
    let mut tick=tokio::time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let cfg=tokio::fs::read_to_string(&app.config.paths.lol_game_cfg).await.ok();
        let source=app.source_config.lock().await.clone();
        if let Some(c)=&source{if reader.is_none()||reader_cert!=c.riot_certificate{reader=game_source::Reader::new(c).ok();reader_cert=c.riot_certificate.clone();}}
        let input=if let (Some(c),Some(r))=(&source,&mut reader){let port=c.manager_file.as_deref().and_then(game_source::discover_port).unwrap_or(app.config.server.api_manager_port);if port==app.port(){None}else{r.poll(c,port).await}}else{None};
        let (status,data,source_name)=if source.is_some(){match input{Some(i)=>(Some(i.status),i.data,Some(i.source)),None=>(None,None,None)}}else{
            let s=match client.get(&url).send().await{Ok(r) if r.status().is_success()=>r.json::<ApiStatus>().await.ok(),_=>None};let name=s.as_ref().map(|_|"legacy_custom");(s,None,name)
        };
        let (extras,input_state)=if app.v3_live{
            if source_name!=Some("custom"){(None,"WAIT_CUSTOM_SOURCE".to_owned())}
            else if let (Some(c),Some(r),Some(s),Some(_))=(&source,&mut reader,&status,&data){
                let port=c.manager_file.as_deref().and_then(game_source::discover_port).unwrap_or(app.config.server.api_manager_port);
                if !s.lol.in_game||s.lol.reconnect_pending{(None,"WAIT_MATCH".to_owned())}else{
                 match r.v3_extras(port,s).await{Ok(e)=>{let state=if e.economy.is_null(){"EVENTS_READY_ECONOMY_UNAVAILABLE"}else{"EVENTS_READY"};(Some(e),state.to_owned())},Err(e)=>(None,e)}
                }
            }else{(None,if status.as_ref().is_some_and(|s|!s.lol.in_game){"WAIT_MATCH"}else{"WAIT_PLAYER_CACHE"}.to_owned())}
        }else{(None,"".to_owned())};
        if app.v3_live&&input_state!=v3_status{engine_diagnostics::write(&app,"INPUT",json!({"status":input_state,"source":source_name}));v3_status=input_state;}
        if !app.manual_v3{if let Some(d)=&data{
          let c={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
          if let Some(c)=c{
            if discovery_catalog.as_ref().is_none_or(|old|!std::sync::Arc::ptr_eq(old,&c)){
              known=c.events.values().filter_map(|d|d.trigger.as_ref().map(|t|t.event.clone())).collect();
              // Do not list standard Riot events as newly discovered just because a custom profile omits them.
              if let Ok(base)=Catalog::parse(official_preset::TEMPLATE){known.extend(base.events.values().filter_map(|d|d.trigger.as_ref().map(|t|t.event.clone())));}
              discovery_catalog=Some(c);
            }
            if official_preset::discover(&mut discovered,d,&known){if let Err(e)=background::save_state(&discovered,&discovery_path){eprintln!("event discovery save: {e}");}}
          }
        }}
        let mut triggers=Vec::new();let mut shared_session=None;
        let ending=status.as_ref().is_some_and(|s|s.lol.game_end_event_seen);
        if status.is_some(){last_ok=Instant::now();}
        if source.is_some(){if let Some(s)=&status{shared_session=identity.observe(s,data.as_ref());}else if last_ok.elapsed()>Duration::from_secs(30){identity.expire();}
        if !app.manual_v3{if let (Some(id),Some(d),Some(name))=(&shared_session,&data,source_name){for event in cursor.events(name,id,d){triggers.push((id.clone(),event));}if !ending{let c={app.event_store.lock().await.as_mut().and_then(|s|{let c=s.refresh();s.error.is_none().then_some(c)})};if let Some(c)=c{for event in decisions.observe(&c,d,id){triggers.push((id.clone(),event));}}}}}}
        
        let mut rt=app.runtime.lock().await;
        let old=serde_json::to_string(&rt.snap).ok();
        if let Some(cfg)=cfg {
            if rt.last_config.as_ref()!=Some(&cfg) {
                if let Some(v)=music_volume(&cfg,app.config.background.volume_scale) {
                    rt.snap.base=Some(v);
                    rt.last_config=Some(cfg);
                    rt.snap.fade_ms=100;
                }
            }
        }
        rt.snap.api_connected=status.is_some();rt.snap.source=source_name.map(str::to_owned);
        if let Some(status)=&status {
            rt.snap.game_time=status.lol.game_time;
            rt.snap.kill_difference=data.as_ref().and_then(bgm_policy::differential);
            rt.snap.desired_category=bgm_policy::choose(&rt.bgm_policy,rt.snap.game_time,rt.snap.kill_difference);
            let action=if source.is_some(){if status.lol.game_end_event_seen||(!status.lol.in_game&&!status.lol.reconnect_pending){SessionAction::Stop}else if let Some(id)=shared_session{if rt.snap.session.as_ref()==Some(&id){SessionAction::Hold}else{SessionAction::Start(id)}}else{SessionAction::Hold}}else{session_action(&status,rt.snap.session.as_deref())};
            match action {
                SessionAction::Start(id)=>{
                    rt.delayed.keep_session(None);rt.pending_cross=None;rt.mixer.stop(Channel::Main);rt.mixer.stop(Channel::Exception);app.sync_events(&mut rt);
                    rt.snap.session=Some(id);
                    rt.snap.active=true;
                    rt.snap.fade_ms=app.config.background.fade_in_ms;
                    app.select(&mut rt);
                },
                SessionAction::Stop if rt.snap.active=>{
                    rt.snap.active=false;
                    rt.snap.fade_ms=app.config.background.fade_out_ms;
                    if !ending{rt.snap.session=None;}else{rt.delayed.keep_session(None);rt.pending_cross=None;}
                    rt.snap.game_time=None;rt.snap.kill_difference=None;rt.snap.desired_category=Category::FullGame;
                },
                _=>{},
            }
        }
        if !rt.snap.api_connected&&last_ok.elapsed()>Duration::from_secs(30)&&rt.snap.active{rt.snap.active=false;rt.snap.session=None;rt.snap.fade_ms=app.config.background.fade_out_ms;rt.pending_cross=None;rt.mixer.stop(Channel::Main);rt.mixer.stop(Channel::Exception);app.sync_events(&mut rt);}
        if rt.snap.active && rt.snap.track_id.is_none() && Instant::now()>=rt.next_retry { app.select(&mut rt); }
        rt.snap.gain=if rt.snap.active {background_gain(rt.snap.base.unwrap_or(0.0),rt.mixer.busy(),false,false)*rt.volumes.bg()} else {0.0};
        if old!=serde_json::to_string(&rt.snap).ok() {app.publish(&rt);}
        let active_session=rt.snap.session.clone();rt.delayed.keep_session(active_session.as_deref());
        drop(rt);
        if app.v3_live{
            if let (Some(session),Some(d),Some(s),Some(e))=(&active_session,&data,&status,extras){if !ending{v3_runtime::observe(&app,session,d,s,e).await;}}
            if ending||active_session.is_none(){v3_runtime::clear(&app).await;}
            continue;
        }
        // V3 manual mode observes only game lifecycle/BGM. Never execute the
        // projected manual catalog as automatic MAIN/EXCEPTION rules.
        if app.manual_v3{
            if ending{let mut rt=app.runtime.lock().await;rt.snap.session=None;rt.delayed.keep_session(None);app.publish(&rt);}
            continue;
        }
        for (session,event) in triggers{
            if ending&&event["event"]["EventName"]!="GameEnd"{continue;}
            let _dispatch=app.rule_dispatch.lock().await;
            if let Some(name)=event["event"]["EventName"].as_str(){app.runtime.lock().await.delayed.cancel_event(name);}
            let catalog={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
            let Some(c)=catalog else{continue;};
            let candidates=app.rules.lock().await.candidates(&c,&event,&session,Instant::now());
            let mut handled_main=false;let mut handled_exception=false;
            for id in candidates{
                let Some(d)=c.events.get(&id)else{continue};
                if (d.channel==Channel::Main&&handled_main)||(d.channel==Channel::Exception&&handled_exception){continue;}
                let Some(t)=d.trigger.as_ref()else{continue;};
                let delay=if ending{0}else{t.delay.map_or(0,|x|x.0)};
                let scheduled={
                  let mut rt=app.runtime.lock().await;
                  if rt.snap.session.as_deref()!=Some(session.as_str())||!rt.delayed.permits(d.channel,d.priority){continue;}
                  if delay>0{rt.delayed.schedule(delayed::Pending{id:id.clone(),channel:d.channel,priority:d.priority,session:session.clone(),due:Instant::now()+Duration::from_millis(delay),cancel:t.cancel_on_events.clone()})}else{false}
                };
                let accepted=if delay>0{scheduled}else{dispatch_rule(&app,&c,&id,&session).await};
                if accepted{
                  if delay==0{app.runtime.lock().await.delayed.cancel_channel(d.channel);app.rules.lock().await.accepted(&id,Instant::now());}
                  if d.channel==Channel::Main{handled_main=true;}else{handled_exception=true;}
                }
            }
        }
        if ending{let mut rt=app.runtime.lock().await;rt.snap.session=None;rt.delayed.keep_session(None);app.publish(&rt);}
    }
}
async fn dispatch_rule(app:&Arc<App>,c:&Catalog,id:&str,session:&str)->bool{
 let Some(d)=c.events.get(id).filter(|d|d.enabled)else{return false;};
 let allowed={let rt=app.runtime.lock().await;rt.snap.session.as_deref()==Some(session)&&rt.snap.api_connected&&rt.snap.event_decks.iter().find(|x|x.channel==d.channel&&!x.retiring).is_none_or(|owner|c.events.get(&owner.name).is_none_or(|old|d.priority>=old.priority))};
 if !allowed{return false;}
 let level6=d.trigger.as_ref().is_some_and(|t|t.level6_grace&&t.event!="GameEnd");
 let cmd=if d.channel==Channel::Main{EventCommand::Auto{name:id.into(),level6}}else{EventCommand::Play{channel:d.channel,name:id.into()}};
 let mut headers=HeaderMap::new();headers.insert("origin",format!("http://127.0.0.1:{}",app.port()).parse().unwrap());
 event_command(State(app.clone()),headers,Json(cmd)).await.status().is_success()
}
async fn run_delayed(app:Arc<App>){
 let mut tick=tokio::time::interval(Duration::from_millis(25));tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
 loop{tick.tick().await;if *app.shutdown.borrow(){break;}
  let _dispatch=app.rule_dispatch.lock().await;
  if app.v3_live{v3_runtime::tick(&app).await;continue;}
  let due={let mut rt=app.runtime.lock().await;if !rt.snap.api_connected{vec![]}else{rt.delayed.due(Instant::now())}};
  if due.is_empty(){continue;}
  let catalog={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
  if let Some(c)=catalog{for p in due{
   if !app.rules.lock().await.available(&c,&p.id,&p.session,Instant::now()){continue;}
   if dispatch_rule(&app,&c,&p.id,&p.session).await{app.rules.lock().await.accepted(&p.id,Instant::now());}
  }}
 }
}
async fn run_mixer(app:Arc<App>){
    let mut tick=tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop{tick.tick().await;let mut rt=app.runtime.lock().await;let old=rt.snap.event_decks.clone();let now=Instant::now();rt.mixer.tick(now);if rt.pending_cross.as_ref().is_some_and(|p|now>=p.at){if let Some(p)=rt.pending_cross.take(){let name=p.name.clone();let id=rt.mixer.handoff(p.name,p.file,p.volume,0,p.fade,p.envelope);if let Some(rule)=p.late_rule{rt.mixer.set_late_rule(&id,rule);}rt.journal.register(&id);if let Some(port)=app.config.server.vima_final_cross_port{tokio::spawn(notify_vima(port,name,p.fade));}}}app.sync_events(&mut rt);if old!=rt.snap.event_decks{app.publish(&rt);}else if rt.snap.native_clock!=app.native_ready.load(Ordering::Acquire){publish_clock(&app,&mut rt);}}
}
async fn notify_vima(port:u16,name:String,fade:u64){
 if let Ok(client)=reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_millis(500)).build(){let _=client.post(format!("http://127.0.0.1:{port}/api/level6-final-cross")).json(&json!({"replaced_by":name,"fade_ms":fade})).send().await;}
}
async fn local_host(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let expected = format!("127.0.0.1:{}", app.port());
    if req.headers().get("host").and_then(|v| v.to_str().ok()) != Some(expected.as_str()) {
        return StatusCode::FORBIDDEN.into_response();
    }
    if req.headers().get("origin").is_some_and(|v|v.to_str().ok()!=Some(format!("http://{expected}").as_str())) || req.headers().get("sec-fetch-site").is_some_and(|v|v=="cross-site") {
        return StatusCode::FORBIDDEN.into_response();
    }
    let mut response=next.run(req).await;
    response.headers_mut().insert("x-content-type-options",axum::http::HeaderValue::from_static("nosniff"));
    response.headers_mut().insert("referrer-policy",axum::http::HeaderValue::from_static("no-referrer"));
    response.headers_mut().insert("cross-origin-resource-policy",axum::http::HeaderValue::from_static("same-origin"));
    response
}
async fn source_status(State(app):State<Arc<App>>)->Json<Value>{
 let source=app.source_config.lock().await.clone();
 Json(json!({"source":source,"active":app.runtime.lock().await.snap.source}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceEdit{mode:game_source::SourceMode,fallback_official:bool}
async fn source_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<SourceEdit>)->Response{
 let origin=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|h|h.to_str().ok())!=Some(origin.as_str()){return StatusCode::FORBIDDEN.into_response();}
 let mut guard=app.source_config.lock().await;let mut next=guard.clone().unwrap_or_default();next.mode=edit.mode;next.fallback_official=edit.fallback_official;
 // File grants and TLS trust stay native/config-only; browser may change mode only.
 if next.mode==game_source::SourceMode::Custom&&next.manager_file.as_deref().and_then(game_source::discover_port).unwrap_or(app.config.server.api_manager_port)==app.port(){return (StatusCode::BAD_REQUEST,Json(json!({"error":"API Manager port conflicts with engine"}))).into_response();}
 if let Err(e)=background::save_state(&next,&app.source_path){return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response();}
 *guard=Some(next);Json(json!({"ok":true})).into_response()
}
async fn output_status(State(app):State<Arc<App>>)->Json<Value>{
 #[cfg(windows)] let devices=tokio::task::spawn_blocking(native_audio::devices).await.unwrap_or_default();
 #[cfg(not(windows))] let devices:Vec<String>=vec![];
 let device=app.native_device.lock().ok().and_then(|d|d.clone());
 let status=app.native_status.lock().map(|s|s.clone()).unwrap_or_default();
 Json(json!({"obs":app.obs_on.load(Ordering::Acquire),"native":app.native_on.load(Ordering::Acquire),"native_ready":app.native_ready.load(Ordering::Acquire),"obs_connected":app.player.try_lock().is_err(),"native_supported":cfg!(windows),"device":device,"devices":devices,"native_status":status}))
}
async fn output_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(v):Json<OutputSettings>)->Response{
 let expected=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 if v.native&&!cfg!(windows){return StatusCode::BAD_REQUEST.into_response();}
 if v.device.as_ref().is_some_and(|n|n.trim().is_empty()||n.len()>512){return (StatusCode::BAD_REQUEST,Json(json!({"error":"invalid device name"}))).into_response();}
 let _guard=app.output_lock.lock().await;
 if let Err(e)=background::save_state(&v,&app.output_path){return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response();}
 if let Ok(mut d)=app.native_device.lock(){*d=v.device.clone();}
 app.obs_on.store(v.obs,Ordering::Release);app.native_on.store(v.native,Ordering::Release);
 if !v.native{app.native_ready.store(false,Ordering::Release);}
 let mut rt=app.runtime.lock().await;
 if !v.obs{rt.preview_obs=None;}app.sync_previews(&mut rt);
 if !v.obs&&!v.native{rt.delayed.keep_session(None);rt.pending_cross=None;rt.mixer.stop(Channel::Main);rt.mixer.stop(Channel::Exception);app.sync_events(&mut rt);}
 app.publish(&rt);Json(json!({"ok":true})).into_response()
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct PortEdit{port:u16}
async fn port_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<PortEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 let _lock=app.port_lock.lock().await;
 let old=app.port();if old==edit.port{return Json(json!({"ok":true,"port":old})).into_response();}
 let source=app.source_config.lock().await;let manager=source.as_ref().and_then(|s|s.manager_file.as_deref()).and_then(game_source::discover_port).unwrap_or(app.config.server.api_manager_port);
 if edit.port<1024||[8787,2999,manager,app.config.server.api_manager_port].contains(&edit.port){return (StatusCode::BAD_REQUEST,Json(json!({"error":"reserved or API port"}))).into_response();}
 let listener=match tokio::net::TcpListener::bind(("127.0.0.1",edit.port)).await{Ok(l)=>l,Err(e)=>return (StatusCode::CONFLICT,Json(json!({"error":format!("Port unavailable: {e}"),"port":old}))).into_response()};
 if let Err(e)=background::save_state(&edit.port,&app.port_path){return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response();}
 app.live_port.store(edit.port,Ordering::Release);
 if app.listener_tx.send(listener).is_err(){app.live_port.store(old,Ordering::Release);let _=background::save_state(&old,&app.port_path);return StatusCode::SERVICE_UNAVAILABLE.into_response();}
 let rt=app.runtime.lock().await;app.publish(&rt);
 Json(json!({"ok":true,"port":edit.port,"old_port":old})).into_response()
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct AssetEdit{expected:String,id:String,audio:Value}
async fn asset_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<AssetEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 let Some(root)=app.config.paths.event_root.as_ref().and_then(|p|p.canonicalize().ok())else{return StatusCode::BAD_REQUEST.into_response()};
 // Explicit absolute media paths are supported; relative paths remain root-confined.
 let paths=edit.audio["file_paths"].as_array().into_iter().flatten().chain(edit.audio.get("folder_path").filter(|v|!v.is_null()));
 for v in paths{let Some(path)=v.as_str()else{return StatusCode::BAD_REQUEST.into_response()};if catalog::selected_path(&root,std::path::Path::new(path)).is_none(){return (StatusCode::BAD_REQUEST,Json(json!({"error":"Selected path must exist; relative paths must stay inside audio root"}))).into_response();}}
 let raw=match jsonc_edit::audio(&edit.expected,&edit.id,&edit.audio){Ok(s)=>s,Err(e)=>return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()};
 let mut guard=app.event_store.lock().await;let Some(store)=guard.as_mut()else{return StatusCode::NOT_FOUND.into_response()};
 match store.save(&edit.expected,&raw){Ok(())=>{let c=store.refresh();drop(guard);refresh_resources(&app,c,true).await;Json(json!({"ok":true})).into_response()},Err(SaveError::Conflict)=>(StatusCode::CONFLICT,Json(json!({"error":"File changed; reload"}))).into_response(),Err(SaveError::Invalid(e)|SaveError::Io(e))=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()}
}

#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct TransportEdit{channel:String,action:String,position_ms:Option<u64>,delta_ms:Option<i64>}
async fn transport_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<TransportEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 let mut rt=app.runtime.lock().await;
 let target=|pos:u64,duration:u64|->Option<u64>{
  let n=if edit.action=="jump"{let delta=edit.delta_ms?.clamp(-60_000,60_000);pos.saturating_add_signed(delta)}else{edit.position_ms?};
  Some(n.min(if duration>0{duration.saturating_sub(1)}else{86_400_000}))
 };
 let ok=if edit.channel=="background"{
  match edit.action.as_str(){
   "pause"|"resume" if rt.snap.track_id.is_some()=>{rt.snap.background_paused=edit.action=="pause";true},
   "seek"|"jump" if rt.snap.track_id.is_some()=>{if let Some(n)=target(rt.snap.background_position_ms,rt.snap.background_duration_ms){let seq=rt.snap.background_seek.map_or(1,|(s,_)|s.wrapping_add(1));rt.snap.background_seek=Some((seq,n));rt.snap.background_position_ms=n;true}else{false}},
   "next" if rt.snap.active=>{app.select(&mut rt);app.refresh_volume(&mut rt);true},
   "stop"=>{rt.snap.background_paused=true;let seq=rt.snap.background_seek.map_or(1,|(s,_)|s.wrapping_add(1));rt.snap.background_seek=Some((seq,0));rt.snap.background_position_ms=0;true},
   _=>false
  }
 }else{
  let ch=match edit.channel.as_str(){"main"=>Channel::Main,"exception"=>Channel::Exception,_=>return StatusCode::BAD_REQUEST.into_response()};
  let current=rt.snap.event_decks.iter().find(|d|d.channel==ch&&!d.retiring).cloned();
  match edit.action.as_str(){
   "pause"|"resume"=>rt.mixer.pause_channel(ch,edit.action=="pause"),
   "stop"=>{rt.delayed.cancel_channel(ch);if ch==Channel::Main{rt.pending_cross=None;}rt.mixer.stop(ch);true},
   "seek"|"jump"=>{if let Some(d)=current{
    let pos=rt.snap.playback_positions.get(&d.id).copied().unwrap_or(0);let duration=rt.snap.playback_durations.get(&d.id).copied().unwrap_or(0);
    if let Some(n)=target(pos,duration){if ch==Channel::Main{rt.pending_cross=None;}let ok=rt.mixer.seek_channel(ch,n);if ok{rt.snap.playback_positions.insert(d.id,n);}ok}else{false}
   }else{false}},
   _=>false
  }
 };
 if !ok{return (StatusCode::CONFLICT,Json(json!({"error":"沒有可控制的音效或不支援的操作"}))).into_response();}
 app.sync_events(&mut rt);app.publish(&rt);Json(json!({"ok":true})).into_response()
}


#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct PreviewEdit{target:String,action:String,event:Option<String>,file:Option<String>,position_ms:Option<u64>,delta_ms:Option<i64>}
async fn preview_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<PreviewEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 if !matches!(edit.target.as_str(),"obs"|"windows"){return StatusCode::BAD_REQUEST.into_response();}
 if edit.action=="stop"{let mut rt=app.runtime.lock().await;if edit.target=="obs"{rt.preview_obs=None;}else{rt.preview_windows=None;}app.sync_previews(&mut rt);app.publish(&rt);return Json(json!({"ok":true})).into_response();}
 if matches!(edit.action.as_str(),"pause"|"resume"|"seek"|"jump"){
  let mut rt=app.runtime.lock().await;
  let item=if edit.target=="obs"{&mut rt.preview_obs}else{&mut rt.preview_windows};
  let Some(item)=item.as_mut()else{return StatusCode::CONFLICT.into_response()};
  if matches!(edit.action.as_str(),"pause"|"resume"){item.view.paused=edit.action=="pause";}else{
   let n=if edit.action=="jump"{let Some(delta)=edit.delta_ms else{return StatusCode::BAD_REQUEST.into_response()};item.view.position_ms.saturating_add_signed(delta.clamp(-60_000,60_000))}else{let Some(n)=edit.position_ms else{return StatusCode::BAD_REQUEST.into_response()};n};
   let n=n.min(if item.view.duration_ms>0{item.view.duration_ms.saturating_sub(1)}else{86_400_000});
   let seq=item.view.seek.map_or(1,|(s,_)|s.wrapping_add(1));item.view.seek=Some((seq,n));item.view.position_ms=n;
  }
  app.sync_previews(&mut rt);app.publish(&rt);return Json(json!({"ok":true})).into_response();
 }
 if edit.action!="play"{return StatusCode::BAD_REQUEST.into_response();}
 if edit.target=="obs"&&(!app.obs_on.load(Ordering::Acquire)||app.player.try_lock().is_ok()){return (StatusCode::CONFLICT,Json(json!({"error":"請先啟用並連線 OBS Player"}))).into_response();}
 if edit.target=="windows"&&!cfg!(windows){return StatusCode::BAD_REQUEST.into_response();}
 let (Some(event),Some(key),Some(root))=(edit.event,edit.file,app.config.paths.event_root.as_ref())else{return StatusCode::BAD_REQUEST.into_response()};
 let c={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
 let Some(c)=c else{return StatusCode::NOT_FOUND.into_response();};
 let Some(def)=c.events.get(&event)else{return StatusCode::NOT_FOUND.into_response();};
 let Some(path)=c.files(&event,root).into_iter().find(|p|volumes::file_key(root,p).as_ref()==Some(&key))else{return (StatusCode::NOT_FOUND,Json(json!({"error":"找不到對應音效檔案"}))).into_response();};
 let name=path.file_name().map(|n|n.to_string_lossy().into_owned()).unwrap_or_default();let mut rt=app.runtime.lock().await;
 let item=PreviewItem{view:PreviewView{id:uuid::Uuid::new_v4().to_string(),event,file:key,name,gain:0.,channel:def.channel,position_ms:0,duration_ms:0,paused:false,seek:None},path,channel:def.channel};
 if edit.target=="obs"{rt.preview_obs=Some(item);}else{rt.preview_windows=Some(item);}
 app.sync_previews(&mut rt);app.publish(&rt);Json(json!({"ok":true})).into_response()
}
async fn preview_position(app:&App,target:&str,id:&str,pos:u64,duration:u64,seek_seq:u64){
 let mut rt=app.runtime.lock().await;
 let item=if target=="obs"{&mut rt.preview_obs}else{&mut rt.preview_windows};
 let Some(item)=item.as_mut().filter(|p|p.view.id==id)else{return};
 if item.view.seek.map_or(0,|(s,_)|s)!=seek_seq{return;}
 if pos>86_400_000||duration>86_400_000{return;}
 let duration=if duration>0{duration}else{item.view.duration_ms};
 let pos=if duration>0{pos.min(duration)}else{pos};
 if item.view.position_ms==pos&&item.view.duration_ms==duration{return;}
 item.view.position_ms=pos;item.view.duration_ms=duration;
 app.sync_previews(&mut rt);app.publish(&rt);
}
async fn finish_preview(app:&App,target:&str,id:&str){
 let mut rt=app.runtime.lock().await;let item=if target=="obs"{&mut rt.preview_obs}else{&mut rt.preview_windows};
 if item.as_ref().is_some_and(|p|p.view.id==id){*item=None;app.sync_previews(&mut rt);app.publish(&rt);}
}
async fn preview_audio(State(app):State<Arc<App>>,RoutePath(id):RoutePath<String>,req:Request)->Response{
 let file={let rt=app.runtime.lock().await;rt.preview_obs.as_ref().filter(|p|p.view.id==id).map(|p|p.path.clone())};
 let Some(file)=file else{return StatusCode::NOT_FOUND.into_response()};
 if !file.is_file()||!catalog::valid_mp3(&file){return StatusCode::NOT_FOUND.into_response();}
 match ServeFile::new(file).oneshot(req).await{Ok(r)=>r.map(Body::new).into_response(),Err(_)=>StatusCode::INTERNAL_SERVER_ERROR.into_response()}
}

async fn control_model(State(app):State<Arc<App>>)->Response{
 let Some(root)=app.config.paths.event_root.as_ref()else{return StatusCode::NOT_FOUND.into_response()};
 let doc={let mut lock=app.event_store.lock().await;let Some(store)=lock.as_mut()else{return StatusCode::NOT_FOUND.into_response()};store.document()};
 if doc["error"].is_string(){return (StatusCode::CONFLICT,Json(json!({"error":doc["error"]}))).into_response();}
 let model=if app.manual_v3{rule_inspect::inspect(&doc["parsed"],root)}else{rule_inspect::inspect_basic(&doc["parsed"],root)};
 match model{Ok(mut model)=>{if let Some(rows)=model["events"].as_array_mut(){for row in rows{if let Some(pools)=row["pools"].as_array_mut(){for pool in pools{if let Some(files)=pool["files"].as_array_mut(){for file in files{let key=file["path"].as_str().and_then(|p|volumes::file_key(root,std::path::Path::new(p)));file["volume_key"]=json!(key);}}}}}}Json(json!({"model":model,"manual_v3":app.manual_v3,"experimental_v3_live":app.v3_live})).into_response()},Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()}
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct FolderEdit{event:String,pool:String,reset:bool}
async fn choose_folder(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<FolderEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 #[cfg(not(windows))] {let _=edit;return (StatusCode::NOT_IMPLEMENTED,Json(json!({"error":"僅支援 Windows 原生資料夾選擇"}))).into_response();}
 #[cfg(windows)] {
 let doc={let mut lock=app.event_store.lock().await;let Some(store)=lock.as_mut()else{return StatusCode::NOT_FOUND.into_response()};store.document()};
 let Some(expected)=doc["text"].as_str()else{return StatusCode::CONFLICT.into_response();};
 let Some(root)=app.config.paths.event_root.as_ref()else{return StatusCode::NOT_FOUND.into_response()};
 let model=if app.manual_v3{rule_inspect::inspect(&doc["parsed"],root)}else{rule_inspect::inspect_basic(&doc["parsed"],root)};
 let Ok(model)=model else{return StatusCode::BAD_REQUEST.into_response();};
 let selected=model["events"].as_array().into_iter().flatten().find(|r|r["id"]==edit.event).and_then(|r|r["pools"].as_array()?.iter().find(|p|p["id"]==edit.pool));
 let Some(selected)=selected else{return StatusCode::NOT_FOUND.into_response();};
 if edit.reset&&!app.manual_v3{return StatusCode::BAD_REQUEST.into_response();}
 let folder=if edit.reset{None}else{
  let start=selected["directory"].as_str().map(PathBuf::from).filter(|p|p.is_dir()).unwrap_or_else(||root.clone());
  match tokio::task::spawn_blocking(move||rfd::FileDialog::new().set_directory(start).pick_folder()).await{Ok(Some(p))=>Some(p),Ok(None)=>return Json(json!({"ok":true,"cancelled":true})).into_response(),Err(e)=>return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response()}
 };
 let mut lock=app.event_store.lock().await;let Some(store)=lock.as_mut()else{return StatusCode::NOT_FOUND.into_response()};
 let result=if app.manual_v3{store.set_pool_folder(expected,&edit.pool,folder.as_deref())}else{
  let mut audio=doc["parsed"]["events"][&edit.event]["audio"].clone();audio["folder_path"]=json!(folder);audio["mode"]=json!(if audio["file_paths"].as_array().is_some_and(|p|!p.is_empty()){"mixed"}else{"folder"});
  jsonc_edit::audio(expected,&edit.event,&audio).and_then(|new|store.save(expected,&new).map_err(|e|match e{SaveError::Conflict=>"規則已修改，請重讀".into(),SaveError::Invalid(e)|SaveError::Io(e)=>e}))
 };
 match result{Ok(())=>{let c=store.refresh();drop(lock);refresh_resources(&app,c,true).await;Json(json!({"ok":true})).into_response()},Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()}
 }
}
async fn health(State(app):State<Arc<App>>)->Json<Value>{
    Json(json!({"ok":true,"engine":"lol-sound-engine","preview":true,"version":env!("CARGO_PKG_VERSION"),"legacy_compatible":false,"manual_v3":app.manual_v3&&!app.v3_live,"automatic_rules":!app.manual_v3||app.v3_live,"experimental_v3_live":app.v3_live,"port":app.port(),"pid":std::process::id()}))
}
async fn status(State(app):State<Arc<App>>)->Json<Snapshot>{Json(app.runtime.lock().await.snap.clone())}
async fn player(State(app):State<Arc<App>>)->Response { html_file(&app.config.paths.sound_player_html,include_str!("../web/Sound_Player.html")).await }
async fn control(State(app):State<Arc<App>>)->Response { html_file(&app.config.paths.sound_manager_html,include_str!("../web/Sound_Manager.html")).await }
async fn html_file(path:&Path,fallback:&str)->Response{
    match tokio::fs::read_to_string(path).await {Ok(s)=>Html(s).into_response(),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Html(fallback.to_owned()).into_response(),Err(_)=>(StatusCode::NOT_FOUND,"Configured HTML unavailable").into_response()}
}
async fn audio(State(app):State<Arc<App>>,RoutePath(id):RoutePath<String>,req:Request)->Response{
    let (path,root)={
        let rt=app.runtime.lock().await;
        if rt.snap.track_id.as_deref()!=Some(id.as_str()) {return StatusCode::NOT_FOUND.into_response();}
        let Some(name)=rt.snap.track_name.as_ref() else {return StatusCode::NOT_FOUND.into_response()};
        let root=app.bgm_path(rt.snap.category).to_path_buf();(root.join(name),root)
    };
    let Ok(root)=tokio::fs::canonicalize(root).await else {return StatusCode::NOT_FOUND.into_response()};
    let Ok(path)=tokio::fs::canonicalize(path).await else {return StatusCode::NOT_FOUND.into_response()};
    if !path.starts_with(root) {return StatusCode::FORBIDDEN.into_response();}
    match ServeFile::new(path).oneshot(req).await {
        Ok(r)=>r.map(Body::new).into_response(),
        Err(_)=>StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn refresh_resources(app:&App,c:Arc<Catalog>,force:bool){
 let Some(root)=app.config.paths.event_root.clone()else{return;};let cache=app.resources.clone();
 let _=tokio::task::spawn_blocking(move||{if let Ok(mut cache)=cache.lock(){cache.refresh(c,&root,force);}}).await;
}
async fn run_resources(app:Arc<App>){
 let mut tick=tokio::time::interval(Duration::from_secs(2));tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
 loop{tick.tick().await;if *app.shutdown.borrow(){break;}let c={app.event_store.lock().await.as_mut().map(|s|s.refresh())};if let Some(c)=c{refresh_resources(&app,c,false).await;}}
}
fn cached_files(app:&App,id:&str)->Vec<PathBuf>{app.resources.lock().map(|c|c.files(id)).unwrap_or_default()}
async fn rescan_resources(State(app):State<Arc<App>>,headers:HeaderMap)->Response{
 let expected=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 let c={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
 if let Some(c)=c{refresh_resources(&app,c,true).await;}Json(json!({"ok":true})).into_response()
}
async fn event_catalog(State(app):State<Arc<App>>)->Json<Value>{
 let mut names:Vec<String>=app.config.event_sounds.keys().cloned().collect();let mut events=Vec::new();
 let (catalog,error)={let mut guard=app.event_store.lock().await;if let Some(store)=guard.as_mut(){(Some(store.refresh()),store.error.clone())}else{(None,None)}};
 if let (Some(c),Some(root))=(catalog,&app.config.paths.event_root){
  refresh_resources(&app,c.clone(),false).await;
  for (id,d) in &c.events{
   let files=cached_files(&app,id);let count=files.len();if d.enabled&&count>0{names.push(id.clone());}
   let labels:Vec<_>=files.iter().filter_map(|p|volumes::file_key(root,p)).collect();events.push(json!({"id":id,"display_name":d.display_name,"enabled":d.enabled,"channel":d.channel,"folder":d.audio.folder_path,"count":count,"auto_scan":d.audio.auto_scan,"volume":d.audio.volume,"priority":d.priority,"files":labels}));
  }
 }
 names.sort();names.dedup();Json(json!({"names":names,"events":events,"error":error,"manual_v3":app.manual_v3}))
}
async fn get_volumes(State(app):State<Arc<App>>)->Json<Volumes>{Json(app.runtime.lock().await.volumes.clone())}
async fn change_volume(app:&App,edit:VolumeEdit)->Response{change_volume_mode(app,edit,true).await}
async fn change_volume_mode(app:&App,edit:VolumeEdit,persist:bool)->Response{
 let (name,file)=match &edit{VolumeEdit::Event{name,..}=>(Some(name),None),VolumeEdit::File{name,file,..}=>(Some(name),Some(file)),_=>(None,None)};
 if let Some(name)=name{
  let c={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
  if let Some(file)=file{
   let valid=c.as_ref().zip(app.config.paths.event_root.as_ref()).is_some_and(|(c,root)|c.files(name,root).iter().any(|p|volumes::file_key(root,p).as_ref()==Some(file)));
   if !valid{return (StatusCode::NOT_FOUND,Json(json!({"error":"unknown audio file"}))).into_response();}
  }else if !app.config.event_sounds.contains_key(name)&&!c.as_ref().is_some_and(|c|c.events.contains_key(name)){return (StatusCode::NOT_FOUND,Json(json!({"error":"unknown event"}))).into_response();}
 }
 let mut rt=app.runtime.lock().await;let mut updated=rt.volumes.clone();
 if let Err(e)=updated.apply(edit.clone()){return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response();}
 if persist{
  // Commit only this edit; another control may still have an in-memory draft.
  let mut stored=Volumes::load(&app.volume_path);
  if let Err(e)=stored.apply(edit){return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response();}
  if let Err(e)=background::save_state(&stored,&app.volume_path){return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response();}
 }
 rt.volumes=updated;app.refresh_volume(&mut rt);Json(json!({"ok":true,"volumes":rt.volumes})).into_response()
}
async fn set_volumes(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<VolumeEdit>)->Response{
 let expected=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 change_volume(&app,edit).await
}
async fn live_volumes(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<VolumeEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 change_volume_mode(&app,edit,false).await
}
fn profile_path(app:&App)->PathBuf{app.config.paths.handoff_profiles.clone().unwrap_or_else(||background::sibling_path(&app.config.paths.shuffle_state,".handoff.json"))}
fn load_profiles(app:&App)->Result<Profiles,String>{let path=profile_path(app);if !path.exists()&&app.config.paths.handoff_profiles.is_none(){return Ok(Profiles::default());}Profiles::load(Some(&path))}
fn editor_origin(app:&App,headers:&HeaderMap)->bool{headers.get("origin").and_then(|v|v.to_str().ok())==Some(format!("http://127.0.0.1:{}",app.port()).as_str())}
async fn bgm_get(State(app):State<Arc<App>>)->Json<Value>{
 let policy=app.runtime.lock().await.bgm_policy.clone();
 let categories=[Category::FullGame,Category::Ahead12,Category::Behind12,Category::Ahead22,Category::Behind22,Category::Ahead32,Category::Behind32];
 let mut pools=vec![];for category in categories{let configured=category==Category::FullGame||app.config.paths.bgm_categories.path(category).is_some();let root=app.bgm_path(category);let count=if configured{scan_mp3(root).map(|v|v.len()).unwrap_or(0)}else{0};pools.push(json!({"category":category,"configured":configured,"folder":if configured{Some(root)}else{None},"count":count}));}
 Json(json!({"policy":policy,"pools":pools}))
}
async fn bgm_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(p):Json<bgm_policy::Policy>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 if !p.valid(){return (StatusCode::BAD_REQUEST,Json(json!({"error":"thresholds must be 1..100"}))).into_response();}
 let mut rt=app.runtime.lock().await;
 if let Err(e)=background::save_state(&p,&app.bgm_policy_path){return (StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response();}
 rt.bgm_policy=p;rt.snap.desired_category=bgm_policy::choose(&rt.bgm_policy,rt.snap.game_time,rt.snap.kill_difference);app.publish(&rt);
 Json(json!({"ok":true})).into_response()
}
async fn appearance_get(State(app):State<Arc<App>>)->Json<appearance::Appearance>{let _lock=app.appearance_lock.lock().await;Json(appearance::Appearance::load(&app.config.paths.shuffle_state))}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct AppearanceEdit{expected:appearance::Appearance,appearance:appearance::Appearance}
async fn appearance_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<AppearanceEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}let _lock=app.appearance_lock.lock().await;
 let state=&app.config.paths.shuffle_state;
 if appearance::Appearance::load(state)!=edit.expected{return (StatusCode::CONFLICT,Json(json!({"error":"Appearance changed; reload before saving"}))).into_response();}
 if !edit.appearance.valid()||edit.appearance.layers.iter().any(|l|appearance::asset(state,&l.id).is_none()){return (StatusCode::BAD_REQUEST,Json(json!({"error":"Invalid appearance or missing media"}))).into_response();}
 match edit.appearance.save(state){Ok(())=>Json(json!({"ok":true})).into_response(),Err(e)=>(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e}))).into_response()}
}
async fn appearance_upload(State(app):State<Arc<App>>,headers:HeaderMap,RoutePath(ext):RoutePath<String>,body:Body)->Response{
 use http_body_util::BodyExt;
 use tokio::io::AsyncWriteExt;
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 let result=async{
  let id=appearance::new_id(&ext)?;let root=appearance::root(&app.config.paths.shuffle_state);
  tokio::fs::create_dir_all(&root).await.map_err(|e|e.to_string())?;
  let temp=appearance::PartialMedia(root.join(format!("{id}.part")));
  let mut file=tokio::fs::OpenOptions::new().write(true).create_new(true).open(&temp.0).await.map_err(|e|e.to_string())?;
  let mut body=body;let mut header=Vec::with_capacity(12);let mut checked=false;
  while let Some(frame)=body.frame().await{
   let frame=frame.map_err(|e|e.to_string())?;if let Ok(chunk)=frame.into_data(){
    if !checked {let n=(12-header.len()).min(chunk.len());header.extend_from_slice(&chunk[..n]);if header.len()==12{if !appearance::valid_header(&ext,&header){return Err("invalid media format".into());}checked=true;}}
    file.write_all(&chunk).await.map_err(|e|e.to_string())?;
   }
  }
  if !checked&&!appearance::valid_header(&ext,&header){return Err("invalid or empty media".into());}
  file.sync_all().await.map_err(|e|e.to_string())?;drop(file);
  tokio::fs::rename(&temp.0,root.join(&id)).await.map_err(|e|e.to_string())?;Ok::<_,String>(id)
 }.await;
 match result{Ok(id)=>Json(json!({"id":id})).into_response(),Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()}
}
async fn appearance_media(State(app):State<Arc<App>>,RoutePath(id):RoutePath<String>,req:Request)->Response{
 let Some(path)=appearance::asset(&app.config.paths.shuffle_state,&id)else{return StatusCode::NOT_FOUND.into_response()};
 match ServeFile::new(path).oneshot(req).await{Ok(r)=>r.map(Body::new).into_response(),Err(_)=>StatusCode::INTERNAL_SERVER_ERROR.into_response()}
}
async fn profiles_get(State(app):State<Arc<App>>)->Response{
 match load_profiles(&app){Ok(p)=>Json(json!({"profiles":p})).into_response(),Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()}
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct ProfileEdit{expected:Value,profiles:Profiles}
async fn profiles_set(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<ProfileEdit>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 let _guard=app.rule_dispatch.lock().await;
 if let Err(e)=edit.profiles.validate(){return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response();}
 let current=match load_profiles(&app){Ok(p)=>json!(p),Err(e)=>return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()};
 if current!=edit.expected{return (StatusCode::CONFLICT,Json(json!({"error":"Profile changed; reload"}))).into_response();}
 match background::save_state(&edit.profiles,&profile_path(&app)){Ok(())=>Json(json!({"ok":true,"profiles":edit.profiles})).into_response(),Err(e)=>(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e.to_string()}))).into_response()}
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct PlanPreview{old:String,new:String,position_ms:u64,duration_ms:u64,#[serde(default)]level6:bool,profiles:Profiles}
async fn profiles_preview(State(app):State<Arc<App>>,headers:HeaderMap,Json(v):Json<PlanPreview>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 if let Err(e)=v.profiles.validate(){return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response();}
 Json(json!({"plan":v.profiles.auto(&v.old,&v.new,v.position_ms),"grace":if v.level6{v.profiles.grace(Some((&v.old,v.position_ms,v.duration_ms)),&v.new)}else{None}})).into_response()
}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct RulePreview{catalog:Value,events:Vec<Value>}
async fn rule_preview(State(app):State<Arc<App>>,headers:HeaderMap,Json(v):Json<RulePreview>)->Response{
 if !editor_origin(&app,&headers){return StatusCode::FORBIDDEN.into_response();}
 if v.events.len()>256{return StatusCode::BAD_REQUEST.into_response();}
 let c=match Catalog::parse(&v.catalog.to_string()){Ok(c)=>c,Err(e)=>return (StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response()};
 let mut rules=rules::Rules::default();let now=Instant::now();let mut results=vec![];
 for event in v.events{let candidates=rules.candidates(&c,&event,"simulation",now);let mut accepted=vec![];for channel in [Channel::Main,Channel::Exception]{if let Some(id)=candidates.iter().find(|id|c.events.get(*id).is_some_and(|d|d.channel==channel)){rules.accepted(id,now);accepted.push(id.clone());}}results.push(json!({"candidates":candidates,"simulated_accepted":accepted}));}
 Json(json!({"results":results,"note":"Rule-only simulation; no playback, delay, or resource validation"})).into_response()
}
async fn get_event_document(State(app):State<Arc<App>>)->Response{
 let mut guard=app.event_store.lock().await;
 match guard.as_mut(){Some(s)=>Json(s.document()).into_response(),None=>(StatusCode::NOT_FOUND,Json(json!({"error":"Events file not configured"}))).into_response()}
}
#[derive(Deserialize)]
struct EditDocument{expected:String,text:String}
async fn save_event_document(State(app):State<Arc<App>>,headers:HeaderMap,Json(edit):Json<EditDocument>)->Response{
 let expected=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 let mut guard=app.event_store.lock().await;
 let Some(store)=guard.as_mut()else{return StatusCode::NOT_FOUND.into_response()};
 match store.save(&edit.expected,&edit.text){
  Ok(())=>Json(json!({"ok":true})).into_response(),
  Err(SaveError::Conflict)=>(StatusCode::CONFLICT,Json(json!({"error":"File changed; reload before saving"}))).into_response(),
  Err(SaveError::Invalid(e))=>(StatusCode::BAD_REQUEST,Json(json!({"error":e}))).into_response(),
  Err(SaveError::Io(e))=>(StatusCode::INTERNAL_SERVER_ERROR,Json(json!({"error":e}))).into_response()
 }
}
async fn create_event_folders(State(app):State<Arc<App>>,headers:HeaderMap)->Response{
 let expected=format!("http://127.0.0.1:{}",app.port());
 if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
 let mut guard=app.event_store.lock().await;
 let (Some(store),Some(root))=(guard.as_mut(),&app.config.paths.event_root)else{return (StatusCode::BAD_REQUEST,Json(json!({"ok":false,"error":"Configure events_file and event_root first"}))).into_response()};
 let c=store.refresh();if let Some(e)=&store.error{return (StatusCode::BAD_REQUEST,Json(json!({"ok":false,"error":e}))).into_response();}
 match c.create_folders(root){
  Ok(ids)=>{drop(guard);refresh_resources(&app,c,true).await;Json(json!({"ok":true,"events":ids})).into_response()},
  Err(e)=>(StatusCode::BAD_REQUEST,Json(json!({"ok":false,"error":e}))).into_response()
 }
}
#[derive(Deserialize)]
#[serde(tag="action",rename_all="snake_case",deny_unknown_fields)]
enum EventCommand { Auto {name:String,#[serde(default)] level6:bool}, Release {playback_id:String,cut_delay_ms:u64,fade_ms:u64}, Play {channel:Channel,name:String}, File {channel:Channel,name:String,file:String}, Handoff {name:String,cut_delay_ms:u64,fade_ms:u64,envelope:Option<Envelope>}, Stop {channel:Channel} }
async fn event_command(State(app):State<Arc<App>>,headers:HeaderMap,Json(cmd):Json<EventCommand>)->Response{
    let expected=format!("http://127.0.0.1:{}",app.port());
    if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()){return StatusCode::FORBIDDEN.into_response();}
    if app.manual_v3&&matches!(&cmd,EventCommand::Auto{..}|EventCommand::Play{..}|EventCommand::Handoff{..}){return (StatusCode::CONFLICT,Json(json!({"error":"V3 手動模式僅允許指定檔案測試，尚未支援正式仲裁"}))).into_response();}
    let mut auto_mode=None;let mut requested_file=None;
    let (channel,name,handoff)=match cmd {
        EventCommand::Release{playback_id,cut_delay_ms,fade_ms}=>{if cut_delay_ms>60000||fade_ms>10000{return StatusCode::BAD_REQUEST.into_response();}let mut rt=app.runtime.lock().await;let ok=rt.mixer.schedule_release(&playback_id,cut_delay_ms,fade_ms);return Json(json!({"ok":ok})).into_response();},
        EventCommand::Auto{name,level6}=>{auto_mode=Some(level6);(Channel::Main,name,None)},
        EventCommand::Stop{channel}=>{
            let mut rt=app.runtime.lock().await;
            rt.delayed.cancel_channel(channel);
            if channel==Channel::Main{rt.pending_cross=None;}
            if rt.mixer.stop(channel){app.sync_events(&mut rt);app.publish(&rt);}
            return Json(json!({"ok":true})).into_response();
        },
        EventCommand::Play{channel,name}=>(channel,name,None),
        EventCommand::File{channel,name,file}=>{requested_file=Some(file);(channel,name,None)},
        EventCommand::Handoff{name,cut_delay_ms,fade_ms,envelope}=>{
            if cut_delay_ms>60000||fade_ms>10000||envelope.as_ref().is_some_and(|e|!e.valid()){return StatusCode::BAD_REQUEST.into_response();}
            (Channel::Main,name,Some((cut_delay_ms,fade_ms,envelope)))
        }
    };
    {
            if !app.obs_on.load(Ordering::Acquire)&&!app.native_on.load(Ordering::Acquire){return (StatusCode::CONFLICT,Json(json!({"ok":false,"reason":"OUTPUTS_DISABLED"}))).into_response();}
            let Some(root)=app.config.paths.event_root.as_ref() else{return StatusCode::NOT_FOUND.into_response()};
            let mut selected=None;
            let mut late_rule=None;let mut exception_duck=None;
            let catalog={app.event_store.lock().await.as_mut().map(|s|s.refresh())};
            if let Some(c)=catalog{
                if let Some(d)=c.events.get(&name){
                    if !d.enabled||d.channel!=channel{return (StatusCode::BAD_REQUEST,Json(json!({"ok":false,"reason":"EVENT_DISABLED_OR_WRONG_CHANNEL"}))).into_response();}
                    exception_duck=d.exception_duck.as_ref().map(|x|(x.main_percent/100.0,x.restore.0));
                    late_rule=Some(d.late_duck.as_ref().filter(|l|l.enabled).map(|l|events::Rule{start:l.start.0 as f64,fade:l.fade.0 as f64,target:l.target_percent/100.0}));
                    refresh_resources(&app,c.clone(),false).await;
                    let files=cached_files(&app,&name);
                    let mut rt=app.runtime.lock().await;
                    let PoolState{bags,cursors}=&mut rt.pool_state;
                    selected=if let Some(key)=&requested_file{files.iter().find(|p|volumes::file_key(root,p).as_ref()==Some(key)).map(|p|Sound{file:p.clone(),volume:d.audio.volume/100.0})}else{c.sound(&name,&files,bags,cursors)};
                    if selected.is_some()&&requested_file.is_none(){if let Err(e)=background::save_state(&rt.pool_state,&app.pool_state_path){eprintln!("event history persistence failed: {e}");}}
                    if selected.is_none(){return (StatusCode::NOT_FOUND,Json(json!({"ok":false,"reason":"EMPTY_SOUND_POOL"}))).into_response();}
                }
            }
            if requested_file.is_some()&&selected.is_none(){return StatusCode::NOT_FOUND.into_response();}
            let from_catalog=selected.is_some();
            let Some(sound)=selected.or_else(||app.config.event_sounds.get(&name).cloned()) else{return (StatusCode::NOT_FOUND,Json(json!({"ok":false,"reason":"UNKNOWN_SOUND"}))).into_response()};
            let Ok(root)=tokio::fs::canonicalize(root).await else{return StatusCode::NOT_FOUND.into_response()};
            let Ok(file)=tokio::fs::canonicalize(root.join(&sound.file)).await else{return StatusCode::NOT_FOUND.into_response()};
            if (!from_catalog&&!file.starts_with(&root))||!file.is_file()||!catalog::valid_mp3(&file){return StatusCode::FORBIDDEN.into_response();}
            let mut rt=app.runtime.lock().await;
            if channel==Channel::Main{rt.pending_cross=None;}
            if let Some(level6)=auto_mode{
                let profiles=match load_profiles(&app){Ok(p)=>p,Err(e)=>return (StatusCode::BAD_REQUEST,Json(json!({"ok":false,"reason":e}))).into_response()};
                let current=rt.snap.event_decks.iter().find(|d|d.channel==Channel::Main&&!d.retiring).cloned();
                let pos=current.as_ref().and_then(|d|rt.journal.position(&d.id));
                if level6 {if let Some(g)=profiles.grace(current.as_ref().zip(pos).map(|(d,(p,len))|(d.name.as_str(),p,len)),&name){
                    if let Some((d,early))=current.as_ref().zip(g.early_release.as_ref()){rt.mixer.schedule_release(&d.id,early.cut_delay_ms,early.fade_ms);}
                    rt.pending_cross=Some(PendingCross{name:name.clone(),file,volume:sound.volume,at:Instant::now()+Duration::from_millis(g.cross_start_delay_ms),fade:g.cross_ms,envelope:g.incoming_envelope,late_rule});
                    return Json(json!({"ok":true,"scheduled":true,"name":name,"grace_window_ms":g.total_grace_ms,"cross_start_ms":g.cross_start_delay_ms,"cross_ms":g.cross_ms,"grace_plan":g})).into_response();
                }}
                if let Some((d,(p,_)))=current.as_ref().zip(pos){let plan=profiles.auto(&d.name,&name,p);let id=rt.mixer.handoff(name.clone(),file,sound.volume,plan.cut_delay_ms,plan.fade_ms,plan.incoming_envelope);if let Some(rule)=late_rule{rt.mixer.set_late_rule(&id,rule);}let command_id=rt.journal.register(&id);app.sync_events(&mut rt);app.publish(&rt);return Json(json!({"ok":true,"name":name,"channel":"main","playback_id":id,"command_id":command_id,"plan":plan})).into_response();}
            }
            let id=if let Some((cut,fade,envelope))=handoff{rt.mixer.handoff(name,file,sound.volume,cut,fade,envelope)}else{rt.mixer.play(channel,name,file,sound.volume)};
            if let Some(rule)=late_rule{rt.mixer.set_late_rule(&id,rule);}
            if let Some((ratio,restore))=exception_duck{rt.mixer.set_exception_duck(&id,ratio,restore);}
            let command_id=rt.journal.register(&id);
            app.sync_events(&mut rt);app.publish(&rt);
            Json(json!({"ok":true,"playback_id":id,"channel":channel,"command_id":command_id})).into_response()
    }
}
async fn event_audio(State(app):State<Arc<App>>,RoutePath(id):RoutePath<String>,req:Request)->Response{
    let Some(file)=app.runtime.lock().await.mixer.file(&id) else{return StatusCode::NOT_FOUND.into_response()};
    // Only a server-selected active playback ID can resolve a file. Catalog
    // selections may be explicit absolute paths; never accept a URL file path.
    let Ok(file)=tokio::fs::canonicalize(file).await else{return StatusCode::NOT_FOUND.into_response()};
    if !file.is_file()||!catalog::valid_mp3(&file){return StatusCode::FORBIDDEN.into_response();}
    match ServeFile::new(file).oneshot(req).await{Ok(r)=>r.map(Body::new).into_response(),Err(_)=>StatusCode::INTERNAL_SERVER_ERROR.into_response()}
}
async fn ws(State(app):State<Arc<App>>,headers:HeaderMap,upgrade:WebSocketUpgrade)->Response{
    let expected=format!("http://127.0.0.1:{}",app.port());
    if headers.get("origin").and_then(|v|v.to_str().ok())!=Some(expected.as_str()) {return StatusCode::FORBIDDEN.into_response();}
    upgrade.on_upgrade(move|socket|player_socket(app,socket)).into_response()
}
async fn player_socket(app:Arc<App>,mut socket:WebSocket){
    if !app.obs_on.load(Ordering::Acquire){let _=socket.send(Message::Close(None)).await;return;}
    // Exactly one playback client; control page uses read-only HTTP.
    let Ok(_guard)=app.player.try_lock() else {let _=socket.send(Message::Close(None)).await;return};
    let mut shutdown=app.shutdown.subscribe();
    let mut rx=app.updates.subscribe();
    let connected_port=app.port();
    let first=rx.borrow_and_update().clone();
    if socket.send(Message::Text(serde_json::to_string(&first).unwrap().into())).await.is_err(){return;}
    loop{
        tokio::select!{
            _=shutdown.changed()=>{if *shutdown.borrow(){let _=socket.send(Message::Close(None)).await;break;}},
            update=rx.changed()=>{
                if update.is_err(){break;}
                if connected_port!=app.port()||!app.obs_on.load(Ordering::Acquire){let _=socket.send(Message::Close(None)).await;break;}
                let snap=rx.borrow_and_update().clone();
                if socket.send(Message::Text(serde_json::to_string(&snap).unwrap().into())).await.is_err(){break;}
            }
            msg=socket.recv()=>{
                let s = match msg {
                    Some(Ok(Message::Text(s))) => s,
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Binary(_))) => continue,
                    _ => break,
                };
                let Ok(v)=serde_json::from_str::<Value>(&s) else {continue;};
                if v["action"]=="preview_position"{if let (Some(id),Some(pos),Some(dur),Some(seq))=(v["preview_id"].as_str(),v["position_ms"].as_u64(),v["duration_ms"].as_u64(),v["seek_seq"].as_u64()){preview_position(&app,"obs",id,pos,dur,seq).await;}}else if v["action"]=="preview_ended"{if let Some(id)=v["preview_id"].as_str(){finish_preview(&app,"obs",id).await;}}else if !app.native_ready.load(Ordering::Acquire) {player_report(&app,&v).await;}
            }
        }
    }
}

fn publish_clock(app:&App,rt:&mut Runtime){
 let native=app.native_ready.load(Ordering::Acquire);
 if native!=rt.snap.native_clock||rt.last_sync.elapsed()>=Duration::from_millis(500){
  rt.snap.native_clock=native;rt.last_sync=Instant::now();app.publish(rt);
 }
}
async fn player_report(app:&App,v:&Value){
                if v["action"]=="background_position"{
                  let mut rt=app.runtime.lock().await;
                  if rt.snap.active&&v["epoch"].as_str()==Some(rt.snap.epoch.as_str())&&v["track_id"].as_str()==rt.snap.track_id.as_deref(){
                   if let Some(pos)=v["position_ms"].as_u64().filter(|n|*n<=86_400_000){rt.snap.background_position_ms=pos;if let Some(duration)=v["duration_ms"].as_u64().filter(|n|*n>0&&*n<=86_400_000){rt.snap.background_duration_ms=duration;}publish_clock(app,&mut rt);}
                  }return;
                }
                if v["action"]=="event_position" {
                    let mut rt=app.runtime.lock().await;
                    if v["epoch"].as_str()==Some(rt.snap.epoch.as_str()) {
                        if let (Some(id),Some(pos))=(v["playback_id"].as_str(),v["position_ms"].as_f64()){
                            if let Some(d)=rt.snap.event_decks.iter().find(|d|d.id==id).cloned(){let pos=pos.clamp(0.0,86_400_000.0) as u64;rt.journal.observe(&d,pos,v["duration_ms"].as_u64().unwrap_or(0));rt.snap.playback_positions.insert(id.to_owned(),pos);if let Some(duration)=v["duration_ms"].as_u64().filter(|n|*n>0&&*n<=86_400_000){rt.snap.playback_durations.insert(id.to_owned(),duration);}}
                            let old=rt.snap.event_decks.clone();rt.mixer.position(id,pos);app.sync_events(&mut rt);
                            if old!=rt.snap.event_decks{app.publish(&rt);}else{publish_clock(app,&mut rt);}
                        }
                    }
                    return;
                }
                if v["action"]=="event_ended" || v["action"]=="event_failed" {
                    let mut rt=app.runtime.lock().await;
                    if v["epoch"].as_str()==Some(rt.snap.epoch.as_str()) {if let Some(d)=rt.snap.event_decks.iter().find(|d|Some(d.id.as_str())==v["playback_id"].as_str()).cloned(){if rt.mixer.terminal(&d.id){let state=if v["action"]=="event_failed"{"FAILED"}else if d.retiring{"INTERRUPTED"}else{"ENDED"};rt.journal.emit(state,&d,Some(if state=="ENDED"{"NATURAL_END"}else{"PLAYER_TERMINAL"}),None);app.sync_events(&mut rt);app.publish(&rt);}}}
                    return;
                }
                if v["action"]!="ended" && v["action"]!="failed" {return;}
                let mut rt=app.runtime.lock().await;
                if rt.snap.active && v["epoch"].as_str()==Some(rt.snap.epoch.as_str()) && v["track_id"].as_str().is_some() && v["track_id"].as_str()==rt.snap.track_id.as_deref(){
                    rt.snap.fade_ms=app.config.background.fade_in_ms;
                    if v["action"]=="failed" {
                        rt.snap.track_id=None;
                        rt.snap.track_name=None;rt.snap.background_position_ms=0;
                        rt.next_retry=Instant::now()+Duration::from_secs(5);
                    } else { app.select(&mut rt); }
                    app.publish(&rt);
                }
}
#[derive(Deserialize,Default)]
#[serde(default)]
struct LifecycleQuery{after:u64,wait_ms:u64,epoch:Option<String>}
async fn lifecycle_events(State(app):State<Arc<App>>,Query(q):Query<LifecycleQuery>)->Json<Value>{
 let until=Instant::now()+Duration::from_millis(q.wait_ms.min(30000));
 loop{
  let result={let rt=app.runtime.lock().await;rt.journal.response(&rt.snap.epoch,q.after,q.epoch.as_deref())};
  if result["resync"]==true||result["seq"].as_u64().unwrap_or(0)>q.after||Instant::now()>=until{return Json(result);}
  tokio::time::sleep(Duration::from_millis(100)).await;
 }
}
async fn legacy_status(State(app):State<Arc<App>>,OriginalUri(uri):OriginalUri)->Json<Value>{
 let rt=app.runtime.lock().await;
 let status=|channel:Channel|{
  let d=rt.snap.event_decks.iter().find(|d|d.channel==channel&&!d.retiring);
  let info=d.and_then(|d|rt.journal.position(&d.id));
  let (position,duration)=info.unwrap_or_default();
  json!({"channel":channel,"status":if d.is_some_and(|d|d.paused){"PAUSED"}else if info.is_some(){"PLAYING"}else if d.is_some(){"OPENING"}else{"STOPPED"},"current_sound":d.map(|d|d.name.as_str()),"playback_id":d.map(|d|d.id.as_str()),"position_ms":position,"duration_ms":duration,"player_connected":app.player.try_lock().is_err(),"current_label":d.map(|d|d.name.as_str()),"effective_volume":d.map_or(0.0,|d|d.gain*100.0)})
 };
 Json(match uri.path(){"/api/exception-status"=>status(Channel::Exception),"/api/all-status"=>json!({"main":status(Channel::Main),"exception":status(Channel::Exception)}),_=>status(Channel::Main)})
}
async fn legacy_post(State(app):State<Arc<App>>,mut headers:HeaderMap,OriginalUri(uri):OriginalUri,Json(v):Json<Value>)->Response{
 let origin=format!("http://127.0.0.1:{}",app.port());
 // Native loopback clients do not send Origin. Browser requests must match it.
 if headers.get("origin").is_some_and(|h|h.to_str().ok()!=Some(origin.as_str())){return StatusCode::FORBIDDEN.into_response();}
 headers.insert("origin",origin.parse().unwrap());
 if (app.manual_v3||app.source_config.lock().await.is_some())&&matches!(uri.path(),"/api/play"|"/api/main-play"|"/api/exception-play"|"/api/main-handoff"){return (StatusCode::CONFLICT,Json(json!({"ok":false,"reason":"STANDALONE_RULE_SOURCE_ACTIVE"}))).into_response();}
 let name=v["name"].as_str().unwrap_or("").trim().to_uppercase();
 let cmd=match uri.path(){
  "/api/master-volume"|"/api/sound-volume"=>{let Some(volume)=v["volume"].as_f64()else{return StatusCode::BAD_REQUEST.into_response()};let edit=if uri.path()=="/api/master-volume"{VolumeEdit::Master{volume}}else{VolumeEdit::Event{name,volume}};return change_volume(&app,edit).await;},
  "/api/play"|"/api/main-play"=>EventCommand::Auto{name,level6:false},
  "/api/main-test-play"=>EventCommand::Auto{name,level6:true},
  "/api/exception-play"=>EventCommand::Play{channel:Channel::Exception,name},
  "/api/stop"|"/api/main-stop"=>EventCommand::Stop{channel:Channel::Main},
  "/api/exception-stop"=>EventCommand::Stop{channel:Channel::Exception},
  "/api/main-handoff"=>{
   let envelope=if v["incoming_envelope"].is_object()&&v["incoming_envelope"]["enabled"]!=false{
    let mut e=v["incoming_envelope"].clone();if let Some(obj)=e.as_object_mut(){obj.remove("enabled");}
    match serde_json::from_value::<Envelope>(e){Ok(e)=>Some(e),Err(_)=>return StatusCode::BAD_REQUEST.into_response()}
   }else{None};
   EventCommand::Handoff{name,cut_delay_ms:v["cut_delay_ms"].as_u64().unwrap_or(0),fade_ms:v["fade_ms"].as_u64().unwrap_or(150),envelope}
  },
  "/api/main-schedule-release"=>EventCommand::Release{playback_id:v["playback_id"].as_str().unwrap_or("").into(),cut_delay_ms:v["cut_delay_ms"].as_u64().unwrap_or(0),fade_ms:v["fade_ms"].as_u64().unwrap_or(120)},
  "/api/main-fade-stop"=>{let mut rt=app.runtime.lock().await;rt.pending_cross=None;let id=rt.snap.event_decks.iter().find(|d|d.channel==Channel::Main&&!d.retiring).map(|d|d.id.clone());let ok=id.is_none_or(|id|rt.mixer.schedule_release(&id,0,v["duration_ms"].as_u64().unwrap_or(300).min(10000)));return Json(json!({"ok":ok})).into_response();},
  "/api/pause"|"/api/resume"|"/api/seek"=>{let mut rt=app.runtime.lock().await;let ok=match uri.path(){"/api/pause"=>rt.mixer.pause(true),"/api/resume"=>rt.mixer.pause(false),_=>rt.mixer.seek(v["position_ms"].as_u64().unwrap_or(0))};app.sync_events(&mut rt);app.publish(&rt);return Json(json!({"ok":ok})).into_response();},
  "/api/shutdown"=>{app.shutdown.send_replace(true);return Json(json!({"ok":true})).into_response();},
  "/api/stop-all"=>{let mut rt=app.runtime.lock().await;rt.delayed.keep_session(None);rt.pending_cross=None;rt.mixer.stop(Channel::Main);rt.mixer.stop(Channel::Exception);app.sync_events(&mut rt);app.publish(&rt);return Json(json!({"ok":true})).into_response();},
  _=>return (StatusCode::NOT_IMPLEMENTED,Json(json!({"ok":false,"reason":"PREVIEW_UNSUPPORTED"}))).into_response()
 };
 event_command(State(app),headers,Json(cmd)).await
}

fn main()->Result<(),Box<dyn std::error::Error>>{
 #[cfg(windows)] if !std::env::args_os().any(|a|a=="--config"){return launcher::run();}
 tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(engine_main())
}
async fn engine_main()->Result<(),Box<dyn std::error::Error>>{
    let args:Vec<_>=std::env::args_os().collect();
    let cfg=args.windows(2).find(|w|w[0]=="--config").map(|w|PathBuf::from(&w[1])).ok_or("use --config <path>")?;
    let config=Config::load(&std::fs::canonicalize(cfg)?)?;
    let v3_live=args.iter().any(|x|x=="--v3-live");
    let manual_v3=v3_live||args.iter().any(|x|x=="--manual-v3");
    let store=if manual_v3{let path=config.paths.events_file.clone().ok_or("missing Events.jsonc")?;let root=config.paths.event_root.clone().ok_or("missing event root")?;Some(Store::open_manual(path,root).map_err(|e|format!("Events JSONC: {e}"))?)}else{config.paths.events_file.as_ref().map(|p|Store::open(p.clone())).transpose().map_err(|e|format!("Events JSONC: {e}"))?};

    let port_path=background::sibling_path(&config.paths.shuffle_state,".port.json");
    let preferred=std::fs::read_to_string(&port_path).ok().and_then(|s|serde_json::from_str::<u16>(&s).ok()).filter(|p|*p>=1024&&![8787,2999,config.server.api_manager_port].contains(p)).unwrap_or(config.server.port);
    let (listener,port)=match tokio::net::TcpListener::bind(("127.0.0.1",preferred)).await{Ok(l)=>(l,preferred),Err(_) if preferred!=config.server.port=>(tokio::net::TcpListener::bind(("127.0.0.1",config.server.port)).await?,config.server.port),Err(e)=>return Err(e.into())};
    let (listener_tx,mut listener_rx)=tokio::sync::mpsc::unbounded_channel();
    let snap=Snapshot{epoch:uuid::Uuid::new_v4().to_string(),session:None,track_id:None,track_name:None,category:Category::FullGame,desired_category:Category::FullGame,game_time:None,kill_difference:None,base:if config.source.is_some(){Some(1.0)}else{None},gain:0.0,active:false,fade_ms:0,api_connected:false,event_decks:Vec::new(),playback_positions:BTreeMap::new(),background_position_ms:0,background_duration_ms:0,background_paused:false,background_seek:None,playback_durations:BTreeMap::new(),preview_obs:None,preview_windows:None,native_clock:false,source:None};
    let (updates,_)=watch::channel(snap.clone());
    let (shutdown,mut shutdown_rx)=watch::channel(false);
    let bag=CategoryHistory::load(&config.paths.shuffle_state);
    let bgm_policy_path=background::sibling_path(&config.paths.shuffle_state,".bgm-policy.json");
    let bgm_policy=[bgm_policy_path.clone(),background::sibling_path(&bgm_policy_path,".bak")].iter().find_map(|p|std::fs::read_to_string(p).ok().and_then(|s|serde_json::from_str::<bgm_policy::Policy>(&s).ok()).filter(|p|p.valid())).unwrap_or_default();
    let pool_state_path=background::sibling_path(&config.paths.shuffle_state,".events.json");
    let pool_state=PoolState::load(&pool_state_path);
    let volume_path=background::sibling_path(&config.paths.shuffle_state,".volumes.json");let volumes=Volumes::load(&volume_path);
    let output_path=background::sibling_path(&config.paths.shuffle_state,".output.json");
    let output=std::fs::read_to_string(&output_path).ok().and_then(|s|serde_json::from_str::<OutputSettings>(&s).ok()).unwrap_or_else(||config.output.clone());
    let source_path=background::sibling_path(&config.paths.shuffle_state,".source.json");
    let source_config=std::fs::read_to_string(&source_path).ok().and_then(|s|serde_json::from_str::<game_source::SourceConfig>(&s).ok()).or_else(||config.source.clone());
    let app=Arc::new(App{config,live_port:AtomicU16::new(port),port_path,port_lock:Mutex::new(()),listener_tx,source_path,source_config:Mutex::new(source_config),rules:Mutex::new(rules::Rules::default()),rule_dispatch:Mutex::new(()),pool_state_path,volume_path,appearance_lock:Mutex::new(()),bgm_policy_path,resources:Arc::new(std::sync::Mutex::new(resources::Resources::default())),runtime:Mutex::new(Runtime{snap,bag,bgm_policy,last_config:None,next_retry:Instant::now(),mixer:Mixer::default(),journal:Journal::default(),pending_cross:None,pool_state,volumes,delayed:delayed::Delayed::default(),last_sync:Instant::now(),preview_obs:None,preview_windows:None}),updates,player:Mutex::new(()),shutdown,event_store:Mutex::new(store),manual_v3,v3_live,v3:Mutex::new(v3_runtime::Engine::default()),obs_on:AtomicBool::new(output.obs),native_on:AtomicBool::new(output.native),native_ready:AtomicBool::new(false),output_path,output_lock:Mutex::new(()),native_device:std::sync::Mutex::new(output.device),native_status:std::sync::Mutex::new(String::new())});
    engine_diagnostics::write(&app,"START",json!({"mode":if app.v3_live{"V3_LIVE_PREVIEW"}else if app.manual_v3{"V3_MANUAL"}else{"OFFICIAL_RULES"},"port":port,"api_manager_port":app.config.server.api_manager_port,"native":app.native_on.load(Ordering::Acquire),"obs":app.obs_on.load(Ordering::Acquire)}));
    #[cfg(windows)] {native_audio::spawn(app.clone());native_audio::spawn_preview(app.clone());}
    // Background music depends on game lifecycle, not V3 event-rule readiness.
    tokio::spawn(run_inputs(app.clone()));
    tokio::spawn(run_mixer(app.clone()));
    tokio::spawn(run_resources(app.clone()));
    tokio::spawn(run_delayed(app.clone()));
    let router=Router::new().route("/",get(control)).route("/player",get(player)).route("/api/health",get(health)).route("/api/transport",axum::routing::post(transport_set)).route("/api/listen",axum::routing::post(preview_set)).route("/api/control-model",get(control_model)).route("/api/choose-folder",axum::routing::post(choose_folder)).route("/listen-audio/{id}",get(preview_audio)).route("/api/port",axum::routing::post(port_set)).route("/api/assets",axum::routing::post(asset_set)).route("/api/output",get(output_status).post(output_set)).route("/api/source",get(source_status).post(source_set)).route("/api/volumes",get(get_volumes).post(set_volumes)).route("/api/volumes/live",axum::routing::post(live_volumes)).route("/api/master-volume",axum::routing::post(legacy_post)).route("/api/sound-volume",axum::routing::post(legacy_post)).route("/api/lifecycle-events",get(lifecycle_events)).route("/api/main-status",get(legacy_status)).route("/api/exception-status",get(legacy_status)).route("/api/status",get(legacy_status)).route("/api/all-status",get(legacy_status)).route("/api/play",axum::routing::post(legacy_post)).route("/api/main-play",axum::routing::post(legacy_post)).route("/api/main-test-play",axum::routing::post(legacy_post)).route("/api/exception-play",axum::routing::post(legacy_post)).route("/api/stop",axum::routing::post(legacy_post)).route("/api/main-stop",axum::routing::post(legacy_post)).route("/api/exception-stop",axum::routing::post(legacy_post)).route("/api/main-handoff",axum::routing::post(legacy_post)).route("/api/main-schedule-release",axum::routing::post(legacy_post)).route("/api/main-fade-stop",axum::routing::post(legacy_post)).route("/api/stop-all",axum::routing::post(legacy_post)).route("/api/pause",axum::routing::post(legacy_post)).route("/api/resume",axum::routing::post(legacy_post)).route("/api/seek",axum::routing::post(legacy_post)).route("/api/shutdown",axum::routing::post(legacy_post)).route("/api/background-preview",get(status)).route("/background-audio/{id}",get(audio)).route("/api/preview/events",get(event_catalog).post(event_command)).route("/api/bgm-policy",get(bgm_get).post(bgm_set)).route("/api/appearance",get(appearance_get).post(appearance_set)).route("/api/appearance/upload/{ext}",axum::routing::post(appearance_upload).layer(axum::extract::DefaultBodyLimit::disable())).route("/appearance-media/{id}",get(appearance_media)).route("/api/profiles",get(profiles_get).post(profiles_set)).route("/api/profiles/preview",axum::routing::post(profiles_preview)).route("/api/rules/preview",axum::routing::post(rule_preview)).route("/api/preview/rescan",axum::routing::post(rescan_resources)).route("/api/preview/create-folders",axum::routing::post(create_event_folders)).route("/api/preview/event-document",get(get_event_document).post(save_event_document).layer(axum::extract::DefaultBodyLimit::max(12*1024*1024))).route("/event-audio/{id}",get(event_audio)).route("/ws/background-preview",get(ws)).layer(middleware::from_fn_with_state(app.clone(), local_host)).with_state(app.clone());
    let mut listener=listener;
    loop{
      let current=router.clone();let mut serving=tokio::spawn(async move{axum::serve(listener,current).await});
      tokio::select!{
       result=&mut serving=>{result??;break;},
       next=listener_rx.recv()=>{serving.abort();let _=serving.await;match next{Some(l)=>{listener=l;},None=>break,}},
       _=shutdown_rx.changed()=>{serving.abort();let _=serving.await;break;}
      }
    }
    Ok(())
}

#[cfg(test)]
mod config_tests {
    use super::*;
    #[test]
    fn category_paths_resolve_without_enabling_switches() {
        let root = std::env::temp_dir().join("engine-config");
        let absolute = root.join("absolute");
        let mut paths = CategoryPaths {
            advantage_12: Some(PathBuf::from("music/12")),
            disadvantage_32: Some(absolute.clone()),
            ..Default::default()
        };
        paths.resolve(&root).unwrap();
        assert_eq!(paths.advantage_12, Some(root.join("music/12")));
        assert_eq!(paths.disadvantage_32, Some(absolute));
        assert!(paths.advantage_22.is_none());
        paths.advantage_22 = Some(PathBuf::new());
        assert!(paths.resolve(&root).is_err());
    }
    #[test]
    fn old_config_without_categories_remains_valid() {
        let p: Paths = serde_json::from_value(json!({
            "sound_player_html":"player.html","sound_manager_html":"manager.html",
            "bgm_default":"music","lol_game_cfg":"game.cfg","shuffle_state":"state.json"
        })).unwrap();
        assert!(p.bgm_categories.advantage_12.is_none());
    }
}
