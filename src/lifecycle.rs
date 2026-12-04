use serde_json::{json,Value};
use std::{collections::{VecDeque,HashMap,HashSet},time::{SystemTime,UNIX_EPOCH}};
use crate::events::DeckView;
#[derive(Default)]pub struct Journal{seq:u64,events:VecDeque<Value>,playing:HashMap<String,(u64,u64)>,command_seq:u64,commands:HashMap<String,u64>,terminal_ids:HashSet<String>,terminal_order:VecDeque<String>}
impl Journal{
 pub fn register(&mut self,id:&str)->u64{if let Some(n)=self.commands.get(id){return *n;}self.command_seq+=1;self.commands.insert(id.to_owned(),self.command_seq);self.command_seq}
 pub fn observe(&mut self,d:&DeckView,pos:u64,duration:u64){
  let first=!self.playing.contains_key(&d.id);
  self.playing.insert(d.id.clone(),(pos,duration));
  if first{self.emit("PLAYING",d,None,None);}
 }
 pub fn position(&self,id:&str)->Option<(u64,u64)>{self.playing.get(id).copied()}
 pub fn emit(&mut self,state:&str,d:&DeckView,reason:Option<&str>,replacement:Option<&str>){
  if self.terminal_ids.contains(&d.id){return;}
  if matches!(state,"ENDED"|"INTERRUPTED"|"FAILED"){self.terminal_ids.insert(d.id.clone());self.terminal_order.push_back(d.id.clone());if self.terminal_order.len()>2048{if let Some(id)=self.terminal_order.pop_front(){self.terminal_ids.remove(&id);}}}
  let (position,duration)=self.position(&d.id).unwrap_or_default();
  let command=self.register(&d.id);
  self.seq+=1;self.events.push_back(json!({"seq":self.seq,"state":state,"channel":d.channel,"name":d.name,"playback_id":d.id,"command_id":command,"reason":reason,"method":if state=="ENDED"{"natural"}else{"preview"},"fade_ms":d.fade_ms,"replaced_by":replacement,"replacement_play_delay_ms":null,"position_ms":position,"duration_ms":duration,"context":null,"wall_time":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()}));
  if self.events.len()>1000{self.events.pop_front();}
  if matches!(state,"ENDED"|"INTERRUPTED"|"FAILED"){self.playing.remove(&d.id);self.commands.remove(&d.id);}
 }
 pub fn response(&self,epoch:&str,after:u64,client:Option<&str>)->Value{
  let resync=client.is_some_and(|c|!c.is_empty()&&c!=epoch)||after>self.seq||self.events.front().and_then(|e|e["seq"].as_u64()).is_some_and(|s|after<s.saturating_sub(1));
  let events:Vec<_>=if resync{vec![]}else{self.events.iter().filter(|e|e["seq"].as_u64().unwrap_or(0)>after).cloned().collect()};
  json!({"ok":true,"epoch":epoch,"seq":self.seq,"resync":resync,"events":events})
 }
}
