//! Replace only the selected JSONC object property, preserving all other text.
use serde_json::Value;
#[derive(Default)]struct Node{start:usize,end:usize,fields:std::collections::HashMap<String,Node>}
struct Parser<'a>{s:&'a str,i:usize}
impl Parser<'_>{
 fn ws(&mut self)->Result<(),String>{let b=self.s.as_bytes();loop{while b.get(self.i).is_some_and(|c|c.is_ascii_whitespace()){self.i+=1;}if b.get(self.i..self.i+2)==Some(b"//"){while self.i<b.len()&&b[self.i]!=b'\n'{self.i+=1;}}else if b.get(self.i..self.i+2)==Some(b"/*"){let n=self.s[self.i+2..].find("*/").ok_or("unclosed comment")?;self.i+=n+4;}else{return Ok(());}}}
 fn string(&mut self)->Result<String,String>{let b=self.s.as_bytes();let start=self.i;self.i+=1;while self.i<b.len(){let c=b[self.i];self.i+=1;if c==b'\\'{self.i+=1;}else if c==b'"'{return serde_json::from_str(&self.s[start..self.i]).map_err(|e|e.to_string());}}Err("unterminated string".into())}
 fn take(&mut self,c:u8)->Result<(),String>{self.ws()?;if self.s.as_bytes().get(self.i)!=Some(&c){return Err("invalid JSONC token".into());}self.i+=1;Ok(())}
 fn node(&mut self,depth:usize)->Result<Node,String>{if depth>128{return Err("nested document".into());}self.ws()?;let start=self.i;let mut fields=std::collections::HashMap::new();match self.s.as_bytes().get(self.i).copied(){
 Some(b'{')=>{self.i+=1;self.ws()?;if self.s.as_bytes().get(self.i)!=Some(&b'}'){loop{self.ws()?;if self.s.as_bytes().get(self.i)!=Some(&b'"'){return Err("invalid key".into());}let key=self.string()?;self.take(b':')?;let value=self.node(depth+1)?;if fields.insert(key,value).is_some(){return Err("duplicate key".into());}self.ws()?;if self.s.as_bytes().get(self.i)==Some(&b','){self.i+=1;}else{break;}}}self.take(b'}')?;},
 Some(b'[')=>{self.i+=1;self.ws()?;if self.s.as_bytes().get(self.i)!=Some(&b']'){loop{let child=self.node(depth+1)?;fields.insert(fields.len().to_string(),child);self.ws()?;if self.s.as_bytes().get(self.i)==Some(&b','){self.i+=1;}else{break;}}}self.take(b']')?;},
 Some(b'"')=>{self.string()?;},Some(_)=>{while self.s.as_bytes().get(self.i).is_some_and(|c|!c.is_ascii_whitespace()&&!matches!(*c,b','|b'}'|b']'|b'/')){self.i+=1;}if self.i==start{return Err("invalid value".into());}},None=>return Err("unexpected EOF".into())}
 Ok(Node{start,end:self.i,fields})
 }
}
pub fn audio(raw:&str,id:&str,audio:&Value)->Result<String,String>{crate::catalog::parse_jsonc(raw)?;let mut p=Parser{s:raw,i:if raw.starts_with('\u{feff}'){3}else{0}};let root=p.node(0)?;let n=root.fields.get("events").and_then(|x|x.fields.get(id)).and_then(|x|x.fields.get("audio")).ok_or("unknown event audio")?;let body=serde_json::to_string_pretty(audio).map_err(|e|e.to_string())?;Ok(format!("{}{}{}",&raw[..n.start],body,&raw[n.end..]))}
#[cfg(test)]mod tests{#[test]fn comments_elsewhere(){let raw=r#"{"events":{"A":{"audio":{"mode":"files"}},/* keep */"B":{"audio":{"mode":"files"}}}}"#;let n=super::audio(raw,"A",&serde_json::json!({"mode":"folder","folder_path":"音效"})).unwrap();assert!(n.contains("/* keep */"));assert_eq!(crate::catalog::parse_jsonc(&n).unwrap()["events"]["A"]["audio"]["mode"],"folder");}}

// Apply changed leaf values only. Unchanged values, comments, key order and
// unknown properties remain as authored. Insert missing object keys in place.
pub(crate) fn merge_value(raw:&str,path:&[String],value:&Value)->Result<String,String>{
 let parsed=crate::catalog::parse_jsonc(raw)?;
 let current=path.iter().try_fold(&parsed,|v,k|v.get(k));
 if current==Some(value){return Ok(raw.to_owned());}
 if let (Some(Value::Object(_)),Value::Object(map))=(current,value){
  let mut out=raw.to_owned();for (k,v) in map{let mut next=path.to_vec();next.push(k.clone());out=merge_value(&out,&next,v)?;}return Ok(out);
 }
 let mut p=Parser{s:raw,i:if raw.starts_with('\u{feff}'){3}else{0}};let root=p.node(0)?;
 let node=path.iter().try_fold(&root,|v,k|v.fields.get(k));
 let body=serde_json::to_string_pretty(value).map_err(|e|e.to_string())?;
 if let Some(n)=node{return Ok(format!("{}{}{}",&raw[..n.start],body,&raw[n.end..]));}
 let (key,parent)=path.split_last().ok_or("missing root")?;
 let n=parent.iter().try_fold(&root,|v,k|v.fields.get(k)).ok_or("missing parent")?;
 let end=n.end.checked_sub(1).ok_or("invalid parent")?;
 if raw.as_bytes().get(end)!=Some(&b'}'){return Err("parent is not an object".into());}
 let sep=if n.fields.is_empty(){""}else{","};let key=serde_json::to_string(key).map_err(|e|e.to_string())?;
 Ok(format!("{}{sep}\n  {key}: {body}\n{}",&raw[..end],&raw[end..]))
}
pub fn save_settings(path:&std::path::Path,value:&Value)->Result<(),String>{
 use std::{fs,io::Write};
 let old=match fs::read_to_string(path){Ok(raw)=>Some(raw),Err(e)if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(e.to_string())};
 let out=if let Some(raw)=&old{merge_value(raw,&[],value)?}else{serde_json::to_string_pretty(value).map_err(|e|e.to_string())?};
 if old.as_ref()==Some(&out){return Ok(());}
 crate::catalog::parse_jsonc(&out)?;
 let tmp=crate::background::sibling_path(path,&format!(".{}.tmp",uuid::Uuid::new_v4()));
 let result=(||->std::io::Result<()>{let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;f.write_all(out.as_bytes())?;f.sync_all()?;drop(f);if let Some(raw)=&old{fs::write(crate::background::sibling_path(path,".bak"),raw)?;}fs::rename(&tmp,path)})();
 if result.is_err(){let _=fs::remove_file(tmp);}result.map_err(|e|e.to_string())
}
#[cfg(test)]mod setting_tests{use super::*;#[test]fn settings_keep_comments_and_insert(){let raw="{// root\n\"paths\":{\"event_root\":\"A\" /* folder */}, // keep\n\"server\":{\"port\":18787}}";let out=merge_value(raw,&[],&serde_json::json!({"paths":{"event_root":"B","bgm_default":"C"},"server":{"port":18787},"launcher":{"theme":"dark"}})).unwrap();assert!(out.contains("/* folder */"));assert!(out.contains("// keep"));assert_eq!(crate::catalog::parse_jsonc(&out).unwrap()["paths"]["bgm_default"],"C");}}

pub fn insert_event(raw:&str,id:&str,rule:&Value)->Result<String,String>{let parsed=crate::catalog::parse_jsonc(raw)?;if parsed["events"].get(id).is_some(){return Err("event ID exists".into());}merge_value(raw,&["events".into(),id.into()],rule)}

 // Replace existing scalar leaves, including array elements. The caller must
 // supply schema-approved paths; unrelated bytes (including comments) survive.
 pub(crate) fn replace_leaves(raw:&str,edits:&[(Vec<String>,Value)])->Result<String,String>{
  let parsed=crate::catalog::parse_jsonc(raw)?;
  let mut p=Parser{s:raw,i:if raw.starts_with('\u{feff}'){3}else{0}};let tree=p.node(0)?;
  let mut spans=Vec::new();let mut expected=parsed;
  for (path,value) in edits{
   let n=path.iter().try_fold(&tree,|n,k|n.fields.get(k)).ok_or("missing JSONC leaf")?;
   let mut at=&mut expected;
   for k in path{at=match at{Value::Array(a)=>a.get_mut(k.parse::<usize>().map_err(|_|"invalid array index")?),Value::Object(o)=>o.get_mut(k),_=>None}.ok_or("missing JSONC value")?;}
   if !at.is_string()||!value.is_string(){return Err("path edit must replace a string".into());}
   *at=value.clone();spans.push((n.start,n.end,serde_json::to_string(value).map_err(|e|e.to_string())?));
  }
  spans.sort_by_key(|x|std::cmp::Reverse(x.0));let mut out=raw.to_owned();let mut end=raw.len();
  for (a,b,s) in spans{if b>end||a>b{return Err("overlapping JSONC edits".into());}out.replace_range(a..b,&s);end=a;}
  if crate::catalog::parse_jsonc(&out)?!=expected{return Err("unexpected JSONC change".into());}Ok(out)
 }
