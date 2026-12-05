use serde::{Deserialize, Serialize};
use std::{path::PathBuf,time::{Duration,Instant}};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all="snake_case")]
pub enum Channel { Main, Exception }

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound { pub file: PathBuf, pub volume: f64 }

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope { pub voice_start_ms:u64, pub start_gain_pct:f64, pub pre_voice_gain_pct:f64, pub final_ramp_ms:u64 }
impl Envelope {
    pub fn valid(&self)->bool {
        self.voice_start_ms<=60000 && self.final_ramp_ms<=5000 &&
        (0.0..=100.0).contains(&self.start_gain_pct) &&
        (self.start_gain_pct..=100.0).contains(&self.pre_voice_gain_pct)
    }
    fn gain(&self,pos:f64)->f64 {
        let end=self.voice_start_ms as f64;
        if end==0.0||pos>=end{return 1.0;}
        let ramp=(self.final_ramp_ms as f64).min(end);
        let pivot=end-ramp;
        let a=self.start_gain_pct/100.0;
        let b=self.pre_voice_gain_pct/100.0;
        if pos<pivot && pivot>0.0 {a+(b-a)*(pos/pivot)}
        else if ramp>0.0 {b+(1.0-b)*((pos-pivot)/ramp).clamp(0.0,1.0)}
        else {b}
    }
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeckView {
    pub id:String,pub name:String,pub channel:Channel,pub gain:f64,pub fade_ms:u64,
    pub retiring:bool,
    pub paused:bool,
    pub seek:Option<(u64,u64)>,
}
#[derive(Clone, Copy)]
pub struct Rule{pub start:f64,pub fade:f64,pub target:f64}
fn rule(name:&str)->Option<Rule>{
    let (seconds,target)=match name {
        "SOLO_KILL"|"FEMALE_KILL_01"=>(19.0,0.30),
        "TRIPLE_KILL"=>(8.0,0.30),
        "TURRET_SOLO_TAKEDOWN"|"TURRET_SOLO_TAKEDOWN_FEMALE"=>(16.0,0.30),
        "INHIBITOR_LOST"|"INHIBITOR_LOST_FEMALE"=>(43.0,0.30),
        "INHIBITOR_TAKEDOWN"|"INHIBITOR_TAKEDOWN_FEMALE"=>(38.0,0.30),
        "BARON_AFTER_INHIBITOR_LOST"|"BARON_AFTER_INHIBITOR_LOST_FEMALE"=>(54.0,0.30),
        "CLOSE_GOLD_26M"|"CLOSE_GOLD_26M_FEMALE"=>(7.0,0.30),
        "KILL"=>(18.0,0.45),
        "BARON_WHILE_EVEN_01"=>(26.0,0.30),
        _=>return None,
    };
    Some(Rule{start:seconds*1000.0,fade:2000.0,target})
}
#[derive(Default)]
struct Timeline {started:bool,deferred:bool,offset:Option<f64>}
impl Timeline {
    fn ratio(&mut self,r:Rule,pos:f64,blocked:bool)->f64{
        if pos<=r.start && !self.started{return 1.0;}
        if !self.started{
            if blocked{self.deferred=true;return 1.0;}
            self.started=true;
            if self.deferred{self.offset=Some(pos);}
        }
        let origin=self.offset.unwrap_or(r.start);
        if r.fade<=0.0{return r.target;}
        1.0+(r.target-1.0)*((pos-origin)/r.fade).clamp(0.0,1.0)
    }
}
struct Deck{view:DeckView,file:PathBuf,base:f64,pos:f64,timeline:Timeline,envelope:Option<Envelope>,late_rule:Option<Rule>,timeline_ratio:f64}
struct Retiring{deck:Deck,cut:Instant,finish:Instant,fade_ms:u64}
#[derive(Clone,Copy)]struct Duck{ratio:f64,restore_ms:u64}
impl Default for Duck{fn default()->Self{Self{ratio:0.7,restore_ms:2000}}}
#[derive(Default)]
pub struct Mixer{main:Option<Deck>,exception:Option<Deck>,retiring:Vec<Retiring>,restore:Option<Instant>,duck:Duck,release:Option<(String,Instant,u64)>}
impl Mixer {
    pub fn busy(&self)->bool{self.main.is_some()||self.exception.is_some()||!self.retiring.is_empty()}
    pub fn views(&self)->Vec<DeckView>{
        self.main.iter().chain(self.exception.iter()).chain(self.retiring.iter().map(|r|&r.deck)).map(|d|d.view.clone()).collect()
    }
    pub fn file(&self,id:&str)->Option<PathBuf>{
        self.main.iter().chain(self.exception.iter()).chain(self.retiring.iter().map(|r|&r.deck)).find(|d|d.view.id==id).map(|d|d.file.clone())
    }
    pub fn play(&mut self,channel:Channel,name:String,file:PathBuf,volume:f64)->String{
        self.insert(channel,name,file,volume,None)
    }
    pub fn set_exception_duck(&mut self,id:&str,ratio:f64,restore_ms:u64){if self.exception.as_ref().is_some_and(|d|d.view.id==id){self.duck=Duck{ratio:ratio.clamp(0.0,1.0),restore_ms};self.refresh(Instant::now(),0);}}
    pub fn set_late_rule(&mut self,id:&str,rule:Option<Rule>){if let Some(d)=self.main.as_mut().filter(|d|d.view.id==id){d.late_rule=rule;d.timeline=Timeline::default();self.refresh(Instant::now(),0);}}
    fn insert(&mut self,channel:Channel,name:String,file:PathBuf,volume:f64,envelope:Option<Envelope>)->String{
        let id=uuid::Uuid::new_v4().to_string();
        let name_for_rule=name.clone();
        let deck=Deck{view:DeckView{id:id.clone(),name,channel,gain:volume,fade_ms:0,retiring:false,paused:false,seek:None},file,base:volume,pos:0.0,timeline:Timeline::default(),envelope,late_rule:rule(&name_for_rule),timeline_ratio:1.0};
        match channel{
            Channel::Main=>{self.main=Some(deck);self.refresh(Instant::now(),0);}
            Channel::Exception=>{self.exception=Some(deck);self.duck=Duck::default();self.restore=None;self.refresh(Instant::now(),0);}
        }
        id
    }
    pub fn pause(&mut self,paused:bool)->bool{self.pause_channel(Channel::Main,paused)}
    pub fn seek(&mut self,pos:u64)->bool{self.seek_channel(Channel::Main,pos)}
    pub fn pause_channel(&mut self,ch:Channel,paused:bool)->bool{let deck=match ch{Channel::Main=>&mut self.main,Channel::Exception=>&mut self.exception};if let Some(d)=deck{d.view.paused=paused;true}else{false}}
    pub fn seek_channel(&mut self,ch:Channel,pos:u64)->bool{let deck=match ch{Channel::Main=>&mut self.main,Channel::Exception=>&mut self.exception};if let Some(d)=deck{let n=d.view.seek.map_or(1,|(n,_)|n.saturating_add(1));d.pos=pos as f64;d.view.seek=Some((n,pos));d.timeline=Timeline::default();self.refresh(Instant::now(),0);true}else{false}}
    pub fn timeline_ratio(&self,id:&str)->Option<f64>{self.main.as_ref().filter(|d|d.view.id==id).map(|d|d.timeline_ratio)}
    pub fn cancel_release(&mut self){self.release=None;}
    pub fn schedule_release(&mut self,id:&str,delay:u64,fade:u64)->bool{
        if !self.main.as_ref().is_some_and(|d|d.view.id==id){return false;}
        self.release=Some((id.to_owned(),Instant::now()+Duration::from_millis(delay),fade));true
    }
    pub fn handoff(&mut self,name:String,file:PathBuf,volume:f64,cut_ms:u64,fade_ms:u64,envelope:Option<Envelope>)->String{
        let now=Instant::now();
        if let Some(mut deck)=self.main.take(){
            deck.view.retiring=true;
            let cut=now+Duration::from_millis(cut_ms);
            self.retiring.push(Retiring{deck,cut,finish:cut+Duration::from_millis(fade_ms),fade_ms});
            // Bound concurrent media resources. Keep the newest retiring decks.
            if self.retiring.len()>4{self.retiring.remove(0);}
        }
        let id=self.insert(Channel::Main,name,file,volume,envelope);
        self.tick(now);
        id
    }
    fn refresh(&mut self,now:Instant,fade_ms:u64){
        let exception=self.exception.is_some();
        let restoring=self.restore.map(|start|if self.duck.restore_ms==0{1.0}else{now.saturating_duration_since(start).as_secs_f64()*1000.0/self.duck.restore_ms as f64});
        if restoring.is_some_and(|p|p>=1.0){self.restore=None;}
        if let Some(d)=&mut self.main{
            let blocked=exception||self.restore.is_some();
            let timeline=d.late_rule.map_or(1.0,|r|d.timeline.ratio(r,d.pos,blocked));
            d.timeline_ratio=timeline;
            let ratio=if exception{self.duck.ratio}else if let Some(p)=restoring.filter(|p|*p<1.0){self.duck.ratio+(timeline-self.duck.ratio)*p}else{timeline};
            let safe=d.envelope.map_or(1.0,|e|e.gain(d.pos));
            let next=(d.base*ratio*safe).clamp(0.0,1.0);
            if (d.view.gain-next).abs()>1e-8{d.view.gain=next;d.view.fade_ms=fade_ms;}
        }
    }
    pub fn position(&mut self,id:&str,pos:f64){
        if !pos.is_finite()||pos<0.0{return;}
        if let Some(d)=self.main.as_mut().filter(|d|d.view.id==id){d.pos=pos;}
        self.tick(Instant::now());
    }
    pub fn tick(&mut self,now:Instant){
        if self.release.as_ref().is_some_and(|(_,when,_)|now>=*when){
            if let Some((id,_,fade_ms))=self.release.take(){if self.main.as_ref().is_some_and(|d|d.view.id==id){if let Some(mut deck)=self.main.take(){deck.view.retiring=true;self.retiring.push(Retiring{deck,cut:now,finish:now+Duration::from_millis(fade_ms),fade_ms});}}}
        }
        self.refresh(now,100);
        for r in &mut self.retiring{
            if now>=r.cut&&r.deck.view.gain!=0.0{r.deck.view.gain=0.0;r.deck.view.fade_ms=r.fade_ms;}
        }
        self.retiring.retain(|r|now<r.finish);
    }
    pub fn stop(&mut self,channel:Channel)->bool{
        match channel{
            Channel::Main=>{self.release=None;let changed=self.main.take().is_some()||!self.retiring.is_empty();self.retiring.clear();changed}
            Channel::Exception=>{
                let removed=self.exception.take().is_some();
                if removed{self.restore=Some(Instant::now());self.refresh(Instant::now(),0);}
                removed
            }
        }
    }
    pub fn terminal(&mut self,id:&str)->bool{
        if self.main.as_ref().is_some_and(|d|d.view.id==id){self.main=None;return true;}
        if self.exception.as_ref().is_some_and(|d|d.view.id==id){return self.stop(Channel::Exception);}
        let before=self.retiring.len();self.retiring.retain(|r|r.deck.view.id!=id);before!=self.retiring.len()
    }
}
#[cfg(test)]
mod tests{
    use super::*;
    fn close(a:f64,b:f64){assert!((a-b).abs()<1e-8,"{a} != {b}");}
    #[test]fn timeline_waits_for_entire_exception_restore(){
        let r=rule("SOLO_KILL").unwrap();let mut t=Timeline::default();
        close(t.ratio(r,19001.0,true),1.0);
        close(t.ratio(r,25000.0,true),1.0);
        close(t.ratio(r,26000.0,false),1.0);
        close(t.ratio(r,27000.0,false),0.65);
        close(t.ratio(r,28000.0,false),0.30);
        assert!(rule("SOLO_KILL_02").is_none());
        close(rule("KILL").unwrap().target,0.45);
    }
    #[test]fn overlap_retiring_and_stale_ids(){
        let mut m=Mixer::default();
        let old=m.play(Channel::Main,"SOLO_KILL".into(),"a.mp3".into(),0.8);
        let ex=m.play(Channel::Exception,"EX".into(),"b.mp3".into(),0.5);
        close(m.views()[0].gain,0.56);
        let new=m.handoff("TRIPLE_KILL".into(),"c.mp3".into(),0.6,1000,200,None);
        assert!(m.file(&old).is_some());assert!(m.views().iter().any(|d|d.retiring));
        assert!(m.terminal(&old));assert!(!m.terminal(&old));assert!(m.file(&new).is_some());
        assert!(m.terminal(&ex));assert!(!m.terminal(&ex));
        m.tick(Instant::now()+Duration::from_secs(3));close(m.views()[0].gain,0.6);
        assert!(m.terminal(&new));assert!(!m.busy());
    }
    #[test]fn retiring_fade_and_background_busy(){
        let mut m=Mixer::default();
        let old=m.play(Channel::Main,"A".into(),"a.mp3".into(),0.5);
        let new=m.handoff("B".into(),"b.mp3".into(),0.8,1000,1000,None);
        let now=Instant::now();m.terminal(&new);assert!(m.busy());
        m.tick(now+Duration::from_millis(1100));close(m.views()[0].gain,0.0);assert!(m.file(&old).is_some());
        m.tick(now+Duration::from_millis(2200));assert!(!m.busy());
    }
    #[test]fn configured_late_rule_overrides_legacy(){
        let mut m=Mixer::default();let id=m.play(Channel::Main,"SOLO_KILL".into(),"a.mp3".into(),1.0);
        m.set_late_rule(&id,Some(Rule{start:100.0,fade:100.0,target:0.2}));m.position(&id,200.0);close(m.views()[0].gain,0.2);
        m.set_late_rule(&id,None);close(m.views()[0].gain,1.0);
    }
    #[test]fn configurable_exception(){let mut m=Mixer::default();m.play(Channel::Main,"M".into(),"a.mp3".into(),0.8);let id=m.play(Channel::Exception,"E".into(),"e.mp3".into(),1.0);m.set_exception_duck(&id,0.4,0);close(m.views()[0].gain,0.32);m.terminal(&id);close(m.views()[0].gain,0.8);}
    #[test]fn safe_zone_envelope(){
        let e=Envelope{voice_start_ms:1000,start_gain_pct:8.0,pre_voice_gain_pct:80.0,final_ramp_ms:100};
        assert!(e.valid());close(e.gain(0.0),0.08);close(e.gain(900.0),0.8);close(e.gain(950.0),0.9);close(e.gain(1000.0),1.0);
    }
}
