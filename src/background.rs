use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use std::{collections::{HashMap, HashSet}, path::{Path, PathBuf}};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumeScale { Fraction, Percent }

// Explicit scale avoids mistaking a 1% value for 100%.
pub fn music_volume(text: &str, scale: VolumeScale) -> Option<f64> {
    let mut result = None;
    for line in text.lines() {
        let Some((key, raw)) = line.trim().split_once('=') else { continue };
        if !key.trim().eq_ignore_ascii_case("MusicVolume") { continue; }
        let n = raw.trim().parse::<f64>().ok()?;
        let v = match scale { VolumeScale::Fraction => n, VolumeScale::Percent => n / 100.0 };
        if !v.is_finite() || !(0.0..=1.0).contains(&v) { return None; }
        result = Some(v);
    }
    result
}

pub fn background_gain(base: f64, owner: bool, retiring: bool, exception: bool) -> f64 {
    base.clamp(0.0, 1.0) * if owner || retiring || exception { 0.2 } else { 1.0 }
}

pub fn scan_mp3(dir: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        if !item.file_type()?.is_file() { continue; }
        let p = item.path();
        if p.extension().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("mp3")) {
            if let Some(name) = item.file_name().to_str() { names.push(name.to_owned()); }
        }
    }
    names.sort();
    Ok(names)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ShuffleBag {
    remaining: Vec<String>,
    known: Vec<String>,
    last: Option<String>,
}
impl ShuffleBag {
    pub fn next(&mut self, catalog: &[String]) -> Option<String> {
        let allowed: HashSet<&str> = catalog.iter().map(String::as_str).collect();
        self.remaining.retain(|s| allowed.contains(s.as_str()));
        let known: HashSet<&str> = self.known.iter().map(String::as_str).collect();
        let mut added: Vec<String> = catalog.iter().filter(|s| !known.contains(s.as_str())).cloned().collect();
        added.shuffle(&mut rand::thread_rng());
        self.remaining.extend(added);
        self.known = catalog.to_vec();
        if self.remaining.is_empty() {
            self.remaining = catalog.to_vec();
            self.remaining.shuffle(&mut rand::thread_rng());
        }
        if self.remaining.len() > 1 && self.remaining.last() == self.last.as_ref() {
            let last = self.remaining.len() - 1;
            self.remaining.swap(0, last);
        }
        let selected = self.remaining.pop()?;
        self.last = Some(selected.clone());
        Some(selected)
    }
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok())
            .or_else(|| std::fs::read_to_string(backup_path(path)).ok().and_then(|s| serde_json::from_str(&s).ok()))
            .unwrap_or_default()
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        save_state(self, path)
    }
}
pub(crate) fn save_state<T: Serialize>(state: &T, path: &Path) -> std::io::Result<()> {
        if let Some(p) = path.parent().filter(|p| !p.as_os_str().is_empty()) { std::fs::create_dir_all(p)?; }
        let tmp = sibling_path(path, ".tmp");
        if path == tmp || path == backup_path(path) { return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid shuffle state extension")); }
        let backup = backup_path(path);
        let data = serde_json::to_vec(state).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, data)?;
        if path.exists() {
            if backup.exists() { std::fs::remove_file(&backup)?; }
            std::fs::rename(path, &backup)?;
        }
        if let Err(err) = std::fs::rename(&tmp, path) {
            if backup.exists() { let _ = std::fs::rename(&backup, path); }
            return Err(err);
        }
        Ok(())
}

pub(crate) fn sibling_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}
fn backup_path(path: &Path) -> PathBuf { sibling_path(path, ".bak") }

#[derive(Deserialize, Debug)]
pub struct ApiStatus { pub manager: Manager, pub lol: Lol }
#[derive(Deserialize, Debug)]
pub struct Manager { pub instance_id: String }
#[derive(Deserialize, Debug)]
pub struct Lol {
    pub in_game: bool,
    pub session_id: u64,
    pub game_end_event_seen: bool,
    pub reconnect_pending: bool,
    pub game_time: Option<f64>,
}
#[derive(Debug, PartialEq)]
pub enum SessionAction { Hold, Start(String), Stop }
pub fn session_action(status: &ApiStatus, current: Option<&str>) -> SessionAction {
    if status.lol.game_end_event_seen { return SessionAction::Stop; }
    if status.lol.reconnect_pending { return SessionAction::Hold; }
    if !status.lol.in_game { return SessionAction::Stop; }
    // Wait for a valid game clock rather than starting on a loading probe.
    if !status.lol.game_time.is_some_and(|t| t.is_finite() && t >= 0.0) { return SessionAction::Hold; }
    let id = format!("{}:{}", status.manager.instance_id, status.lol.session_id);
    if current == Some(id.as_str()) { SessionAction::Hold } else { SessionAction::Start(id) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn state_sidecars_preserve_full_filename() {
        assert_eq!(backup_path(Path::new("a.json")), PathBuf::from("a.json.bak"));
        assert_ne!(backup_path(Path::new("a.json")), backup_path(Path::new("a.txt")));
        assert_ne!(sibling_path(Path::new("a.json"), ".tmp"), sibling_path(Path::new("a.txt"), ".tmp"));
    }
    #[test] fn volume_is_exact_and_read_only() {
        assert_eq!(music_volume("MasterVolume=1\nMusicVolume=0.75\n", VolumeScale::Fraction), Some(0.75));
        assert_eq!(music_volume("MusicVolume=75", VolumeScale::Percent), Some(0.75));
        assert_eq!(music_volume("MusicVolume=1", VolumeScale::Percent), Some(0.01));
        assert_eq!(music_volume("MusicVolume=NaN", VolumeScale::Fraction), None);
        assert_eq!(music_volume("SfxVolume=1", VolumeScale::Fraction), None);
    }
    #[test] fn duck_does_not_stack() {
        for (a,b,c) in [(true,false,false),(false,true,false),(false,false,true),(true,true,true)] {
            assert!((background_gain(0.75,a,b,c)-0.15).abs()<1e-9);
            assert!((background_gain(0.50,a,b,c)-0.10).abs()<1e-9);
        }
        assert_eq!(background_gain(0.75,false,false,false),0.75);
    }
    #[test] fn shuffle_no_repeat_and_arbitrary_names() {
        let songs = vec!["任意名稱.mp3".into(),"BGM (live).MP3".into(),"曲.mp3".into()];
        let mut bag = ShuffleBag::default();
        let round: Vec<_>=(0..3).map(|_|bag.next(&songs).unwrap()).collect();
        assert_eq!(round.iter().collect::<HashSet<_>>().len(),3);
        let saved = serde_json::to_string(&bag).unwrap();
        let mut restored: ShuffleBag=serde_json::from_str(&saved).unwrap();
        assert_ne!(restored.next(&songs).as_ref(),round.last());
        assert_eq!(restored.next(&[]),None);
    }
    #[test] fn catalog_changes_preserve_unplayed_tracks() {
        let mut bag=ShuffleBag::default();
        let initial=vec!["a.mp3".into(),"b.mp3".into()];
        let first=bag.next(&initial).unwrap();
        let remaining=initial.iter().find(|x| **x!=first).unwrap().clone();
        let changed=vec![remaining.clone(),"new.mp3".into()];
        let played: HashSet<_>=(0..2).map(|_|bag.next(&changed).unwrap()).collect();
        assert_eq!(played,changed.into_iter().collect());
    }
    #[test] fn reconnect_does_not_stop_and_end_wins() {
        let mut s = ApiStatus {manager:Manager{instance_id:"test".into()},lol:Lol{in_game:true,session_id:1,game_end_event_seen:false,reconnect_pending:false,game_time:Some(10.0)}};
        assert_eq!(session_action(&s,None),SessionAction::Start("test:1".into()));
        assert_eq!(session_action(&s,Some("test:1")),SessionAction::Hold);
        s.lol.in_game=false; s.lol.reconnect_pending=true;
        assert_eq!(session_action(&s,Some("test:1")),SessionAction::Hold);
        s.lol.game_end_event_seen=true;
        assert_eq!(session_action(&s,Some("test:1")),SessionAction::Stop);
    }
}

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category { FullGame, Ahead12, Behind12, Ahead22, Behind22, Ahead32, Behind32 }

#[derive(Default, Serialize, Deserialize)]
pub struct CategoryHistory {
    bags: HashMap<Category, ShuffleBag>,
}
impl CategoryHistory {
    pub fn next(&mut self, category: Category, catalog: &[String]) -> Option<String> {
        self.bags.entry(category).or_default().next(catalog)
    }
    pub fn load(path: &Path) -> Self {
        for candidate in [path.to_path_buf(), backup_path(path)] {
            if let Ok(data) = std::fs::read_to_string(candidate) {
                if let Ok(history) = serde_json::from_str::<Self>(&data) { return history; }
                if let Ok(old) = serde_json::from_str::<ShuffleBag>(&data) {
                    return Self { bags: HashMap::from([(Category::FullGame, old)]) };
                }
            }
        }
        Self::default()
    }
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        save_state(self, path)
    }
}
#[cfg(test)]
mod category_tests {
    use super::*;
    #[test]
    fn independent_categories_survive_serialization() {
        let songs = vec!["a.mp3".to_owned(), "b.mp3".to_owned()];
        let mut history = CategoryHistory::default();
        let first = history.next(Category::FullGame, &songs).unwrap();
        for category in [Category::Ahead12, Category::Behind12, Category::Ahead22, Category::Behind22, Category::Ahead32, Category::Behind32] {
            let a = history.next(category, &songs).unwrap();
            assert_ne!(a, history.next(category, &songs).unwrap());
        }
        let mut restored: CategoryHistory = serde_json::from_str(&serde_json::to_string(&history).unwrap()).unwrap();
        assert_ne!(first, restored.next(Category::FullGame, &songs).unwrap());
    }
    #[test]
    fn migrates_existing_full_game_history() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.json");
        let songs = vec!["a.mp3".to_owned(), "b.mp3".to_owned()];
        let mut old = ShuffleBag::default();
        let first = old.next(&songs).unwrap();
        old.save(&path).unwrap();
        let mut history = CategoryHistory::load(&path);
        assert_ne!(first, history.next(Category::FullGame, &songs).unwrap());
        history.save(&path).unwrap();
        assert!(serde_json::from_str::<CategoryHistory>(&std::fs::read_to_string(&path).unwrap()).is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]mod full_game_loop_tests{
 use super::*;
 #[test]fn every_track_once_per_round_and_no_boundary_repeat(){
  let files=vec!["one.mp3".into(),"two.MP3".into(),"three.mp3".into()];let mut bag=ShuffleBag::default();let mut last=None;
  for _ in 0..12{let round:Vec<_>=(0..files.len()).map(|_|bag.next(&files).unwrap()).collect();assert_eq!(round.iter().collect::<HashSet<_>>().len(),files.len());assert!(round.iter().all(|x|files.contains(x)));if let Some(previous)=last{assert_ne!(round[0],previous);}last=round.last().cloned();}
 }
 #[test]fn one_track_repeats_indefinitely(){let mut bag=ShuffleBag::default();let songs=vec!["only.mp3".to_owned()];for _ in 0..10{assert_eq!(bag.next(&songs).as_deref(),Some("only.mp3"));}}
}
