use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all="snake_case")]
pub enum Channel { Main, Exception }

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound { pub file: PathBuf, pub volume: f64 }

#[derive(Clone, Serialize, Debug)]
pub struct DeckView {
    pub id: String,
    pub name: String,
    pub channel: Channel,
    pub gain: f64,
    pub fade_ms: u64,
}
struct Deck { view: DeckView, file: PathBuf, base: f64 }

#[derive(Default)]
pub struct Mixer { main: Option<Deck>, exception: Option<Deck> }
impl Mixer {
    pub fn busy(&self) -> bool { self.main.is_some() || self.exception.is_some() }
    pub fn views(&self) -> Vec<DeckView> {
        self.main.iter().chain(self.exception.iter()).map(|d| d.view.clone()).collect()
    }
    pub fn file(&self,id:&str) -> Option<PathBuf> {
        self.main.iter().chain(self.exception.iter()).find(|d|d.view.id==id).map(|d|d.file.clone())
    }
    pub fn play(&mut self, channel:Channel, name:String, file:PathBuf, volume:f64)->String {
        let id=uuid::Uuid::new_v4().to_string();
        let deck=Deck{view:DeckView{id:id.clone(),name,channel,gain:volume,fade_ms:0},file,base:volume};
        match channel {
            Channel::Main=>{self.main=Some(deck);self.main_gain(0);}
            Channel::Exception=>{self.exception=Some(deck);self.main_gain(0);}
        }
        id
    }
    fn main_gain(&mut self,fade_ms:u64) {
        let ratio=if self.exception.is_some(){0.7}else{1.0};
        if let Some(d)=&mut self.main {
            let next=d.base*ratio;
            if d.view.gain!=next {d.view.gain=next;d.view.fade_ms=fade_ms;}
        }
    }
    pub fn stop(&mut self,channel:Channel)->bool {
        match channel {
            Channel::Main=>self.main.take().is_some(),
            Channel::Exception=>{
                let removed=self.exception.take().is_some();
                if removed {self.main_gain(2000);}
                removed
            }
        }
    }
    pub fn terminal(&mut self,id:&str)->bool {
        if self.main.as_ref().is_some_and(|d|d.view.id==id){return self.stop(Channel::Main);}
        if self.exception.as_ref().is_some_and(|d|d.view.id==id){return self.stop(Channel::Exception);}
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn main_exception_overlap_replacement_and_restore() {
        let mut m=Mixer::default();
        let old=m.play(Channel::Main,"first".into(),"test.mp3".into(),0.8);
        let ex=m.play(Channel::Exception,"exception".into(),"test.mp3".into(),0.5);
        assert!((m.views()[0].gain-0.56).abs()<1e-9);
        assert_eq!(m.views()[1].gain,0.5);
        let next=m.play(Channel::Main,"second".into(),"test.mp3".into(),0.6);
        assert!(!m.terminal(&old));
        assert!(m.file(&old).is_none());
        assert!((m.views()[0].gain-0.42).abs()<1e-9);
        assert!(m.terminal(&ex));
        assert!(!m.terminal(&ex));
        assert_eq!(m.views()[0].gain,0.6);
        assert_eq!(m.views()[0].fade_ms,2000);
        assert!(m.busy());
        assert!(m.terminal(&next));
        assert!(!m.busy());
    }
}
