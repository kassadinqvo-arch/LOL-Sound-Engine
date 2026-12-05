//! Experimental V3 runtime. Explicit CLI opt-in until replay/Windows validation.
use crate::{App,Runtime,Channel,Envelope,Value,json,Duration,Instant,Ordering,Arc,v3_rules::{Dispatcher,Admission},v3_audio::{self,Prepared},v3_context::{self,Extras}};
use std::collections::HashMap;
struct Owner{event:String,key:Option<String>,priority:f64}
struct Pending{event:String,ctx:Value,due:Instant,kind:String,priority:f64}
#[derive(Default)]
pub struct Engine{session:Option<String>,doc:Option<Value>,dispatch:Dispatcher,owners:HashMap<String,Owner>,pending:Option<Pending>,last:Option<Instant>,decision_done:bool,latest:Value}
impl Engine{
 fn context(&mut self,rt:&Runtime,doc:&Value,mut c:Value)->Value{
  let views=rt.mixer.views();self.owners.retain(|id,_|views.iter().any(|v|&v.id==id));
  let main=views.iter().find(|v|v.channel==Channel::Main&&!v.retiring);
  let elder=main.is_some_and(|v|v.name=="ELDER_SPAWN_WARNING")||self.pending.as_ref().is_some_and(|p|p.kind=="elder_timed");
  c["locks"]=json!({"elder_pending_or_active":elder,"baron_pending":self.pending.as_ref().is_some_and(|p|p.kind=="baron_delay"),"level6_pending":self.pending.as_ref().is_some_and(|p|p.kind=="level6_grace")});
  c["exception"]=json!({"busy":views.iter().any(|v|v.channel==Channel::Exception)});
  c["main"]=json!({"active":main.is_some(),"priority":0,"event_id":null,"sound_key":null,"state":"IDLE","position":0,"duration":0,"timeline_ratio":1.0});
  if let Some(v)=main{
   let owner=self.owners.get(&v.id);let pos=rt.journal.position(&v.id);
   c["main"]=json!({"active":true,"event_id":owner.map(|x|x.event.as_str()).unwrap_or(&v.name),"sound_key":owner.and_then(|x|x.key.as_deref()),"playback_id":v.id,"priority":owner.map(|x|x.priority).unwrap_or(7.),"position":pos.map(|p|p.0 as f64/1000.).unwrap_or(0.),"duration":pos.map(|p|p.1 as f64/1000.).unwrap_or(0.),"state":if v.paused{"PAUSED"}else if pos.is_some(){"PLAYING"}else{"OPENING"},"timeline_ratio":rt.mixer.timeline_ratio(&v.id).unwrap_or(1.),"profile":v3_audio::profile(doc,owner.and_then(|x|x.key.as_deref()))});
  }
  c
 }
 fn play(&mut self,app:&App,rt:&mut Runtime,doc:&Value,mut ctx:Value,event:&str,execution:bool)->bool{
  let reject=|reason:&str|{crate::engine_diagnostics::write(app,"REJECT",json!({"event":event,"reason":reason}));false};
  if !app.obs_on.load(Ordering::Acquire)&&!app.native_on.load(Ordering::Acquire){return reject("OUTPUTS_DISABLED");}
  let Some(root)=app.config.paths.event_root.as_ref()else{return false};
  if ctx["player"]["champion_ready"]!=true&&doc["events"][event]["channel"]=="main"&&matches!(event,"KILL"|"FEMALE_KILL"|"SOLO_KILL"){return reject("CHAMPION_UNKNOWN");}
  if event=="KILL"&&ctx["player"]["is_female"]!=false{return reject("CHAMPION_VARIANT");}
  let prepared=match v3_audio::prepare(doc,&ctx,root,event,&rt.pool_state){Ok(v)=>v,Err(_)=>return reject("ASSET_POOL_UNAVAILABLE")};
  let kind=doc["events"][event]["transition"].as_str().unwrap_or("");
  let priority=prepared.priority;
  if prepared.channel==Channel::Exception{
   if rt.mixer.views().iter().any(|v|v.channel==Channel::Exception){return false;}
   let Some((ratio,restore))=v3_audio::exception_duck(doc)else{return false};
   let id=rt.mixer.play(Channel::Exception,prepared.event.clone(),prepared.path.clone(),1.);
   rt.mixer.set_exception_duck(&id,ratio,restore);
   self.accept(app,rt,prepared,id);return true;
  }
  if !execution&&matches!(event,"NEXUS_TURRET_LOST"|"ELDER_SPAWN_WARNING"){
   self.pending=None;rt.mixer.cancel_release();
  }
  ctx=self.context(rt,doc,ctx);
  ctx["incoming"]=json!({"id":event,"priority":priority,"owns_delay_token":execution});
  let admission=crate::v3_rules::admit(doc,&ctx);
  if admission==Admission::Drop{return reject("PRIORITY_OR_LOCK");}
  if !execution&&self.pending.as_ref().is_some_and(|p|p.priority>=priority){return reject("PENDING_HIGHER_OR_EQUAL");}
  let old_id=ctx["main"]["playback_id"].as_str().map(str::to_owned);
  let old_profile=ctx["main"]["profile"].as_object().map(|_|&ctx["main"]["profile"]);
  let old_pos=(ctx["main"]["position"].as_f64().unwrap_or(0.)*1000.) as u64;
  let old_dur=(ctx["main"]["duration"].as_f64().unwrap_or(0.)*1000.) as u64;
  let new_profile=v3_audio::profile(doc,prepared.key.as_deref());
  if !execution&&matches!(kind,"structure_delay"|"baron_delay"|"level6_grace"|"elder_timed"){
   let delay=if kind=="elder_timed"{
    let Some(fade)=crate::expressions::evaluate(doc,&ctx,&doc["timers"][kind]["fade_ms"]).and_then(|v|v.as_u64()).filter(|n|*n<=5000)else{return false};
    if let Some(id)=old_id.as_ref(){if !v3_audio::in_voice(old_profile,old_pos){rt.mixer.schedule_release(id,0,fade);fade}else{0}}else{0}
   }else{
    let Some(sec)=crate::expressions::evaluate(doc,&ctx,&doc["timers"][kind]["delay"]).and_then(|v|v.as_f64()).filter(|v|v.is_finite()&&(0.0..=60.0).contains(v))else{return false};
    (sec*1000.).round() as u64
   };
   if kind=="level6_grace"{if let (Some(id),Some((_,Some((cut,fade)))))=(old_id.as_ref(),v3_audio::level6_grace(doc,old_profile,new_profile.as_ref(),ctx["main"]["state"]=="PLAYING",old_pos,old_dur)){rt.mixer.schedule_release(id,cut,fade);}}
   if delay>0{crate::engine_diagnostics::write(app,"DELAY",json!({"event":event,"delay_ms":delay}));self.pending=Some(Pending{event:event.into(),ctx,due:Instant::now()+Duration::from_millis(delay),kind:kind.into(),priority});return true;}
  }
  self.pending=None;rt.mixer.cancel_release();
  let id=if kind=="elder_timed"{
   let Some(fade)=crate::expressions::evaluate(doc,&ctx,&doc["timers"][kind]["fade_ms"]).and_then(|v|v.as_u64()).filter(|n|*n<=5000)else{return false};
   let e=Envelope{voice_start_ms:fade,start_gain_pct:0.,pre_voice_gain_pct:0.,final_ramp_ms:fade};
   rt.mixer.handoff(prepared.event.clone(),prepared.path.clone(),1.,0,fade,Some(e))
  }else if admission==Admission::Handoff{
   let Some((cut,fade,env))=v3_audio::normal_handoff(doc,old_profile,new_profile.as_ref(),old_pos)else{return false};
   rt.mixer.handoff(prepared.event.clone(),prepared.path.clone(),1.,cut,fade,env)
  }else{rt.mixer.play(Channel::Main,prepared.event.clone(),prepared.path.clone(),1.)};
  rt.mixer.set_late_rule(&id,v3_audio::late_rule(doc,prepared.key.as_deref()));
  self.accept(app,rt,prepared,id);true
 }
 fn accept(&mut self,app:&App,rt:&mut Runtime,p:Prepared,id:String){
  if let Some(b)=p.pool_state.bags.get(&p.namespace){rt.pool_state.bags.insert(p.namespace.clone(),b.clone());}
  if let Some(c)=p.pool_state.cursors.get(&p.namespace){rt.pool_state.cursors.insert(p.namespace.clone(),*c);}
  if let Err(e)=crate::background::save_state(&rt.pool_state,&app.pool_state_path){eprintln!("V3 pool save: {e}");}
  crate::engine_diagnostics::write(app,"PLAY_ACCEPTED",json!({"event":p.event,"priority":p.priority,"channel":if p.channel==Channel::Main{"main"}else{"exception"}}));
  self.owners.insert(id.clone(),Owner{event:p.event,key:p.key,priority:p.priority});
  rt.journal.register(&id);app.sync_events(rt);app.publish(rt);
  crate::engine_diagnostics::write(app,"MIXER",json!({"background_gain":rt.snap.gain,"active_decks":rt.snap.event_decks.len()}));
 }
 fn dispatch(&mut self,app:&App,rt:&mut Runtime,doc:&Value,ctx:Value,session:&str,source:&str,key:Option<&str>,historical:bool){
  let ctx=self.context(rt,doc,ctx);
  let candidates=match self.dispatch.dispatch(doc,ctx.clone(),session,source,key,historical){Ok(v)=>v,Err(_)=>{crate::engine_diagnostics::write(app,"DISPATCH_ERROR",json!({"source":source}));return}};
  if !historical&&doc["dispatch_rules"].get(source).is_some(){crate::engine_diagnostics::write(app,"EVENT",json!({"source":source,"actor_relation":ctx["event"]["actor_relation"],"champion_ready":ctx["player"]["champion_ready"],"candidates":candidates.iter().map(|c|&c.id).collect::<Vec<_>>()}));}
  // Exception attempts precede MAIN; highest matching MAIN wins the same event.
  for c in candidates.iter().filter(|c|c.channel=="exception"){self.play(app,rt,doc,ctx.clone(),&c.id,false);}
  let mut main:Vec<_>=candidates.iter().filter(|c|c.channel=="main").collect();
  main.sort_by(|a,b|crate::v3_rules::priority(doc,&ctx,&b.id).unwrap_or(0.).total_cmp(&crate::v3_rules::priority(doc,&ctx,&a.id).unwrap_or(0.)));
  for c in main{if self.play(app,rt,doc,ctx.clone(),&c.id,false){break;}}
 }
}
pub async fn clear(app:&Arc<App>){let mut v=app.v3.lock().await;let mut rt=app.runtime.lock().await;*v=Engine::default();rt.mixer.stop(Channel::Main);rt.mixer.stop(Channel::Exception);app.sync_events(&mut rt);app.publish(&rt);}
pub async fn observe(app:&Arc<App>,session:&str,data:&Value,status:&crate::background::ApiStatus,extras:Extras){
 let _dispatch=app.rule_dispatch.lock().await;
 let doc={let mut store=app.event_store.lock().await;let Some(s)=store.as_mut()else{return};let d=s.document();if !d["error"].is_null(){return;}d["parsed"].clone()};
 if !crate::rule_inspect::is_v3(&doc){crate::engine_diagnostics::write(app,"RULE_ERROR",json!({"reason":"NOT_V3"}));return;}
 let mut v=app.v3.lock().await;let mut rt=app.runtime.lock().await;
 if rt.snap.session.as_deref()!=Some(session)||!rt.snap.active{return;}
 if v.session.as_deref()!=Some(session)||extras.initial{
  let same=v.session.as_deref()==Some(session);
  if !same{*v=Engine::default();v.session=Some(session.into());}
  if !same{if v.dispatch.reset(&doc,session).is_err(){crate::engine_diagnostics::write(app,"RULE_ERROR",json!({"reason":"INITIAL_STATE_MISSING"}));return;}crate::engine_diagnostics::write(app,"MATCH_START",json!({"events":doc["events"].as_object().map_or(0,|m|m.len())}));}
 }
 if v.doc.as_ref().is_some_and(|old|old!=&doc){v.pending=None;rt.mixer.cancel_release();}
 v.doc=Some(doc.clone());v.last=Some(Instant::now());
 let empty=json!({"EventName":"","EventTime":status.lol.game_time});
 v.latest=v3_context::build(&doc,data,status,Some(&extras.economy),&empty);
 for record in extras.records{
  let raw=&record["event"];let Some(name)=raw["EventName"].as_str()else{continue};
  let historical=record["historical"]==true;
  let key=raw.get("EventID").filter(|v|!v.is_null()).map(|v|v.to_string()).unwrap_or_else(||raw.to_string());
  let ctx=v3_context::build(&doc,data,status,Some(&extras.economy),raw);
  v.dispatch(app,&mut rt,&doc,ctx,session,name,Some(&key),historical);
 }
 let ec=&extras.economy["economy"];
 if !v.decision_done&&ec["target_snapshot_taken"]==true&&ec["level6_ready"]==true{
  let result=ec["level6_trigger"].as_bool();
  if let Some(result)=result{
   v.decision_done=true;
   // Never replay a decision already taken when attaching to a match.
   if !extras.initial&&ec["target_snapshot"]["decision_rule"]==doc["decisions"]["CLOSE_GOLD_26M"]{
    let mut ctx=v.latest.clone();ctx["decision"]=json!({"result":result});
    v.dispatch(app,&mut rt,&doc,ctx,session,"decision.CLOSE_GOLD_26M",None,false);
   }
  }
 }
 let mut ctx=v.latest.clone();ctx["state"]=v.dispatch.state().clone();
 if crate::expressions::evaluate(&doc,&ctx,&doc["timers"]["elder_cycle"]["trigger_when"])==Some(json!(true)){
  v.dispatch(app,&mut rt,&doc,ctx,session,"timer.elder_warning",None,false);
 }
}
pub async fn tick(app:&Arc<App>){
 let mut v=app.v3.lock().await;let mut rt=app.runtime.lock().await;
 if v.session!=rt.snap.session||!rt.snap.active||!rt.snap.api_connected||v.last.is_none_or(|t|t.elapsed()>Duration::from_secs(3)){
  if v.pending.take().is_some(){rt.mixer.cancel_release();}return;
 }
 if v.pending.as_ref().is_some_and(|p|Instant::now()>=p.due){
  if let (Some(p),Some(doc))=(v.pending.take(),v.doc.clone()){
   let mut ctx=p.ctx;ctx["economy"]=v.latest["economy"].clone();
   v.play(app,&mut rt,&doc,ctx,&p.event,true);
  }
 }
}
