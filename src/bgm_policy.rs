//! Category choice uses only actual observed team kill totals; missing data is unknown.
use crate::background::Category;
use serde::{Deserialize,Serialize};
use serde_json::Value;
#[derive(Clone,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Policy{pub enabled:bool,pub thresholds:[u32;3],pub manual:Option<Category>}
impl Default for Policy{fn default()->Self{Self{enabled:false,thresholds:[3,5,8],manual:None}}}
impl Policy{pub fn valid(&self)->bool{self.thresholds.iter().all(|n|(1..=100).contains(n))}}
pub fn differential(d:&Value)->Option<i64>{
 let active=d["activePlayer"]["riotId"].as_str().or_else(||d["activePlayer"]["summonerName"].as_str())?;
 let players=d["allPlayers"].as_array()?;
 let team=players.iter().find(|p|p["riotId"].as_str()==Some(active)||p["summonerName"].as_str()==Some(active))?["team"].as_str()?;
 if !matches!(team,"ORDER"|"CHAOS"){return None;}
 let (mut ally,mut enemy,mut a,mut e)=(0i64,0i64,0,0);
 for p in players{let k=p["scores"]["kills"].as_u64()?;if k>1000{return None;}match p["team"].as_str()?{t if t==team=>{ally+=k as i64;a+=1;}, "ORDER"|"CHAOS"=>{enemy+=k as i64;e+=1;},_=>return None}}
 if a==0||e==0{return None;}Some(ally-enemy)
}
pub fn choose(p:&Policy,clock:Option<f64>,diff:Option<i64>)->Category{
 if let Some(c)=p.manual{return c;}
 if !p.enabled{return Category::FullGame;}
 let Some(t)=clock.filter(|t|t.is_finite())else{return Category::FullGame;};
 let Some(k)=diff else{return Category::FullGame;};
 let (i,a,b)=if t>=1920.{(2,Category::Ahead32,Category::Behind32)}else if t>=1320.{(1,Category::Ahead22,Category::Behind22)}else if t>=720.{(0,Category::Ahead12,Category::Behind12)}else{return Category::FullGame;};
 let threshold=p.thresholds[i] as i64;if k>=threshold{a}else if k<=-threshold{b}else{Category::FullGame}
}
#[cfg(test)]mod tests{use super::*;#[test]fn boundaries(){let mut p=Policy::default();assert_eq!(choose(&p,Some(720.),Some(10)),Category::FullGame);p.enabled=true;assert_eq!(choose(&p,Some(719.),Some(10)),Category::FullGame);assert_eq!(choose(&p,Some(720.),Some(3)),Category::Ahead12);assert_eq!(choose(&p,Some(1320.),Some(-5)),Category::Behind22);assert_eq!(choose(&p,Some(1920.),Some(7)),Category::FullGame);assert_eq!(choose(&p,Some(1920.),Some(8)),Category::Ahead32);assert_eq!(choose(&p,Some(1920.),None),Category::FullGame);}}
