use crate::dsl::{Expr,RuntimeValue,Vars};
use serde::Deserialize;
use std::collections::{BTreeMap,BTreeSet};
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowNode {pub id:String,pub label:String,#[serde(default)] pub detail:String}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowEdge {pub from:String,pub to:String}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowSpec {pub title:String,pub nodes:Vec<FlowNode>,pub edges:Vec<FlowEdge>,#[serde(default)]pub selection:Option<String>}
/// Deterministic longest-path ranks in a bounded DAG, preserving source order
/// within each level. Callers own their node/edge and presentation budgets.
pub(crate) fn rank_layers(count:usize, edges:&[(usize,usize)])->Result<Vec<Vec<usize>>,String>{
    if count==0||count>128||edges.len()>128{return Err("Graph rank budget exceeded".into());}
    let mut incoming=vec![0usize;count];let mut next=vec![Vec::new();count];let mut seen=BTreeSet::new();
    for &(a,b) in edges{if a>=count||b>=count||a==b||!seen.insert((a,b)){return Err("Invalid or duplicate edge".into());}next[a].push(b);incoming[b]+=1;}
    let mut rank=vec![0usize;count];let mut ready=(0..count).filter(|i|incoming[*i]==0).collect::<BTreeSet<_>>();let mut visited=0;
    while let Some(i)=ready.pop_first(){visited+=1;for &j in &next[i]{rank[j]=rank[j].max(rank[i]+1);incoming[j]-=1;if incoming[j]==0{ready.insert(j);}}}
    if visited!=count{return Err("Flowchart must be acyclic".into());}
    let mut layers=vec![Vec::new();rank.iter().max().copied().unwrap_or(0)+1];for(i,r)in rank.into_iter().enumerate(){layers[r].push(i);}Ok(layers)
}
pub(crate) fn layout(spec:&FlowSpec)->Result<(Vec<Vec<usize>>,BTreeMap<&str,usize>),String>{
    if !(1..=24).contains(&spec.nodes.len())||spec.edges.len()>64||spec.title.len()>180{return Err("Flowchart size limit".into());}
    let mut ids=BTreeMap::new();for(i,n)in spec.nodes.iter().enumerate(){if n.id.is_empty()||n.id.len()>48||n.label.trim().is_empty()||n.label.chars().count()>36||n.detail.len()>1024||ids.insert(n.id.as_str(),i).is_some(){return Err("Invalid flowchart node".into());}}
    let edges=spec.edges.iter().map(|e|Ok((*ids.get(e.from.as_str()).ok_or("Unknown edge source")?,*ids.get(e.to.as_str()).ok_or("Unknown edge target")?))).collect::<Result<Vec<_>,String>>()?;
    let layers=rank_layers(spec.nodes.len(),&edges)?;
    if layers.len()>8||layers.iter().any(|l|l.len()>6){return Err("Flowchart layout limit".into());}Ok((layers,ids))
}
impl FlowSpec {pub fn validate(&self)->Result<(),String>{layout(self).map(|_|())}pub fn validate_binding(&self,vars:&Vars)->Result<(),String>{if let Some(v)=&self.selection{if !matches!(vars.get(v),Some(RuntimeValue::Text(x)) if x.is_empty()||self.nodes.iter().any(|n|&n.id==x)){return Err("Flow selection must be writable text state".into());}}Ok(())}}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurfaceSpec {pub title:String,pub x_domain:[f64;2],pub y_domain:[f64;2],pub value:Expr,pub azimuth:Expr,pub elevation:Expr,#[serde(default="default_resolution")]pub resolution:usize,#[serde(default="default_height")]pub height:f32}
fn default_resolution()->usize{23}fn default_height()->f32{300.}
impl SurfaceSpec {
    pub fn validate(&self)->Result<(),String>{let domain=|d:[f64;2]|d.iter().all(|x|x.is_finite()&&x.abs()<=1e8)&&d[1]-d[0]>=1e-8;if !domain(self.x_domain)||!domain(self.y_domain)||!(8..=32).contains(&self.resolution)||!(180.0..=420.0).contains(&self.height)||self.title.len()>180{return Err("Invalid surface dimensions".into());}Ok(())}
    pub fn cost(&self)->usize{self.resolution*self.resolution*self.value.cost()+self.azimuth.cost()+self.elevation.cost()}
}
