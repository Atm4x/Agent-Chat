use crate::environment::VarRead;
use crate::dsl::{RuntimeValue, Vars};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OptionCard {
    pub id: String,
    pub title: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub image: Option<String>,
    #[serde(default)] pub disabled: bool,
}
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Layout { #[default] List, Grid }
#[derive(Clone, Debug, Deserialize)]
#[serde(tag="mode", rename_all="snake_case", deny_unknown_fields)]
pub enum Binding {
    Single { var: String },
    Multiple { vars: BTreeMap<String,String>, #[serde(default="one")] min: usize, max: usize },
}
fn one()->usize{1}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceSpec {
    pub id: String,
    pub title: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub layout: Layout,
    pub binding: Binding,
    pub options: Vec<OptionCard>,
    #[serde(default)] pub submit_label: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id:String,
    pub prompt:String,
    pub options:Vec<OptionCard>,
    pub correct:Vec<String>,
    #[serde(default)] pub multiple:bool,
    #[serde(default)] pub explanation:String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuizSpec { pub title:String, pub questions:Vec<Question> }
fn id(s:&str)->bool{!s.is_empty()&&s.len()<=64&&s.chars().all(|c|c.is_ascii_alphanumeric()||c=='_'||c=='-')}
fn options_valid(opts:&[OptionCard])->Result<(),String>{
    let mut ids=BTreeSet::new();
    if !(2..=8).contains(&opts.len())||opts.iter().any(|o|!id(&o.id)||!ids.insert(&o.id)||o.title.trim().is_empty()||o.title.len()>240||o.description.len()>1024||o.image.as_ref().is_some_and(|s|s.len()>24000||!(["data:image/png;base64,","data:image/jpeg;base64,","data:image/webp;base64,"].iter().any(|p|s.starts_with(p))))) {return Err("Invalid choice options".into());}
    Ok(())
}
impl ChoiceSpec {
    pub fn validate(&self,state:&Vars)->Result<(),String>{
        options_valid(&self.options)?;
        if !id(&self.id)||self.title.trim().is_empty()||self.title.len()>240||self.description.len()>1024||self.submit_label.as_ref().is_some_and(|s|s.trim().is_empty()||s.len()>100){return Err("Invalid choice metadata".into());}
        let active=self.options.iter().filter(|o|!o.disabled).count();
        match &self.binding {
            Binding::Single{var}=>match state.get(var){Some(RuntimeValue::Text(s)) if s.is_empty()||self.options.iter().any(|o|!o.disabled&&o.id==*s)=>{},_=>return Err("Choice requires writable text state with a valid initial option or empty string".into())},
            Binding::Multiple{vars,min,max}=>{
                let names:BTreeSet<_>=vars.values().collect();
                if *min>*max||*max==0||*max>active||vars.len()!=self.options.len()||names.len()!=vars.len()||self.options.iter().any(|o|!matches!(vars.get(&o.id).and_then(|v|state.get(v)),Some(RuntimeValue::Bool(b)) if !o.disabled||!*b)){return Err("Invalid multiple choice binding".into());}
                if self.selected(state).len()>*max{return Err("Initial selection exceeds maximum".into());}
            }
        }
        if active==0{return Err("Choice has no enabled options".into());}
        Ok(())
    }
    pub fn selected(&self,vars:&dyn VarRead)->BTreeSet<String>{
        self.options.iter().filter(|o|!o.disabled&&match &self.binding {Binding::Single{var}=>matches!(vars.get(var),Some(RuntimeValue::Text(s)) if s==&o.id),Binding::Multiple{vars:map,..}=>map.get(&o.id).and_then(|v|vars.get(v)).and_then(RuntimeValue::boolean)==Some(true)}).map(|o|o.id.clone()).collect()
    }
    pub fn limits(&self)->(usize,usize){match &self.binding{Binding::Single{..}=>(1,1),Binding::Multiple{min,max,..}=>(*min,*max)}}
    pub fn change(&self,option:&str,vars:&dyn VarRead)->Option<(String,RuntimeValue)>{
        if !self.options.iter().any(|o|o.id==option&&!o.disabled){return None;}
        let selected=self.selected(vars);
        match &self.binding {Binding::Single{var}=>Some((var.clone(),RuntimeValue::Text(option.into()))),Binding::Multiple{vars:map,max,..}=>{let old=selected.contains(option);if !old&&selected.len()>=*max{return None;}Some((map.get(option)?.clone(),RuntimeValue::Bool(!old)))}}
    }
    pub fn payload(&self,vars:&dyn VarRead)->Option<String>{
        let selected=self.selected(vars);let (min,max)=self.limits();
        if !(min..=max).contains(&selected.len()){return None;}
        Some(serde_json::json!({"kind":"choice_response","choice_id":self.id,"selected":self.options.iter().filter(|o|selected.contains(&o.id)).map(|o|&o.id).collect::<Vec<_>>()}).to_string())
    }
}
impl QuizSpec {
    pub fn validate(&self)->Result<(),String>{
        let mut ids=BTreeSet::new();
        if self.title.trim().is_empty()||self.title.len()>240||!(1..=12).contains(&self.questions.len()){return Err("Invalid quiz size".into());}
        for q in &self.questions {
            options_valid(&q.options)?;
            let correct:BTreeSet<_>=q.correct.iter().collect();
            if !id(&q.id)||!ids.insert(&q.id)||q.prompt.trim().is_empty()||q.prompt.len()>1024||q.explanation.len()>2048||q.options.iter().any(|o|o.disabled)||correct.len()!=q.correct.len()||correct.is_empty()||(!q.multiple&&correct.len()!=1)||correct.iter().any(|i|!q.options.iter().any(|o|&o.id==*i)){return Err("Invalid quiz question or answer key".into());}
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct QuizState { pub page:usize, pub answers:BTreeMap<String,BTreeSet<String>>, pub graded:bool }
impl QuizState {
    pub fn pick(&mut self,q:&Question,option:&str){
        if self.graded||!q.options.iter().any(|o|o.id==option){return;}
        let chosen=self.answers.entry(q.id.clone()).or_default();
        if q.multiple {if !chosen.remove(option){chosen.insert(option.into());}}else{chosen.clear();chosen.insert(option.into());}
    }
    pub fn complete(&self,spec:&QuizSpec)->bool{spec.questions.iter().all(|q|self.answers.get(&q.id).is_some_and(|a|!a.is_empty()))}
    pub fn correct(&self,q:&Question)->bool{self.answers.get(&q.id).is_some_and(|a|a.len()==q.correct.len()&&q.correct.iter().all(|id|a.contains(id)))}
    pub fn grade(&mut self,spec:&QuizSpec){if self.complete(spec){self.graded=true;self.page=0;}}
    pub fn score(&self,spec:&QuizSpec)->usize{spec.questions.iter().filter(|q|self.correct(q)).count()}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoiceResponse { kind:String, choice_id:String, selected:Vec<String> }
pub fn response_summary(message:&str)->Option<(String,String)> {
    if message.len()>2048{return None;}
    let r:ChoiceResponse=serde_json::from_str(message).ok()?;
    if r.kind!="choice_response"||!id(&r.choice_id)||r.selected.len()>8||r.selected.iter().any(|s|!id(s))||r.selected.iter().collect::<BTreeSet<_>>().len()!=r.selected.len(){return None;}
    Some((r.choice_id,if r.selected.is_empty(){"None selected".into()}else{r.selected.join(", ")}))
}
#[cfg(test)]
mod tests {
 use super::*;
 fn spec()->ChoiceSpec{serde_json::from_str(r#"{"id":"pick","title":"Pick","binding":{"mode":"multiple","vars":{"a":"a","b":"b","c":"c"},"min":1,"max":2},"options":[{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"c","title":"C"}]}"#).unwrap()}
 #[test]fn selection_limits_and_payload(){let c=spec();let mut v=Vars::from([("a".into(),RuntimeValue::Bool(false)),("b".into(),RuntimeValue::Bool(false)),("c".into(),RuntimeValue::Bool(false))]);c.validate(&v).unwrap();assert!(c.payload(&v).is_none());for id in ["a","c"]{let(k,x)=c.change(id,&v).unwrap();v.insert(k,x);}assert!(c.change("b",&v).is_none());assert_eq!(serde_json::from_str::<serde_json::Value>(&c.payload(&v).unwrap()).unwrap()["selected"],serde_json::json!(["a","c"]));let(k,x)=c.change("a",&v).unwrap();v.insert(k,x);assert!(c.change("b",&v).is_some());}
 #[test]fn reject_bad_bindings_and_external_images(){let mut c=spec();assert!(c.validate(&Vars::new()).is_err());c.options[0].image=Some("https://example.com/a.png".into());assert!(options_valid(&c.options).is_err());}
 #[test]fn summary_is_strict(){assert_eq!(response_summary(r#"{"kind":"choice_response","choice_id":"metrics","selected":["a","b"]}"#),Some(("metrics".into(),"a, b".into())));assert!(response_summary(r#"{"kind":"choice_response","choice_id":"metrics","selected":["a","a"]}"#).is_none());assert!(response_summary(r#"{"kind":"other","choice_id":"a","selected":[]}"#).is_none());}
 #[test]fn quiz_exact_set_and_lock(){let q:QuizSpec=serde_json::from_str(r#"{"title":"Quiz","questions":[{"id":"q","prompt":"Pick both","multiple":true,"correct":["a","b"],"options":[{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"c","title":"C"}]}]}"#).unwrap();q.validate().unwrap();let mut s=QuizState::default();s.grade(&q);assert!(!s.graded);s.pick(&q.questions[0],"a");assert!(!s.correct(&q.questions[0]));s.pick(&q.questions[0],"b");s.grade(&q);assert!(s.graded);assert_eq!(s.score(&q),1);s.pick(&q.questions[0],"c");assert_eq!(s.score(&q),1);}
}
