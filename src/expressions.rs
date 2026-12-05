//! Typed JSON expression evaluator for migration rules. No executable code or I/O.
use serde_json::{Value,json};
use crate::rule_inspect::lookup;
pub fn evaluate(doc:&Value,ctx:&Value,expression:&Value)->Option<Value>{eval(doc,ctx,expression,0,&mut 4096)}
pub fn first_match<'a>(doc:&Value,ctx:&Value,rows:&'a [Value])->Option<&'a Value>{
 rows.iter().find(|r|evaluate(doc,ctx,&r["when"]).and_then(|v|v.as_bool())==Some(true))
}
fn finite(v:&Value)->Option<f64>{v.as_f64().filter(|v|v.is_finite())}
fn equal(a:&Value,b:&Value)->bool{if let (Some(a),Some(b))=(finite(a),finite(b)){a==b}else{a==b}}
fn truth(v:&Value)->bool{match v{Value::Null=>false,Value::Bool(v)=>*v,Value::Number(_)=>finite(v).is_some_and(|n|n!=0.),Value::String(v)=>!v.is_empty(),Value::Array(v)=>!v.is_empty(),Value::Object(v)=>!v.is_empty()}}
fn eval(doc:&Value,ctx:&Value,x:&Value,depth:usize,budget:&mut usize)->Option<Value>{
 if depth>48||*budget==0{return None;}*budget-=1;
 if let Some(o)=x.as_object(){
  if o.len()==1{
   if let Some(v)=o.get("literal"){return Some(v.clone());}
   if let Some(v)=o.get("var"){return lookup(ctx,v.as_str()?).cloned();}
   if let Some(v)=o.get("ref"){return eval(doc,ctx,lookup(doc,v.as_str()?)?,depth+1,budget);}
  }
  let op=o.get("op")?.as_str()?;let args=o.get("args")?.as_array()?;
  if op=="and"||op=="or"{
   if args.is_empty(){return None;}let and=op=="and";let mut unknown=false;
   for a in args{match eval(doc,ctx,a,depth+1,budget).and_then(|v|v.as_bool()){Some(b) if b!=and=>return Some(json!(b)),Some(_)=>{},None=>unknown=true}}
   return if unknown{None}else{Some(json!(and))};
  }
  let values:Vec<Value>=args.iter().map(|a|eval(doc,ctx,a,depth+1,budget)).collect::<Option<_>>()?;
  let arity=values.len();let a=values.first().unwrap_or(&Value::Null);let b=values.get(1).unwrap_or(&Value::Null);
  return match (op,arity){
   ("not",1)=>Some(json!(!a.as_bool()?)),
   ("bool",1)=>Some(json!(truth(a))),
   ("eq",2)=>Some(json!(equal(a,b))),
   ("ne",2)|("is_not",2)=>Some(json!(!equal(a,b))),
   ("lt",2)=>Some(json!(finite(a)?<finite(b)?)),("le",2)=>Some(json!(finite(a)?<=finite(b)?)),("gt",2)=>Some(json!(finite(a)?>finite(b)?)),("ge",2)=>Some(json!(finite(a)?>=finite(b)?)),
   ("add",2)|("sub",2)=>{let n=if op=="add"{finite(a)?+finite(b)?}else{finite(a)?-finite(b)?};n.is_finite().then(||json!(n))},
   ("abs",1)=>Some(json!(finite(a)?.abs())),
   ("len",1)=>Some(json!(match a{Value::Array(v)=>v.len(),Value::Object(v)=>v.len(),Value::String(v)=>v.chars().count(),_=>return None})),
   ("get",2)=>match a{Value::Object(o)=>o.get(b.as_str()?).cloned(),Value::Array(v)=>v.get(usize::try_from(b.as_u64()?).ok()?).cloned(),_=>None},
   ("in",2)=>Some(json!(match b{Value::Array(v)=>v.iter().any(|x|equal(a,x)),Value::String(v)=>v.contains(a.as_str()?),Value::Object(v)=>v.contains_key(a.as_str()?),_=>return None})),
   ("contains_any",2)=>{let list=b.as_array()?;match a{Value::String(s)=>{let tokens:Option<Vec<_>>=list.iter().map(Value::as_str).collect();Some(json!(tokens?.iter().any(|v|s.contains(*v))))},Value::Array(v)=>Some(json!(list.iter().any(|x|v.iter().any(|y|equal(x,y))))),_=>None}},
   ("regex",2)=>{let pattern=b.as_str()?;if pattern.len()>4096{return None;}Some(json!(regex::RegexBuilder::new(pattern).size_limit(1024*1024).build().ok()?.is_match(a.as_str()?)))},
   ("array",_)=>Some(Value::Array(values)),
   _=>None
  };
 }
 if let Some(a)=x.as_array(){return Some(Value::Array(a.iter().map(|v|eval(doc,ctx,v,depth+1,budget)).collect::<Option<_>>()?));}
 Some(x.clone())
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn reference_arithmetic_and_unknown(){let doc=json!({"threshold":1500,"times":{"early.value":26.0}});let ctx=json!({"a":4500,"b":3000,"null":null});let rule=json!({"op":"le","args":[{"op":"abs","args":[{"op":"sub","args":[{"var":"a"},{"var":"b"}]}]},{"ref":"threshold"}]});assert_eq!(evaluate(&doc,&ctx,&rule),Some(json!(true)));assert_eq!(evaluate(&doc,&ctx,&json!({"op":"not","args":[{"var":"missing"}]})),None);assert_eq!(evaluate(&doc,&ctx,&json!({"op":"is_not","args":[{"var":"null"},{"literal":null}]})),Some(json!(false)));assert_eq!(evaluate(&doc,&ctx,&json!({"ref":"times.early.value"})),Some(json!(26.0)));}
 #[test]fn three_valued_logic(){let d=json!({});for (op,x,expected) in [("and",false,Some(json!(false))),("or",true,Some(json!(true))),("and",true,None),("or",false,None)]{assert_eq!(evaluate(&d,&d,&json!({"op":op,"args":[{"var":"missing"},x]})),expected);}}
 #[test]fn structure_and_array(){let ctx=json!({"tower":"Turret_TChaos_L1_P2","assisters":[]});let rule=json!({"op":"and","args":[{"op":"contains_any","args":[{"var":"tower"},["P2"]]},{"op":"eq","args":[{"op":"len","args":[{"var":"assisters"}]},0]}]});assert_eq!(evaluate(&json!({}),&ctx,&rule),Some(json!(true)));}
}
