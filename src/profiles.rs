use crate::events::Envelope;
use serde::{Deserialize,Serialize};
use std::{collections::BTreeMap,path::Path};
#[derive(Clone,Default,Deserialize,Serialize)]
#[serde(default)]
pub struct Profile {pub voice_start_ms:u64,pub voice_end_ms:u64,pub handoff_window_ms:u64,pub safe_cuts_ms:Vec<u64>,pub level6_grace_enabled:bool,pub level6_grace_window_ms:Option<u64>}
#[derive(Deserialize,Serialize)]
#[serde(default)]
pub struct Profiles {pub sounds:BTreeMap<String,Profile>,pub incoming_safe_zone_start_gain_pct:f64,pub incoming_safe_zone_pre_voice_gain_pct:f64,pub incoming_safe_zone_final_ramp_ms:u64,pub level6_grace_window_ms:u64,pub emergency_fade_ms:u64,pub clean_fade_ms:u64,pub natural_fade_ms:u64,pub safe_cut_fade_ms:u64}
impl Default for Profiles{fn default()->Self{Self{sounds:BTreeMap::new(),incoming_safe_zone_start_gain_pct:8.0,incoming_safe_zone_pre_voice_gain_pct:80.0,incoming_safe_zone_final_ramp_ms:100,level6_grace_window_ms:10000,emergency_fade_ms:150,clean_fade_ms:120,natural_fade_ms:120,safe_cut_fade_ms:120}}}
#[derive(Clone,Serialize)]
pub struct Plan {pub method:&'static str,pub reason:&'static str,pub cut_delay_ms:u64,pub fade_ms:u64,pub incoming_envelope:Option<Envelope>}
#[derive(Clone,Serialize)]
pub struct Grace {pub total_grace_ms:u64,pub cross_start_delay_ms:u64,pub cross_ms:u64,pub early_release:Option<Plan>,pub incoming_envelope:Option<Envelope>}
impl Profiles {
 pub fn validate(&self)->Result<(),String>{
 if self.sounds.len()>512||!(0.0..=100.0).contains(&self.incoming_safe_zone_start_gain_pct)||!(self.incoming_safe_zone_start_gain_pct..=100.0).contains(&self.incoming_safe_zone_pre_voice_gain_pct)||self.incoming_safe_zone_final_ramp_ms>5000||self.level6_grace_window_ms>60000||[self.emergency_fade_ms,self.clean_fade_ms,self.natural_fade_ms,self.safe_cut_fade_ms].iter().any(|v|*v>10000){return Err("invalid global handoff settings".into());}
 for (id,p) in &self.sounds{if id.is_empty()||id.len()>128||!id.bytes().all(|c|c.is_ascii_uppercase()||c.is_ascii_digit()||c==b'_')||p.voice_start_ms>60000||p.voice_end_ms<p.voice_start_ms||p.voice_end_ms>3600000||p.handoff_window_ms>10000||p.level6_grace_window_ms.is_some_and(|v|v>60000)||p.safe_cuts_ms.len()>256||p.safe_cuts_ms.iter().any(|v|*v<p.voice_start_ms||*v>p.voice_end_ms){return Err(format!("invalid handoff profile: {id}"));}}
 Ok(())
 }
 pub fn load(path:Option<&Path>)->Result<Self,String>{match path{None=>Ok(Self::default()),Some(p)=>std::fs::read_to_string(p).map_err(|_|"profile unavailable".into()).and_then(|s|serde_json::from_str(&s).map_err(|_|"invalid profile JSON".into()))}}
 fn profile(&self,name:&str)->Option<Profile>{
  let key=name.trim().to_uppercase();
  let raw=self.sounds.get(&key).or_else(||["SOLO_KILL","NEXUS_TURRET_TAKEDOWN","NEXUS_TURRET_LOST","BARON_WHILE_EVEN"].iter().find_map(|base|{
   let suffix=key.strip_prefix(*base)?.strip_prefix('_')?;
   if !suffix.is_empty()&&suffix.bytes().all(|c|c.is_ascii_digit()){self.sounds.get(*base)}else{None}
  }))?;
  let mut p=raw.clone();p.voice_start_ms=p.voice_start_ms.min(60000);p.voice_end_ms=p.voice_end_ms.max(p.voice_start_ms);p.handoff_window_ms=p.handoff_window_ms.min(10000);
  p.safe_cuts_ms.retain(|c|*c>=p.voice_start_ms&&*c<=p.voice_end_ms);p.safe_cuts_ms.sort_unstable();p.safe_cuts_ms.dedup();Some(p)
 }
 fn envelope(&self,new:Option<&Profile>)->Option<Envelope>{
  let voice=new?.voice_start_ms;if voice==0{return None;}
  let start=self.incoming_safe_zone_start_gain_pct.clamp(0.0,100.0);
  Some(Envelope{voice_start_ms:voice,start_gain_pct:start,pre_voice_gain_pct:self.incoming_safe_zone_pre_voice_gain_pct.clamp(start,100.0),final_ramp_ms:self.incoming_safe_zone_final_ramp_ms.min(5000).min(voice)})
 }
 pub fn auto(&self,old:&str,new:&str,pos:u64)->Plan{
  let old=self.profile(old);let new=self.profile(new);
  let envelope=self.envelope(new.as_ref());
  let mk=|method,reason,cut_delay_ms,fade_ms:u64|Plan{method,reason,cut_delay_ms,fade_ms:fade_ms.min(10000),incoming_envelope:envelope};
  let (Some(o),Some(n))=(old,new)else{return mk("emergency","PROFILE_MISSING",0,self.emergency_fade_ms)};
  if pos<o.voice_start_ms{return mk("clean","OLD_PRE_VOICE",0,self.clean_fade_ms);}
  if pos>=o.voice_end_ms{return mk("clean","OLD_VOICE_FINISHED",0,self.clean_fade_ms);}
  let budget=n.voice_start_ms;
  if budget==0&&n.handoff_window_ms>0{return mk("handoff_window","EXPLICIT_HANDOFF_WINDOW",0,n.handoff_window_ms);}
  let end=o.voice_end_ms-pos;
  if end<=budget{return mk("natural","VOICE_CAN_FINISH",end,self.natural_fade_ms);}
  if let Some(cut)=o.safe_cuts_ms.into_iter().find(|c|*c>pos&&*c-pos<=budget){return mk("safe_cut","FIRST_SAFE_CUT",cut-pos,self.safe_cut_fade_ms);}
  mk("emergency","NO_SAFE_CUT_IN_BUDGET",0,self.emergency_fade_ms)
 }
 pub fn grace(&self,old:Option<(&str,u64,u64)>,new:&str)->Option<Grace>{
  let p=self.sounds.get(&new.trim().to_uppercase())?;
  if !p.level6_grace_enabled{return None;}
  let n=self.profile(new)?;
  let grace=p.level6_grace_window_ms.unwrap_or(self.level6_grace_window_ms).min(60000);
  let cross=if n.voice_start_ms>0{n.voice_start_ms}else{self.emergency_fade_ms}.min(10000);
  let cross=if grace>0{cross.min(grace)}else{cross};
  let start=grace.saturating_sub(cross);
  let early=old.and_then(|(name,pos,duration)|{
   let o=self.profile(name)?;
   if (duration>0&&duration.saturating_sub(pos)<=start)||o.voice_end_ms.saturating_sub(pos)<=start{return None;}
   let cut=o.safe_cuts_ms.into_iter().find(|c|*c>pos)?;
   let delay=cut-pos;let fade=self.safe_cut_fade_ms.min(10000);
   if delay.saturating_add(fade)>start{return None;}
   Some(Plan{method:"level6_grace_safe_cut",reason:"FIRST_SAFE_CUT_IN_GRACE",cut_delay_ms:delay,fade_ms:fade,incoming_envelope:None})
  });
  Some(Grace{total_grace_ms:grace,cross_start_delay_ms:start,cross_ms:cross,early_release:early,incoming_envelope:self.envelope(Some(&n))})
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn first_cut_and_grace(){let p:Profiles=serde_json::from_str(r#"{"sounds":{"SOLO_KILL":{"voice_start_ms":100,"voice_end_ms":20000,"safe_cuts_ms":[7000,3000,5000]},"NEW":{"voice_start_ms":800,"voice_end_ms":2000,"level6_grace_enabled":true}}}"#).unwrap();let a=p.auto("SOLO_KILL_2","NEW",2500);assert_eq!(a.method,"safe_cut");assert_eq!(a.cut_delay_ms,500);let g=p.grace(Some(("SOLO_KILL",2500,30000)),"NEW").unwrap();assert_eq!(g.cross_start_delay_ms,9200);assert_eq!(g.early_release.unwrap().cut_delay_ms,500);}
}
