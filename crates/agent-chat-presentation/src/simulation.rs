use crate::dsl::{Expr, RuntimeValue, Vars};
use serde::Deserialize;
use std::{collections::{BTreeMap, BTreeSet}, time::Instant};

pub type Updates = BTreeMap<String, Expr>;
const DT: f64 = 1.0 / 30.0;
const MAX_STEPS: u64 = 18_000;

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub when: Expr,
    pub set: Updates,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub label: String,
    pub set: Updates,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all="snake_case")]
pub enum GameKey { Left, Right, Up, Down, Space, W, A, S, D }
impl GameKey {
    pub fn variable(self) -> &'static str { match self {
        Self::Left=>"sim_key_left",Self::Right=>"sim_key_right",Self::Up=>"sim_key_up",Self::Down=>"sim_key_down",Self::Space=>"sim_key_space",
        Self::W=>"sim_key_w",Self::A=>"sim_key_a",Self::S=>"sim_key_s",Self::D=>"sim_key_d",
    }}
    #[cfg(feature="desktop")]
    pub fn from_physical(key: rune::PhysicalKeyCode) -> Option<Self> {
        use rune::PhysicalKeyCode as K;
        Some(match key {K::ArrowLeft=>Self::Left,K::ArrowRight=>Self::Right,K::ArrowUp=>Self::Up,K::ArrowDown=>Self::Down,K::Space=>Self::Space,K::KeyW=>Self::W,K::KeyA=>Self::A,K::KeyS=>Self::S,K::KeyD=>Self::D,_=>return None})
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyBinding { pub key: GameKey, #[serde(default)] pub press: Updates }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulationSpec {
    pub initial: Vars,
    #[serde(default)] pub step: Updates,
    #[serde(default)] pub rules: Vec<Rule>,
    #[serde(default)] pub stop_when: Option<Expr>,
    #[serde(default)] pub controls: Vec<Control>,
    #[serde(default)] pub hud: Vec<String>,
    #[serde(default)] pub keyboard: Vec<KeyBinding>,
}
impl SimulationSpec {
    pub fn cost(&self) -> usize {
        let updates = |u: &Updates| u.values().map(Expr::cost).sum::<usize>();
        updates(&self.step) + self.rules.iter().map(|r| r.when.cost()+updates(&r.set)).sum::<usize>() + self.stop_when.as_ref().map(Expr::cost).unwrap_or(0) + self.controls.iter().map(|c| updates(&c.set)).sum::<usize>() + self.keyboard.iter().map(|k|updates(&k.press)).sum::<usize>()
    }
    pub fn validate_expr(&self, e: &Expr) -> Result<(), String> { self.validate_expr_in(e,false) }
    fn validate_expr_in(&self, e: &Expr, indexed: bool) -> Result<(), String> {
        e.validate_arity()?;let mut refs = BTreeSet::new(); e.refs(&mut refs);
        if refs.iter().any(|k| !self.initial.contains_key(k) && !matches!(k.as_str(), "sim_dt" | "sim_tick") && !self.keyboard.iter().any(|b|b.key.variable()==k) && !(indexed && k=="shape_index")) {return Err("Simulation expression references non-local state".into());}
        Ok(())
    }
    pub fn validate_updates(&self, set: &Updates) -> Result<(), String> {
        self.validate_updates_in(set,false)
    }
    pub fn validate_updates_in(&self,set:&Updates,indexed:bool)->Result<(),String>{
        if set.len()>16 {return Err("Simulation update budget".into());}
        for (k,e) in set {
            if !self.initial.contains_key(k) {return Err("Simulation can only write its own state".into());}
            self.validate_expr_in(e,indexed)?;
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.initial.is_empty() || self.initial.len()>16 || self.rules.len()>12 || self.controls.len()>8 || self.hud.len()>6 || self.keyboard.len()>9 || self.cost()>2500 {return Err("Simulation budget exceeded".into());}
        if self.initial.iter().any(|(k,v)| !k.starts_with("sim_") || k.starts_with("sim_key_") || k.len()>48 || !k.bytes().all(|c| c.is_ascii_alphanumeric()||c==b'_') || matches!(k.as_str(),"sim_dt"|"sim_tick") || !v.valid(1024)) {return Err("Invalid simulation variable".into());}
        self.validate_updates(&self.step)?;
        for r in &self.rules {self.validate_expr(&r.when)?;self.validate_updates(&r.set)?;}
        if let Some(e)=&self.stop_when {self.validate_expr(e)?;}
        let mut keys=BTreeSet::new();for b in &self.keyboard{if !keys.insert(b.key){return Err("Duplicate keyboard binding".into());}self.validate_updates(&b.press)?;}
        for c in &self.controls {if c.label.is_empty()||c.label.len()>80||c.set.is_empty(){return Err("Invalid simulation control".into());}self.validate_updates(&c.set)?;}
        if self.hud.iter().any(|s|s.len()>160) {return Err("Simulation HUD too long".into());}
        Ok(())
    }
}

pub struct Simulation {
    pub spec: SimulationSpec,
    vars: Vars,
    held: BTreeSet<GameKey>,
    pub tick: u64,
    pub running: bool,
    pub finished: bool,
    pub error: Option<String>,
    last: Option<Instant>,
    accumulator: f64,
}
impl Simulation {
    pub fn new(spec: SimulationSpec) -> Self {
        Self {vars:spec.initial.clone(),held:BTreeSet::new(),spec,tick:0,running:false,finished:false,error:None,last:None,accumulator:0.}
    }
    pub fn values(&self) -> Vars {
        self.inputs(&self.vars,self.tick,None)
    }
    fn condition(e:&Expr, vars:&Vars)->Result<bool,String>{e.eval(vars)?.boolean().ok_or_else(||"Simulation condition must be boolean".into())}
    fn inputs(&self, values:&Vars,tick:u64,index:Option<usize>)->Vars {
        let mut v=values.clone();v.insert("sim_dt".into(),RuntimeValue::Num(DT));v.insert("sim_tick".into(),RuntimeValue::Num(tick as f64));
        for b in &self.spec.keyboard{v.insert(b.key.variable().into(),RuntimeValue::Bool(self.held.contains(&b.key)));}
        if let Some(i)=index{v.insert("shape_index".into(),RuntimeValue::Num(i as f64));}v
    }
    fn apply(&self, values:&mut Vars,tick:u64,set:&Updates,index:Option<usize>)->Result<(),String>{
        if set.is_empty(){return Ok(());}
        let inputs=self.inputs(values,tick,index);
        values.extend(crate::data_ui::batch(&self.spec.initial,&inputs,set)?);Ok(())
    }
    pub fn clear_keys(&mut self){self.held.clear();}
    #[cfg(any(test, feature="test-support"))]
    pub fn keyboard(&mut self,key:GameKey,pressed:bool)->bool{self.keyboard_event(key,pressed,false)}
    pub fn keyboard_event(&mut self,key:GameKey,pressed:bool,repeat:bool)->bool{
        let Some(binding)=self.spec.keyboard.iter().find(|b|b.key==key)else{return false;};
        if !pressed {self.held.remove(&key);return true;}
        if !self.running||self.finished||self.error.is_some(){return false;}
        if !repeat && self.held.insert(key){let set=binding.press.clone();self.event(&set);}
        true
    }
    pub fn step_once(&mut self)->Result<(),String>{
        if self.finished {return Ok(());}
        let mut next=self.vars.clone();let tick=self.tick+1;
        self.apply(&mut next,tick,&self.spec.step,None)?;
        for r in &self.spec.rules {
            let inputs=self.inputs(&next,tick,None);
            if Self::condition(&r.when,&inputs)? {self.apply(&mut next,tick,&r.set,None)?;}
        }
        let inputs=self.inputs(&next,tick,None);
        let done=self.spec.stop_when.as_ref().map(|e|Self::condition(e,&inputs)).transpose()?.unwrap_or(false);
        self.vars=next;self.tick=tick;
        if done || self.tick>=MAX_STEPS {self.finished=true;self.pause();}
        Ok(())
    }
    pub fn event(&mut self, set:&Updates){self.event_at(set,None);}
    pub fn event_at(&mut self,set:&Updates,index:Option<usize>){
        if self.finished||self.error.is_some(){return;}
        let mut next=self.vars.clone();
        match self.apply(&mut next,self.tick,set,index){Ok(())=>self.vars=next,Err(e)=>{self.error=Some(e);self.pause();}}
    }
    pub fn toggle(&mut self, now:Instant){if self.running{self.pause();}else if !self.finished&&self.error.is_none(){self.running=true;self.last=Some(now);}}
    pub fn pause(&mut self){self.running=false;self.last=None;self.accumulator=0.;self.clear_keys();}
    pub fn advance(&mut self,now:Instant)->bool{
        if !self.running{return false;}
        let elapsed=self.last.replace(now).map(|p|now.saturating_duration_since(p).as_secs_f64()).unwrap_or(0.);
        self.accumulator=(self.accumulator+elapsed).min(DT*4.);
        let mut changed=false;
        while self.running && self.accumulator+1e-10>=DT {
            self.accumulator=(self.accumulator-DT).max(0.);
            changed=true;
            if let Err(e)=self.step_once(){self.error=Some(e);self.pause();}
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn spec()->SimulationSpec{serde_json::from_str(r#"{"initial":{"sim_x":0,"sim_v":2,"sim_hits":0},"step":{"sim_x":{"op":"add","args":[{"var":"sim_x"},{"var":"sim_v"}]}},"rules":[{"when":{"op":"ge","args":[{"var":"sim_x"},4]},"set":{"sim_x":4,"sim_v":-2,"sim_hits":{"op":"add","args":[{"var":"sim_hits"},1]}}}],"stop_when":{"op":"ge","args":[{"var":"sim_hits"},1]}}"#).unwrap()}
    #[test] fn deterministic_step_collision_and_stop(){let p=spec();p.validate().unwrap();let mut a=Simulation::new(p.clone());let b=Simulation::new(p);a.step_once().unwrap();a.step_once().unwrap();assert_eq!(a.values()["sim_hits"],RuntimeValue::Num(1.));assert!(a.finished);assert_eq!(b.values()["sim_x"],RuntimeValue::Num(0.));a.step_once().unwrap();assert_eq!(a.tick,2);}
    #[test] fn fixed_step_and_capped_catchup(){let mut p=spec();p.rules.clear();p.stop_when=None;let mut s=Simulation::new(p);let now=Instant::now();s.toggle(now);s.advance(now+std::time::Duration::from_secs(10));assert_eq!(s.tick,4);s.pause();s.advance(now+std::time::Duration::from_secs(20));assert_eq!(s.tick,4);}
    #[test] fn rejects_external_writes_and_refs(){let mut p=spec();p.step.insert("other".into(),Expr::Lit(RuntimeValue::Num(1.)));assert!(p.validate().is_err());p.step.clear();p.step.insert("sim_x".into(),serde_json::from_str(r#"{"var":"external"}"#).unwrap());assert!(p.validate().is_err());}
    #[test] fn failed_rule_rolls_back_whole_step(){let mut p=spec();p.rules[0].set.insert("sim_x".into(),Expr::Lit(RuntimeValue::Bool(true)));let mut s=Simulation::new(p);s.step_once().unwrap();let before=s.values();assert!(s.step_once().is_err());assert_eq!(s.values(),before);}
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;
    fn keyboard_spec() -> SimulationSpec {
        serde_json::from_str(r#"{"initial":{"sim_x":0,"sim_shots":0},"keyboard":[{"key":"right"},{"key":"space","press":{"sim_shots":{"op":"add","args":[{"var":"sim_shots"},1]}}}],"step":{"sim_x":{"op":"add","args":[{"var":"sim_x"},{"op":"if","args":[{"var":"sim_key_right"},2,0]}]}}}"#).unwrap()
    }
    #[test]
    fn held_keys_are_local_and_press_is_edge_triggered() {
        let spec=keyboard_spec();spec.validate().unwrap();let mut game=Simulation::new(spec.clone());let other=Simulation::new(spec);
        assert!(!game.keyboard(GameKey::Right,true));game.toggle(Instant::now());assert!(game.keyboard(GameKey::Right,true));
        game.step_once().unwrap();game.step_once().unwrap();assert_eq!(game.values()["sim_x"],RuntimeValue::Num(4.));
        assert!(game.keyboard(GameKey::Space,true));assert!(game.keyboard(GameKey::Space,true));assert_eq!(game.values()["sim_shots"],RuntimeValue::Num(1.));
        game.keyboard(GameKey::Space,false);game.keyboard(GameKey::Space,true);assert_eq!(game.values()["sim_shots"],RuntimeValue::Num(2.));
        game.clear_keys();assert!(game.keyboard_event(GameKey::Space,true,true));assert_eq!(game.values()["sim_shots"],RuntimeValue::Num(2.));game.step_once().unwrap();assert_eq!(game.values()["sim_x"],RuntimeValue::Num(4.));assert_eq!(other.values()["sim_key_right"],RuntimeValue::Bool(false));
        game.keyboard(GameKey::Right,true);game.pause();assert_eq!(game.values()["sim_key_right"],RuntimeValue::Bool(false));
    }
    #[test]
    fn keyboard_flags_cannot_be_forged_or_written() {
        let mut spec=keyboard_spec();spec.initial.insert("sim_key_right".into(),RuntimeValue::Bool(false));assert!(spec.validate().is_err());
        let mut spec=keyboard_spec();spec.keyboard.push(spec.keyboard[0].clone());assert!(spec.validate().is_err());
        let mut spec=keyboard_spec();spec.step.insert("sim_key_right".into(),Expr::Lit(RuntimeValue::Bool(true)));assert!(spec.validate().is_err());
        let mut spec=keyboard_spec();spec.keyboard.remove(0);assert!(spec.validate().is_err());
    }
    #[test]
    fn indexed_event_reads_only_local_instance_index() {
        let mut spec=keyboard_spec();spec.step.clear();let mut game=Simulation::new(spec.clone());
        let update:Updates=serde_json::from_str(r#"{"sim_x":{"var":"shape_index"}}"#).unwrap();
        assert!(spec.validate_updates(&update).is_err());assert!(spec.validate_updates_in(&update,true).is_ok());
        game.event_at(&update,Some(3));assert_eq!(game.values()["sim_x"],RuntimeValue::Num(3.));assert!(!game.values().contains_key("shape_index"));
    }
}
