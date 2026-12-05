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
 Some(b'[')=>{self.i+=1;self.ws()?;if self.s.as_bytes().get(self.i)!=Some(&b']'){loop{self.node(depth+1)?;self.ws()?;if self.s.as_bytes().get(self.i)==Some(&b','){self.i+=1;}else{break;}}}self.take(b']')?;},
 Some(b'"')=>{self.string()?;},Some(_)=>{while self.s.as_bytes().get(self.i).is_some_and(|c|!c.is_ascii_whitespace()&&!matches!(*c,b','|b'}'|b']'|b'/')){self.i+=1;}if self.i==start{return Err("invalid value".into());}},None=>return Err("unexpected EOF".into())}
 Ok(Node{start,end:self.i,fields})
 }
}
pub fn audio(raw:&str,id:&str,audio:&Value)->Result<String,String>{crate::catalog::parse_jsonc(raw)?;let mut p=Parser{s:raw,i:if raw.starts_with('\u{feff}'){3}else{0}};let root=p.node(0)?;let n=root.fields.get("events").and_then(|x|x.fields.get(id)).and_then(|x|x.fields.get("audio")).ok_or("unknown event audio")?;let body=serde_json::to_string_pretty(audio).map_err(|e|e.to_string())?;Ok(format!("{}{}{}",&raw[..n.start],body,&raw[n.end..]))}
#[cfg(test)]mod tests{#[test]fn comments_elsewhere(){let raw=r#"{"events":{"A":{"audio":{"mode":"files"}},/* keep */"B":{"audio":{"mode":"files"}}}}"#;let n=super::audio(raw,"A",&serde_json::json!({"mode":"folder","folder_path":"音效"})).unwrap();assert!(n.contains("/* keep */"));assert_eq!(crate::catalog::parse_jsonc(&n).unwrap()["events"]["A"]["audio"]["mode"],"folder");}}
