use crate::environment::{VarRead,InlineBindings,Overlay,SceneFrame};
use crate::dsl::{Expr,RuntimeValue,Vars};
use serde::Deserialize;
pub(crate) const CELL_WIDTH:&str="scene_cell_width";
pub(crate) const CELL_HEIGHT:&str="scene_cell_height";
pub(crate) fn valid_color(s:&str)->bool {s.strip_prefix('#').is_some_and(|s| matches!(s.len(),3|6|8)&&s.bytes().all(|b|b.is_ascii_hexdigit()))}
#[derive(Clone,Debug,Deserialize)]
#[serde(try_from="crate::ui_source::Source")]
pub struct GraphicsSpec {
    pub width:f32, pub height:f32,
    pub title:String,
    pub selection:Option<String>,
    pub timeline:Option<Timeline>,
    pub simulation:Option<crate::simulation::SimulationSpec>,
    pub nodes:Vec<SceneNode>,
    pub transparent:bool,
    pub centered:bool,
    pub flow:bool,
    pub(crate) dag:Option<crate::scene_layout::DagPlan>,
}
/// A group establishes a coordinate system, not a separate state or hit target.
#[derive(Clone,Debug,Deserialize)]
#[serde(try_from="GroupWire")]
pub struct SceneGroup {
    pub repeat:Option<GroupRepeat>,
    pub grid:Option<GroupGrid>,
    pub translate:Option<[Expr;2]>,
    pub rotation:Option<Expr>,
    pub scale:Option<Expr>,
    pub visible:Option<Expr>,
    pub nodes:Vec<SceneNode>,
}
/// A bounded collection projection evaluated once per enclosing instance.
#[derive(Clone,Debug)]
pub struct GroupRepeat {
    pub(crate) each:crate::expression_memo::ExpressionMemo<RuntimeValue>,
    capacity:usize,
    pub alias:String,
    pub index_alias:String,
    pub key:Option<Expr>,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupGrid {
    pub columns:usize,
    pub cell:[f64;2],
    #[serde(default="default_grid_gap")] pub gap:f64,
    #[serde(skip)] fitted_row_heights:Vec<f64>,
}
fn default_grid_gap()->f64{8.}
impl GroupGrid {
    fn validate(&self)->Result<(),String>{
        if !(1..=64).contains(&self.columns)||self.cell.iter().any(|v|!(1. ..=1024.).contains(v))||!(0. ..=128.).contains(&self.gap){return Err("Invalid scene group grid".into());}Ok(())
    }
    fn cell_at(&self,i:usize)->[f64;2]{
        [self.cell[0],self.fitted_row_heights.get(i/self.columns).copied().unwrap_or(self.cell[1])]
    }
    fn placement(&self,i:usize)->SceneTransform{
        let row=i/self.columns;
        let y=if self.fitted_row_heights.is_empty(){row as f64*self.cell[1]}else{self.fitted_row_heights.iter().take(row).sum::<f64>()};
        SceneTransform{a:1.,b:0.,x:(i%self.columns) as f64*(self.cell[0]+self.gap),y:y+row as f64*self.gap}
    }
}
impl GroupRepeat {
    pub(crate) fn capacity(&self)->usize{self.capacity}
    fn items(&self,vars:&dyn VarRead)->Result<RuntimeValue,String>{
        // Fitted clones carry immutable literal snapshots, independent of the
        // current original source. Nonliteral groups share raw evaluation.
        let items=if matches!(self.each.expression(),Expr::Lit(_)){self.each.eval(vars)?}else{self.each.bounded_array(vars,self.capacity)?};
        if items.array_len().ok_or("Scene group each requires an array")?>self.capacity{return Err("Scene group item count exceeds capacity".into());}
        Ok(items)
    }
    fn bind_item(&self,items:&RuntimeValue,i:usize)->Result<InlineBindings<'_,2>,String>{
        Ok(InlineBindings([(&self.alias,items.array_at(i).ok_or("Missing scene group item")?),(&self.index_alias,RuntimeValue::Num(i as f64))]))
    }
    fn validate(&self)->Result<(),String>{
        fn valid(n:&str)->bool{crate::runtime_value::field_name(n)&&n.as_bytes()[0].is_ascii_alphabetic()&&!matches!(n,CELL_WIDTH|CELL_HEIGHT|"shape_index"|"scene_time"|"scene_progress"|"global"|"local"|"param"|"true"|"false")&&!n.starts_with("sim_")&&!n.starts_with("__")}
        if !(1..=64).contains(&self.capacity)||!valid(&self.alias)||!valid(&self.index_alias)||self.alias==self.index_alias{return Err("Invalid scene group capacity or local names".into());}self.each.validate_arity()?;if let Some(key)=&self.key{key.validate_arity()?;let mut refs=std::collections::BTreeSet::new();key.refs(&mut refs);if refs.contains(CELL_WIDTH)||refs.contains(CELL_HEIGHT){return Err("Scene group identity must not depend on cell geometry".into());}}Ok(())
    }
}
#[derive(Clone,Debug,Deserialize)]
#[serde(tag="type",rename_all="snake_case")]
pub enum SceneNode {
    Shape(Primitive),
    Label(SceneLabel),
    Group(SceneGroup),
}

// Only the wire representation knows about the old split arrays. The runtime
// always receives one ordered sequence, including for legacy JSON documents.
fn present_vec<'de,D,T>(d:D)->Result<Option<Vec<T>>,D::Error>
where D:serde::Deserializer<'de>,T:Deserialize<'de>{
    Vec::deserialize(d).map(Some)
}
fn ordered_nodes(nodes:Option<Vec<SceneNode>>,shapes:Option<Vec<Primitive>>,labels:Option<Vec<SceneLabel>>,groups:Option<Vec<SceneGroup>>)->Result<Vec<SceneNode>,String>{
    if let Some(nodes)=nodes{
        if shapes.is_some()||labels.is_some()||groups.is_some(){return Err("Graphics nodes cannot be mixed with shapes, labels or groups at the same level".into());}
        return Ok(nodes);
    }
    Ok(shapes.unwrap_or_default().into_iter().map(SceneNode::Shape)
        .chain(labels.unwrap_or_default().into_iter().map(SceneNode::Label))
        .chain(groups.unwrap_or_default().into_iter().map(SceneNode::Group)).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphicsWire {
    width:f32, height:f32,
    #[serde(default)] title:String,
    #[serde(default)] selection:Option<String>,
    #[serde(default)] timeline:Option<Timeline>,
    #[serde(default)] simulation:Option<crate::simulation::SimulationSpec>,
    #[serde(default,deserialize_with="present_vec")] nodes:Option<Vec<SceneNode>>,
    #[serde(default,deserialize_with="present_vec")] shapes:Option<Vec<Primitive>>,
    #[serde(default,deserialize_with="present_vec")] labels:Option<Vec<SceneLabel>>,
    #[serde(default,deserialize_with="present_vec")] groups:Option<Vec<SceneGroup>>,
    #[serde(default)] transparent:Option<bool>,
    #[serde(default)] centered:bool,
    #[serde(default)] flow:bool,
}
impl TryFrom<crate::ui_source::Source> for GraphicsSpec {
    type Error=String;
    fn try_from(value:crate::ui_source::Source)->Result<Self,String>{
        let (source,dag,block_labels)=crate::scene_authoring::normalize(value)?;
        let wire:GraphicsWire=source.decode()?;
        let mut spec=Self::try_from(wire)?;
        associate_block_labels(&mut spec.nodes,&block_labels);
        if !spec.all_labels().any(|label|label.tex.is_some()){spec.dag=dag;}
        Ok(spec)
    }
}
fn associate_block_labels(nodes:&mut [SceneNode],ids:&std::collections::BTreeSet<String>){
    let mut previous=None;
    for node in nodes{match node{
        SceneNode::Shape(p)=>previous=ids.contains(&p.id).then(||p.id.clone()),
        SceneNode::Label(l)=>l.block_target=previous.take(),
        SceneNode::Group(g)=>{previous=None;associate_block_labels(&mut g.nodes,ids);}
    }}
}
impl TryFrom<GraphicsWire> for GraphicsSpec {
    type Error=String;
    fn try_from(w:GraphicsWire)->Result<Self,String>{
        let transparent=w.transparent.unwrap_or(w.timeline.is_none()&&w.simulation.is_none());
        Ok(Self{width:w.width,height:w.height,title:w.title,selection:w.selection,timeline:w.timeline,simulation:w.simulation,
            nodes:ordered_nodes(w.nodes,w.shapes,w.labels,w.groups)?,transparent,centered:w.centered,flow:w.flow,dag:None})
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupWire {
    #[serde(default)] each:Option<Expr>,
    #[serde(default)] capacity:Option<usize>,
    #[serde(default)] alias:Option<String>,
    #[serde(default)] index_alias:Option<String>,
    #[serde(default)] key:Option<Expr>,
    #[serde(default)] grid:Option<GroupGrid>,
    #[serde(default)] translate:Option<[Expr;2]>,
    #[serde(default)] rotation:Option<Expr>,
    #[serde(default)] scale:Option<Expr>,
    #[serde(default)] visible:Option<Expr>,
    #[serde(default,deserialize_with="present_vec")] nodes:Option<Vec<SceneNode>>,
    #[serde(default,deserialize_with="present_vec")] shapes:Option<Vec<Primitive>>,
    #[serde(default,deserialize_with="present_vec")] labels:Option<Vec<SceneLabel>>,
    #[serde(default,deserialize_with="present_vec")] groups:Option<Vec<SceneGroup>>,
}
impl TryFrom<GroupWire> for SceneGroup {
    type Error=String;
    fn try_from(w:GroupWire)->Result<Self,String>{
        let repeat=match (w.each,w.capacity){
            (Some(each),Some(capacity))=>Some(GroupRepeat{each:crate::expression_memo::ExpressionMemo::new(each),capacity,alias:w.alias.unwrap_or_else(||"scene_item".into()),index_alias:w.index_alias.unwrap_or_else(||"scene_index".into()),key:w.key}),
            (None,None) if w.alias.is_none()&&w.index_alias.is_none()&&w.grid.is_none()&&w.key.is_none()=>None,
            _=>return Err("Scene group each requires capacity; aliases and grid require each".into()),
        };
        Ok(Self{repeat,grid:w.grid,translate:w.translate,rotation:w.rotation,scale:w.scale,visible:w.visible,nodes:ordered_nodes(w.nodes,w.shapes,w.labels,w.groups)?})
    }
}
impl SceneGroup {
    pub(crate) fn expressions(&self)->impl Iterator<Item=&Expr> {
        self.translate.iter().flatten().chain(self.rotation.iter()).chain(self.scale.iter()).chain(self.visible.iter())
    }
}

struct SceneWalk<'a>{stack:Vec<std::slice::Iter<'a,SceneNode>>}
impl<'a> SceneWalk<'a>{
    fn new(nodes:&'a [SceneNode])->Self{Self{stack:vec![nodes.iter()]}}
}
impl<'a> Iterator for SceneWalk<'a>{
    type Item=(&'a SceneNode,usize);
    fn next(&mut self)->Option<Self::Item>{
        loop{
            let depth=self.stack.len();
            match self.stack.last_mut()?.next(){
                Some(node)=>{
                    if let SceneNode::Group(g)=node{self.stack.push(g.nodes.iter());}
                    return Some((node,depth));
                }
                None=>{self.stack.pop();}
            }
        }
    }
}

/// Orientation-preserving similarity in scene coordinates: p -> A*p + offset.
/// Composition uses f64 and preserves the leaf stroke-width convention (scene units).
#[derive(Clone,Copy,Debug,PartialEq)]
pub(crate) struct SceneTransform { a:f64, b:f64, x:f64, y:f64 }
impl SceneTransform {
    pub(crate) const IDENTITY:Self=Self{a:1.,b:0.,x:0.,y:0.};
    pub(crate) fn resolve(translate:Option<&[Expr;2]>, rotation:Option<&Expr>, scale:Option<&Expr>, vars:&dyn VarRead)->Result<Self,String>{
        if translate.is_none()&&rotation.is_none()&&scale.is_none(){return Ok(Self::IDENTITY);}
        fn n(e:&Expr,vars:&dyn VarRead)->Result<f64,String>{
            let x=e.eval(vars)?.num().ok_or("Graphics expected number")?;
            if !x.is_finite()||x.abs()>10000.{return Err("Graphics coordinate out of range".into());}Ok(x)
        }
        let (x,y)=match translate{Some(t)=>(n(&t[0],vars)?,n(&t[1],vars)?),None=>(0.,0.)};
        let angle=rotation.map(|e|n(e,vars)).transpose()?.unwrap_or(0.);
        let scale=scale.map(|e|n(e,vars)).transpose()?.unwrap_or(1.);
        if !(0.01..=20.).contains(&scale){return Err("Graphics scale out of range".into());}
        let (sin,cos)=angle.sin_cos();
        Ok(Self{a:scale*cos,b:scale*sin,x,y})
    }
    pub(crate) fn compose(self,child:Self)->Self{
        if child==Self::IDENTITY{return self;}
        if self==Self::IDENTITY{return child;}
        Self{a:self.a*child.a-self.b*child.b,b:self.a*child.b+self.b*child.a,
             x:self.a*child.x-self.b*child.y+self.x,y:self.b*child.x+self.a*child.y+self.y}
    }
    #[cfg(feature="desktop")]
    pub(crate) fn cache_key(self)->[u64;4]{[self.a.to_bits(),self.b.to_bits(),self.x.to_bits(),self.y.to_bits()]}
    pub(crate) fn apply(self,p:[f32;2])->Result<[f32;2],String>{
        let [x,y]=p.map(f64::from);
        let result=[self.a*x-self.b*y+self.x,self.b*x+self.a*y+self.y];
        if result.iter().any(|v|!v.is_finite()||v.abs()>20000.){return Err("Transformed coordinate out of range".into());}
        Ok(result.map(|v|v as f32))
    }
}

/// Flat per-frame view of the visible leaves. Group transforms are resolved once;
/// both painting and picking consume the same leaf-to-scene transform.
pub(crate) type ShapeLeaf<'a> = (&'a Primitive,SceneTransform,Option<std::sync::Arc<SceneFrame<'a>>>,Vec<String>);
pub(crate) struct SceneLeaves<'a> {
    pub(crate) shapes:Vec<ShapeLeaf<'a>>,
    pub(crate) labels:Vec<(&'a SceneLabel,Option<SceneTransform>,Option<std::sync::Arc<SceneFrame<'a>>>,Vec<String>)>,
}
impl<'a> SceneLeaves<'a> {
    fn add_group(&mut self,g:&'a SceneGroup,parent:SceneTransform,root:&'a dyn VarRead,scope:Option<&std::sync::Arc<SceneFrame<'a>>>,keys:&[String])->Result<(),String>{
        let vars=scope.map(|frame|frame.as_ref() as &dyn VarRead).unwrap_or(root);
        if let Some(r)=&g.repeat{
            let items=r.items(vars)?;
            let count=items.array_len().expect("validated group array");
            let mut seen=std::collections::BTreeSet::new();
            for i in 0..count{
                let mut local=SceneFrame{root,parent:scope.cloned(),item:r.bind_item(&items,i)?,cell:None};
                let mut instance=keys.to_vec();
                if let Some(key)=&r.key{
                    let key=match key.eval(&local)?{
                        RuntimeValue::Text(key) if !key.is_empty()&&key.len()<=80=>format!("s:{key}"),
                        RuntimeValue::Num(n) if n.fract()==0.&&n.abs()<=9_007_199_254_740_991.=>format!("n:{}",n as i64),
                        _=>return Err("Scene group key must be nonempty text (at most 80 bytes) or a safe integer".into()),
                    };
                    if !seen.insert(key.clone()){return Err("Duplicate scene group key".into());}
                    instance.push(key);
                }
                if let Some(grid)=&g.grid{let [w,h]=grid.cell_at(i);local.cell=Some(InlineBindings([(CELL_WIDTH,RuntimeValue::Num(w)),(CELL_HEIGHT,RuntimeValue::Num(h))]));}
                let local=std::sync::Arc::new(local);
                let placement=g.grid.as_ref().map_or(SceneTransform::IDENTITY,|grid|grid.placement(i));
                self.add_group_instance(g,parent.compose(placement),root,Some(&local),&instance)?;
            }
        }else{self.add_group_instance(g,parent,root,scope,keys)?;}
        Ok(())
    }
    fn add_group_instance(&mut self,g:&'a SceneGroup,parent:SceneTransform,root:&'a dyn VarRead,scope:Option<&std::sync::Arc<SceneFrame<'a>>>,keys:&[String])->Result<(),String>{
        let vars=scope.map(|frame|frame.as_ref() as &dyn VarRead).unwrap_or(root);
        if let Some(e)=&g.visible{if !e.eval(vars)?.boolean().ok_or("Graphics group visibility requires boolean")?{return Ok(());}}
        let transform=parent.compose(SceneTransform::resolve(g.translate.as_ref(),g.rotation.as_ref(),g.scale.as_ref(),vars)?);
        self.add_nodes(&g.nodes,Some(transform),root,scope,keys)
    }
    fn add_nodes(&mut self,nodes:&'a [SceneNode],parent:Option<SceneTransform>,root:&'a dyn VarRead,scope:Option<&std::sync::Arc<SceneFrame<'a>>>,keys:&[String])->Result<(),String>{
        for node in nodes{
            match node{
                SceneNode::Shape(p)=>self.shapes.push((p,parent.unwrap_or(SceneTransform::IDENTITY),scope.cloned(),keys.to_vec())),
                SceneNode::Label(l)=>self.labels.push((l,parent,scope.cloned(),keys.to_vec())),
                SceneNode::Group(g)=>self.add_group(g,parent.unwrap_or(SceneTransform::IDENTITY),root,scope,keys)?,
            }
        }
        Ok(())
    }
}
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timeline {pub duration:f64,#[serde(default)] pub looping:bool}
/// A compiled primitive is immutable across render/event clones. Mutable
/// layout projections fork the authored plan and discard its derived memo.
#[derive(Clone,Debug,Deserialize)]
#[serde(transparent)]
pub struct Primitive(std::sync::Arc<PrimitiveFields>);
impl std::ops::Deref for Primitive {
    type Target=PrimitiveFields;
    fn deref(&self)->&Self::Target{&self.0}
}
impl std::ops::DerefMut for Primitive {
    fn deref_mut(&mut self)->&mut Self::Target{
        let fields=std::sync::Arc::make_mut(&mut self.0);
        #[cfg(feature="desktop")] {fields.projection.take();}
        fields
    }
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrimitiveFields {
    #[cfg(feature="desktop")]
    #[serde(skip)] pub(crate) projection:std::sync::OnceLock<crate::graphics::projection_cache::GeometryMemo>,
    #[serde(default)] pub repeat:Option<ShapeRepeat>,
    pub id:String,pub geometry:Geometry,
    #[serde(default)] pub fill:Option<Expr>,
    #[serde(default)] pub stroke:Option<Expr>,
    #[serde(default="default_width")] pub stroke_width:f32,
    #[serde(default)] pub dash:Option<[f32;2]>,
    #[serde(default)] pub arrow_end:bool,
    #[serde(default)] pub translate:Option<[Expr;2]>,
    #[serde(default)] pub rotation:Option<Expr>,
    #[serde(default)] pub scale:Option<Expr>,
    #[serde(default)] pub visible:Option<Expr>,
    #[serde(default)] pub selectable:bool,
    #[serde(default)] pub on_click:std::sync::Arc<crate::dsl::ChangeHandler>,
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShapeRepeat { pub count:Expr, pub limit:usize }
impl ShapeRepeat {
    pub(crate) fn count(&self,vars:&dyn VarRead)->Result<usize,String>{
        let n=self.count.eval(vars)?.num().ok_or("Repeat count must be numeric")?;
        if !n.is_finite()||n.fract()!=0.||n<0.||n>self.limit as f64{return Err("Shape repeat count outside declared limit".into());}
        Ok(n as usize)
    }
}
fn default_width()->f32{2.}
fn label_size()->f32{16.}
fn label_weight()->f32{400.}
fn label_color()->Expr{Expr::Lit(RuntimeValue::Text("ink".into()))}
fn validate_paint(e:&Expr, allowed:fn(&str)->bool)->Result<(),String>{
    e.validate_arity()?;
    match e {
        Expr::Lit(RuntimeValue::Text(s)) if allowed(s)=>Ok(()),
        Expr::Lit(_)=>Err("Invalid graphics color".into()),
        _=>Ok(()),
    }
}
pub(crate) fn resolve_paint_with<T>(e:&Expr,vars:&dyn VarRead,allowed:fn(&str)->bool,convert:impl FnOnce(&str)->Result<T,String>)->Result<T,String>{
    let scope=crate::higher_order::LexicalScope::empty();
    match e.eval_value(vars,&scope)?.as_ref(){RuntimeValue::Text(s) if allowed(s)=>convert(s),_=>Err("Invalid graphics color".into())}
}
#[cfg(test)]
pub(crate) fn resolve_paint(e:&Expr,vars:&dyn VarRead,allowed:fn(&str)->bool)->Result<String,String>{
    resolve_paint_with(e,vars,allowed,|s|Ok(s.to_owned()))
}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneLabel {
    #[serde(skip)]pub(crate) block_target:Option<String>,
    #[serde(default)]pub repeat:Option<ShapeRepeat>,
    pub at:[Expr;2],pub size:[Expr;2],
    #[serde(default)]pub text:Option<String>,
    #[serde(default)]pub tex:Option<String>,
    #[serde(default)]pub value:Option<Expr>,
    #[serde(default="label_size")]pub font_size:f32,
    #[serde(default="label_weight")]pub weight:f32,
    #[serde(default)]pub inset:f32,
    #[serde(default="label_color")]pub color:Expr,
    #[serde(default)]pub visible:Option<Expr>,
    #[serde(default)]pub align:crate::layout_model::Alignment,
}
impl SceneLabel {
    pub(crate) fn resolved_text(&self,vars:&dyn VarRead)->Result<String,String>{
        let value=if let Some(e)=&self.value{e.eval(vars)?.display()}else{crate::dsl::interpolate(self.text.as_deref().unwrap_or(""),vars)};
        if value.len()>4096{return Err("Expanded scene label too large".into());}Ok(value)
    }
    pub(crate) fn expressions(&self)->impl Iterator<Item=&Expr>{
        self.at.iter().chain(&self.size).chain(self.visible.iter()).chain(self.value.iter())
            .chain(std::iter::once(&self.color)).chain(self.repeat.iter().map(|r|&r.count))
    }
    fn validate(&self)->Result<(),String>{
        if [self.text.is_some(),self.tex.is_some(),self.value.is_some()].into_iter().filter(|v|*v).count()!=1||self.text.as_ref().is_some_and(|s|s.len()>1024)||self.tex.as_ref().is_some_and(|s|s.len()>2048||s.is_empty())||!(9. ..=48.).contains(&self.font_size)||!(100. ..=900.).contains(&self.weight)||!(0. ..=24.).contains(&self.inset){return Err("Invalid graphics label".into());}
        validate_paint(&self.color,crate::layout_model::color)?;
        for e in self.expressions(){e.validate_arity()?;}Ok(())
    }
    fn cost(&self)->usize{(self.at.iter().chain(&self.size).chain(self.visible.iter()).chain(self.value.iter()).map(Expr::cost).sum::<usize>()+self.color.cost()+self.text.as_ref().or(self.tex.as_ref()).map_or(0,|s|s.len()))*self.repeat.as_ref().map_or(1,|r|r.limit)+self.repeat.as_ref().map_or(0,|r|r.count.cost())}
}
#[derive(Clone,Debug,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Geometry {
    Circle {center:[Expr;2],radius:Expr},
    Rect {at:[Expr;2],size:[Expr;2]},
    RoundedRect {at:[Expr;2],size:[Expr;2],radius:Expr},
    Polyline {points:Vec<[Expr;2]>},
    Polygon {points:Vec<[Expr;2]>},
    Path {start:[Expr;2],segments:Vec<Segment>,#[serde(default)] closed:bool},
}
#[derive(Clone,Debug,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Segment {Line{to:[Expr;2]},Quad{control:[Expr;2],to:[Expr;2]},Cubic{control1:[Expr;2],control2:[Expr;2],to:[Expr;2]}}
impl Geometry {
    pub(crate) fn try_for_each_expr<E>(&self,mut visit:impl FnMut(&Expr)->Result<(),E>)->Result<(),E>{
        fn point<E>(p:&[Expr;2],visit:&mut impl FnMut(&Expr)->Result<(),E>)->Result<(),E>{visit(&p[0])?;visit(&p[1])}
        match self{
            Self::Circle{center,radius}=>{point(center,&mut visit)?;visit(radius)?;},
            Self::Rect{at,size}=>{point(at,&mut visit)?;point(size,&mut visit)?;},
            Self::RoundedRect{at,size,radius}=>{point(at,&mut visit)?;point(size,&mut visit)?;visit(radius)?;},
            Self::Polyline{points}|Self::Polygon{points}=>{for p in points{point(p,&mut visit)?;}},
            Self::Path{start,segments,..}=>{
                point(start,&mut visit)?;
                for segment in segments{
                    match segment{
                        Segment::Line{to}=>point(to,&mut visit)?,
                        Segment::Quad{control,to}=>{point(control,&mut visit)?;point(to,&mut visit)?;},
                        Segment::Cubic{control1,control2,to}=>{point(control1,&mut visit)?;point(control2,&mut visit)?;point(to,&mut visit)?;},
                    }
                }
            }
        }
        Ok(())
    }
}
impl Primitive {
    pub(crate) fn expressions(&self)->impl Iterator<Item=&Expr>{
        self.repeat.iter().map(|r|&r.count).chain(self.fill.iter()).chain(self.stroke.iter())
            .chain(self.translate.iter().flatten()).chain(self.rotation.iter()).chain(self.scale.iter())
            .chain(self.visible.iter()).chain(self.on_click.expressions())
    }
}
impl GraphicsSpec {
    pub(crate) fn groups_preorder(&self)->impl Iterator<Item=(&SceneGroup,usize)> {
        SceneWalk::new(&self.nodes).filter_map(|(node,depth)|match node{SceneNode::Group(g)=>Some((g,depth)),_=>None})
    }
    pub(crate) fn all_shapes(&self)->impl Iterator<Item=&Primitive>{
        SceneWalk::new(&self.nodes).filter_map(|(node,_)|match node{SceneNode::Shape(p)=>Some(p),_=>None})
    }
    pub(crate) fn all_labels(&self)->impl Iterator<Item=&SceneLabel>{
        SceneWalk::new(&self.nodes).filter_map(|(node,_)|match node{SceneNode::Label(l)=>Some(l),_=>None})
    }
    pub(crate) fn resolve_leaves<'a>(&'a self,vars:&'a dyn VarRead)->Result<SceneLeaves<'a>,String>{
        let mut leaves=SceneLeaves{shapes:Vec::new(),labels:Vec::new()};
        leaves.add_nodes(&self.nodes,None,vars,None,&[])?;
        Ok(leaves)
    }
    /// Reflow only regular root grids. Scientific coordinate systems remain fixed.
    fn flow_grid(&self)->Result<(&GroupRepeat,&GroupGrid),String>{
        let [SceneNode::Group(g)]=self.nodes.as_slice() else{return Err("Flow graphics require a single root SceneGroup".into());};
        if g.rotation.is_some()||g.scale.is_some()||self.timeline.is_some()||self.simulation.is_some(){return Err("Flow graphics require an untransformed regular grid without animation or simulation".into());}
        Ok((g.repeat.as_ref().ok_or("Flow graphics require a repeated group")?,g.grid.as_ref().ok_or("Flow graphics require columns and cellSize")?))
    }
    // Intrinsic sizing applies only to the canonical implicit tile template.
    // Geometry-dependent labels and compound scenes retain their authored frame.
    pub(crate) fn intrinsic_tile_label(&self)->Option<&SceneLabel>{
        if !self.flow{return None;}
        let [SceneNode::Group(g)]=self.nodes.as_slice() else{return None;};
        let [SceneNode::Shape(p),SceneNode::Label(l)]=g.nodes.as_slice() else{return None;};
        let (at,size)=match &p.geometry{Geometry::Rect{at,size}|Geometry::RoundedRect{at,size,..}=>(at,size),_=>return None};
        let implicit=|size:&[Expr;2]|matches!(&size[0],Expr::Ref(r) if r.var==CELL_WIDTH)&&matches!(&size[1],Expr::Ref(r) if r.var==CELL_HEIGHT);
        let origin=|at:&[Expr;2]|at.iter().all(|e|matches!(e,Expr::Lit(RuntimeValue::Num(n)) if *n==0.));
        if !implicit(size)||!implicit(&l.size)||!origin(at)||!origin(&l.at)||p.repeat.is_some()||l.repeat.is_some()||l.tex.is_some()||p.translate.is_some()||p.rotation.is_some()||p.scale.is_some(){return None;}
        let mut refs=std::collections::BTreeSet::new();
        for expr in g.visible.iter().chain(l.visible.iter()).chain(l.value.iter()){expr.refs(&mut refs);}
        if refs.contains(CELL_WIDTH)||refs.contains(CELL_HEIGHT)||l.text.as_ref().is_some_and(|s|s.contains("{{scene_cell_width}}")||s.contains("{{scene_cell_height}}")){return None;}
        Some(l)
    }
    #[cfg(test)]
    pub(crate) fn fit_flow(&self,vars:&dyn VarRead,available:f32)->Result<Option<Self>,String>{
        self.fit_flow_using(vars,available,None)
    }
    pub(crate) fn fit_flow_using(&self,vars:&dyn VarRead,available:f32,measure:Option<&dyn Fn(&SceneLabel,&str,Option<f32>)->(f32,f32)>)->Result<Option<Self>,String>{
        if !self.flow{return Ok(Some(self.clone()));}
        let (repeat,grid)=self.flow_grid()?;
        let items=repeat.items(vars)?;
        let count=items.array_len().expect("validated group array");
        if count==0{return Ok(None);}
        let pad=4.;let [base_width,base_height]=grid.cell;let gap=grid.gap;
        let available=f64::from(available).clamp(0.,1024.);
        let intrinsic=measure.zip(self.intrinsic_tile_label());
        let mut texts=Vec::new();
        if let Some((_,label))=intrinsic{
            let SceneNode::Group(g)=&self.nodes[0]else{unreachable!()};
            for i in 0..count{
                let item=repeat.bind_item(&items,i)?;
                let env=Overlay{parent:vars,local:&item};
                let cell=InlineBindings([(CELL_WIDTH,RuntimeValue::Num(base_width)),(CELL_HEIGHT,RuntimeValue::Num(base_height))]);
                let local=Overlay{parent:&env,local:&cell};
                let mut visible=true;
                for e in g.visible.iter().chain(label.visible.iter()){
                    if !e.eval(&local)?.boolean().ok_or("Graphics label visibility requires boolean")?{visible=false;break;}
                }
                if visible{texts.push((i,label.resolved_text(&local)?));}
            }
        }
        let mut cap=(base_width*2.).min(256.).max(base_width);
        let mut preferred=base_width;
        if let Some((measure,label))=intrinsic{
            for (_,text) in &texts{
                let (w,_)=measure(label,text,None);
                if !w.is_finite()||w<0.{return Err("Invalid intrinsic text measurement".into());}
                preferred=preferred.max(f64::from(w.ceil())+2.*f64::from(label.inset)+2.);
            }
            // Long content may justify a wider track than a short status tile.
            // Bound the preferred width to keep very long prose wrappable.
            let target=cap;
            cap=cap.max(preferred.min(512.));
            preferred=preferred.min(target).min((available-2.*pad).max(base_width.min(64.)));
        }
        let fit=((available-2.*pad+gap)/(preferred+gap)).floor().max(1.) as usize;
        // An implicit text tile is a vertically flowing UI element, not a
        // fixed scientific coordinate scene. Let the conversation scroll it
        // instead of forcing extra columns and shrinking the entire scene.
        let tile_flow=self.intrinsic_tile_label().is_some();
        let height_limit=if tile_flow{4096.}else{600.};
        let max_rows=((height_limit-2.*pad+gap)/(base_height+gap)).floor().max(1.) as usize;
        let min_cols=if tile_flow{1}else{count.div_ceil(max_rows)};
        if min_cols>grid.columns{return Err("Flow items exceed canvas height at the declared maximum columns".into());}
        let columns=fit.min(grid.columns).min(count).max(min_cols);
        let rows=count.div_ceil(columns);
        let track=((available-2.*pad-(columns-1) as f64*gap)/columns as f64).floor();
        // Multi-row UI grids align to the full content column. Preserve the
        // compact width cap for a sparse single row and all compound scenes.
        if tile_flow&&rows>1{cap=cap.max(track);}
        let cw=track.clamp(preferred,cap);
        let mut row_heights=vec![base_height;rows];
        if let Some((measure,label))=intrinsic{
            let inset=f64::from(label.inset).min(cw/4.);
            let inner=(cw-2.*inset).max(1.) as f32;
            for (i,text) in &texts{
                let (w,h)=measure(label,text,Some(inner));
                if !w.is_finite()||!h.is_finite()||h<0.||w<0.{return Err("Invalid wrapped text measurement".into());}
                if w>inner+1.{return Err("A scene tile label cannot fit the available width".into());}
                row_heights[i/columns]=row_heights[i/columns].max(f64::from(h.ceil())+2.*inset+2.);
            }
        }
        let w=(columns as f64*cw+(columns-1) as f64*gap+2.*pad).max(64.);
        let ey=row_heights.iter().sum::<f64>()+(rows-1) as f64*gap;
        let h=(ey+2.*pad).max(64.);
        if w>1024.||h>height_limit{return Err("Flow graphics exceed canvas bounds".into());}
        let mut result=self.clone();result.width=w as f32;result.height=h as f32;
        let SceneNode::Group(g)=&mut result.nodes[0]else{unreachable!()};
        let grid=g.grid.as_mut().unwrap();grid.columns=columns;grid.cell[0]=cw;grid.fitted_row_heights=row_heights;
        g.repeat.as_mut().unwrap().each=crate::expression_memo::ExpressionMemo::new(Expr::Lit(items));
        let offset=|total:f64,extent:f64|Expr::Lit(RuntimeValue::Num((total-extent)/2.));
        let ex=columns as f64*cw+(columns-1) as f64*gap;
        g.translate=Some([offset(w,ex),offset(h,ey)]);
        Ok(Some(result))
    }
    pub fn validate(&self)->Result<(),String>{
        if self.flow{self.flow_grid()?;}
        if !(64. ..=1024.).contains(&self.width)||!(64. ..=600.).contains(&self.height)||(self.all_shapes().next().is_none()&&self.all_labels().next().is_none())||self.all_shapes().count()>64||self.all_labels().count()>48{return Err("Invalid graphics dimensions or shape count".into());}
        for (i,(g,depth)) in self.groups_preorder().enumerate(){
            if i>=32||depth>6||g.nodes.is_empty(){return Err("Graphics group budget exceeded or empty group".into());}
            for e in g.expressions(){e.validate_arity()?;}
            if let Some(r)=&g.repeat{r.validate()?;if self.simulation.is_some(){return Err("Collection scene groups do not support simulations".into());}}
            if let Some(grid)=&g.grid{grid.validate()?;}
        }
        if self.timeline.is_some_and(|t|!t.duration.is_finite()||!(0.25..=30.).contains(&t.duration)){return Err("Timeline duration must be 0.25–30 seconds".into());}
        if let Some(sim)=&self.simulation {if self.timeline.is_some(){return Err("Simulation and timeline are mutually exclusive".into());}sim.validate()?;}
        if self.all_labels().any(|l|l.repeat.as_ref().is_some_and(|r|!(1..=48).contains(&r.limit)))||self.all_labels().map(|l|l.repeat.as_ref().map_or(1,|r|r.limit)).sum::<usize>()>48{return Err("Expanded graphics label budget exceeded".into());}
        for l in self.all_labels(){l.validate()?;}
        let mut ids=std::collections::BTreeSet::new();
        if self.all_shapes().any(|p|p.repeat.as_ref().is_some_and(|r| !(1..=128).contains(&r.limit))) || self.all_shapes().map(|p|p.repeat.as_ref().map_or(1,|r|r.limit)).sum::<usize>()>128{return Err("Expanded graphics shape budget exceeded".into());}
        for p in self.all_shapes() {
            if p.id.is_empty()||p.id.len()>80||p.id.contains('#')||!ids.insert(&p.id)||!(0.5..=20.).contains(&p.stroke_width)||p.on_click.operation_count()>8||p.fill.is_none()&&p.stroke.is_none(){return Err("Invalid graphics primitive".into());}
            for e in [&p.fill,&p.stroke].into_iter().flatten(){validate_paint(e,valid_color)?;}
            if matches!(&p.geometry,Geometry::Polyline{..}|Geometry::Path{closed:false,..})&&p.fill.is_some(){return Err("Open graphics geometry requires stroke without fill".into());}
            if p.dash.is_some_and(|d| d.iter().any(|v|!(2. ..=100.).contains(v)))||p.dash.is_some()&&p.stroke.is_none()||p.arrow_end&&(p.stroke.is_none()||!matches!(p.geometry,Geometry::Polyline{..}|Geometry::Path{closed:false,..})){return Err("Invalid stroke dash or arrow marker".into());}
            for e in p.expressions(){e.validate_arity()?;}
            // Hit testing chooses one target, whose whole handler is evaluated
            // once. Rendering never evaluates these expressions. Bound the
            // aggregate handler separately, including simulation click events.
            if p.on_click.expressions().map(Expr::cost).sum::<usize>()>crate::dsl::MAX_EXPRESSION_WORK{return Err("Graphics event computation budget exceeded".into());}
            p.geometry.try_for_each_expr(Expr::validate_arity)?;
            match &p.geometry {
                Geometry::Polyline{points} if !(2..=128).contains(&points.len())=>return Err("Polyline point count".into()),
                Geometry::Polygon{points} if !(3..=128).contains(&points.len())=>return Err("Polygon point count".into()),
                Geometry::Path{segments,..} if !(1..=16).contains(&segments.len())=>return Err("Path segment count".into()),
                _=>{}
            }
        }
        let budget=SceneBudget::measure(&self.nodes,false)?;
        if budget.shapes>128||budget.labels>48||budget.groups>128{return Err("Expanded scene group budget exceeded".into());}
        if self.cost()>50_000{return Err("Graphics computation budget exceeded".into());}
        Ok(())
    }
    pub fn validate_binding(&self,state:&Vars)->Result<(),String>{
        if ["shape_index",CELL_WIDTH,CELL_HEIGHT].iter().any(|key|state.contains_key(*key)){return Err("Graphics layout names are reserved".into());}
        if let Some(sim)=&self.simulation {
            if sim.initial.keys().any(|k|state.contains_key(k))||state.contains_key("sim_tick")||state.contains_key("sim_dt")||state.keys().any(|k|k.starts_with("sim_key_")){return Err("Simulation state collision".into());}
            if self.selection.is_some() || self.all_shapes().any(|p|p.selectable){return Err("Simulation uses local on_click events, not document selection".into());}
            for p in self.all_shapes() {if !p.on_click.edits.is_empty(){return Err("Simulation events cannot edit document collections".into());}sim.validate_updates_in(&p.on_click.values,p.repeat.is_some())?;}return Ok(());
        }
        if self.selection.as_ref().is_some_and(|v|!matches!(state.get(v),Some(RuntimeValue::Text(_)))){return Err("Graphics selection requires writable text state".into());}
        for p in self.all_shapes(){if p.on_click.values.keys().any(|k|!state.contains_key(k)||self.selection.as_ref()==Some(k)){return Err("Graphics event must target declared state, not selection".into());}}
        Ok(())
    }
    pub fn cost(&self)->usize{
        SceneBudget::measure(&self.nodes,false).map(|b|b.cost.saturating_add(self.simulation.as_ref().map(|s|s.cost()*4).unwrap_or(0))).unwrap_or(50_001)
    }
}
fn shape_cost(s:&Primitive)->usize{
    fn p(v:&[Expr;2])->usize{v.iter().map(Expr::cost).sum()}
            let geom=match &s.geometry{Geometry::Circle{center,radius}=>48+p(center)+radius.cost(),Geometry::Rect{at,size}=>4+p(at)+p(size),Geometry::RoundedRect{at,size,radius}=>32+p(at)+p(size)+radius.cost(),Geometry::Polygon{points}|Geometry::Polyline{points}=>points.iter().map(p).sum(),Geometry::Path{start,segments,..}=>p(start)+segments.iter().map(|x|match x{Segment::Line{to}=>p(to),Segment::Quad{control,to}=>16+p(control)+p(to),Segment::Cubic{control1,control2,to}=>24+p(control1)+p(control2)+p(to)}).sum::<usize>()};
            (geom+if s.dash.is_some(){256}else{0}+s.translate.as_ref().map(p).unwrap_or(0)+[&s.rotation,&s.scale,&s.visible].into_iter().flatten().map(Expr::cost).sum::<usize>()+[&s.fill,&s.stroke].into_iter().flatten().map(Expr::cost).sum::<usize>())*s.repeat.as_ref().map_or(1,|r|r.limit)+s.repeat.as_ref().map_or(0,|r|r.count.cost())
}
#[derive(Default)]
struct SceneBudget {shapes:usize,labels:usize,groups:usize,cost:usize}
impl SceneBudget {
    fn add(&mut self,b:Self,factor:usize){
        self.shapes=self.shapes.saturating_add(b.shapes.saturating_mul(factor));
        self.labels=self.labels.saturating_add(b.labels.saturating_mul(factor));
        self.groups=self.groups.saturating_add(b.groups.saturating_mul(factor));
        self.cost=self.cost.saturating_add(b.cost.saturating_mul(factor));
    }
    fn measure(nodes:&[SceneNode],unkeyed:bool)->Result<Self,String>{
        let mut budget=Self::default();
        for node in nodes{
            match node{
                SceneNode::Shape(s)=>{
                    if unkeyed&&(s.selectable||!s.on_click.is_empty()){return Err("Interactive repeated scene groups require a stable key on every repeated ancestor".into());}
                    budget.add(Self{shapes:s.repeat.as_ref().map_or(1,|r|r.limit),cost:shape_cost(s).saturating_mul(4),..Self::default()},1);
                }
                SceneNode::Label(l)=>budget.add(Self{labels:l.repeat.as_ref().map_or(1,|r|r.limit),cost:l.cost(),..Self::default()},1),
                SceneNode::Group(g)=>{
                    let mut child=Self::measure(&g.nodes,unkeyed||g.repeat.as_ref().is_some_and(|r|r.key.is_none()))?;
                    child.groups=child.groups.saturating_add(1);
                    child.cost=child.cost.saturating_add(16+g.expressions().map(Expr::cost).sum::<usize>()*4);
                    if let Some(key)=g.repeat.as_ref().and_then(|r|r.key.as_ref()){child.cost=child.cost.saturating_add(key.cost().saturating_mul(4));}
                    budget.add(child,g.repeat.as_ref().map_or(1,|r|r.capacity));
                    if let Some(r)=&g.repeat{budget.cost=budget.cost.saturating_add(r.each.cost().saturating_mul(4));}
                }
            }
        }
        Ok(budget)
    }

}

#[cfg(test)]
mod reactive_graphics_tests {
    use super::*;
    use crate::dsl::{parse, Node};
    use serde_json::{json, Value};

    fn document()->Value {
        json!({"type":"document","state":{"picked":2,"count":6,"paint":"#abcdef"},"children":[{"type":"graphics","spec":{
            "width":400,"height":200,
            "shapes":[{"id":"cell","repeat":{"count":{"var":"count"},"limit":36},"geometry":{"kind":"rect","at":[{"op":"mul","args":[{"var":"shape_index"},10]},0],"size":[10,10]},"fill":{"op":"if","args":[{"op":"eq","args":[{"var":"shape_index"},{"var":"picked"}]},{"var":"paint"},"#000000"]},"stroke":"#aaaaaa","on_click":{"picked":{"var":"shape_index"}}}],
            "labels":[{"repeat":{"count":6,"limit":6},"at":[{"op":"mul","args":[{"var":"shape_index"},30]},40],"size":[30,25],"value":{"op":"if","args":[{"op":"eq","args":[{"var":"shape_index"},{"var":"picked"}]},1,0]},"color":{"op":"if","args":[{"op":"eq","args":[{"var":"shape_index"},{"var":"picked"}]},"success","muted"]}}]
        }}]})
    }
    fn compile(v:&Value)->Result<Node,String>{parse(&v.to_string())}
    #[test]
    fn indexed_paint_labels_and_clicks_share_scope(){
        let Node::Document{state,children,..}=compile(&document()).unwrap() else{panic!()};
        let Node::Graphics{spec}=&children[0] else{panic!()};
        let shape=spec.all_shapes().next().unwrap();let label=spec.all_labels().next().unwrap();
        assert_eq!(shape.repeat.as_ref().unwrap().count(&state).unwrap(),6);
        assert_eq!(label.repeat.as_ref().unwrap().count(&state).unwrap(),6);
        for i in 0..6{
            let mut vars=state.clone();vars.insert("shape_index".into(),RuntimeValue::Num(i as f64));
            assert_eq!(resolve_paint(shape.fill.as_ref().unwrap(),&vars,valid_color).unwrap(),if i==2{"#abcdef"}else{"#000000"});
            assert_eq!(label.value.as_ref().unwrap().eval(&vars).unwrap(),RuntimeValue::Num(if i==2{1.}else{0.}));
            assert_eq!(resolve_paint(&label.color,&vars,crate::layout_model::color).unwrap(),if i==2{"success"}else{"muted"});
            assert_eq!(crate::data_ui::batch(&state,&vars,&shape.on_click.values).unwrap()["picked"],RuntimeValue::Num(i as f64));
        }
        let mut bad=state.clone();bad.insert("shape_index".into(),RuntimeValue::Num(2.));bad.insert("paint".into(),RuntimeValue::Text("not a color".into()));
        assert!(resolve_paint(shape.fill.as_ref().unwrap(),&bad,valid_color).is_err());
        bad.insert("count".into(),RuntimeValue::Num(37.));assert!(shape.repeat.as_ref().unwrap().count(&bad).is_err());
    }
    #[test]
    fn reactive_graphics_reject_invalid_types_scope_and_payload(){
        let base=document();
        for fill in [json!(false),json!("bad"),json!({"var":"missing"}),json!({"var":"picked"})]{let mut v=base.clone();v["children"][0]["spec"]["shapes"][0]["fill"]=fill;assert!(compile(&v).is_err(),"{v}");}
        let mut v=base.clone();v["children"][0]["spec"]["labels"][0]["color"]=json!(0);assert!(compile(&v).is_err());
        let mut v=base.clone();v["children"][0]["spec"]["labels"][0]["text"]=json!("duplicate");assert!(compile(&v).is_err());
        let mut v=base.clone();v["children"][0]["spec"]["labels"][0].as_object_mut().unwrap().remove("repeat");assert!(compile(&v).is_err());
        let mut v=base.clone();v["children"][0]["spec"]["labels"][0]["repeat"]["count"]=json!({"var":"shape_index"});assert!(compile(&v).is_err());
        let mut v=base.clone();v["children"][0]["spec"]["shapes"][0]["repeat"]["limit"]=json!(129);assert!(compile(&v).is_err());
        let mut v=base.clone();let l=v["children"][0]["spec"]["labels"][0].clone();v["children"][0]["spec"]["labels"]=json!(vec![l; 9]);assert!(compile(&v).is_err());
    }
    #[test]
    fn repeated_shapes_and_labels_are_charged_at_declared_capacity(){
        let base=document();let Node::Document{children,..}=compile(&base).unwrap() else{panic!()};let Node::Graphics{spec}=&children[0] else{panic!()};let cost=spec.cost();
        let mut small=spec.clone();
        let SceneNode::Shape(shape)=&mut small.nodes[0] else{panic!()};shape.repeat.as_mut().unwrap().limit=6;
        let SceneNode::Label(label)=&mut small.nodes[1] else{panic!()};label.repeat.as_mut().unwrap().limit=1;
        assert!(small.cost()<cost);
        let mut oversized=spec.clone();let SceneNode::Shape(shape)=&mut oversized.nodes[0] else{panic!()};shape.repeat.as_mut().unwrap().limit=128;shape.dash=Some([4.,4.]);assert!(oversized.validate().is_err());
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;
    use crate::dsl::{parse,Node};
    use serde_json::{json,Value};

    fn fixture()->(Vars,GraphicsSpec){
        let jsx=include_str!("../tests/fixtures/v52_groups.jsx");
        let json=include_str!("../tests/fixtures/v52_groups.json");
        let node=parse(jsx).unwrap();
        assert_eq!(format!("{node:?}"),format!("{:?}",parse(json).unwrap()));
        let Node::Document{state,mut children,..}=node else{panic!()};
        let Node::Card{mut children,..}=children.remove(0) else{panic!()};
        let Node::Graphics{spec}=children.remove(1) else{panic!()};
        (state,spec)
    }
    fn close(p:[f32;2],expected:[f32;2]){assert!(p.into_iter().zip(expected).all(|(a,b)|(a-b).abs()<0.001),"{p:?} != {expected:?}");}
    #[test]
    fn nested_transform_parity_and_visibility(){
        let (mut vars,spec)=fixture();
        assert_eq!(spec.all_shapes().count(),6);assert_eq!(spec.all_labels().count(),2);
        let initial=spec.resolve_leaves(&vars).unwrap();
        let ids=initial.shapes.iter().map(|(p,_,_,_)|p.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids,["guide","arm","base","forearm","elbow","tool"]);
        let t=initial.shapes.last().unwrap().1;
        close(t.apply([72.,0.]).unwrap(),[328.,90.]);
        close(initial.labels.last().unwrap().1.unwrap().apply([72.,-30.]).unwrap(),[328.,45.]);
        vars.insert("turned".into(),RuntimeValue::Bool(true));
        let rotated=spec.resolve_leaves(&vars).unwrap();
        close(rotated.shapes.last().unwrap().1.apply([72.,0.]).unwrap(),[218.,200.]);
        close(rotated.labels.last().unwrap().1.unwrap().apply([72.,-30.]).unwrap(),[218.,155.]);
        vars.insert("toolVisible".into(),RuntimeValue::Bool(false));
        let hidden=spec.resolve_leaves(&vars).unwrap();assert_eq!(hidden.shapes.len(),3);assert_eq!(hidden.labels.len(),1);
    }
    #[test]
    fn group_validation_keeps_global_ids_scope_and_capacity(){
        let doc:Value=serde_json::from_str(include_str!("../tests/fixtures/v52_groups.json")).unwrap();
        let at=|doc:&Value|doc["children"][0]["children"][1]["spec"].clone();
        let mut spec=at(&doc);
        let mut duplicate=spec["groups"][0]["shapes"][0].clone();duplicate["id"]=json!("guide");
        spec["groups"][0]["shapes"][0]=duplicate;
        let bad=|spec:Value|{let mut doc=doc.clone();doc["children"][0]["children"][1]["spec"]=spec;assert!(parse(&doc.to_string()).is_err(),"accepted {doc}");};
        bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["visible"]=json!(false);spec["groups"][0]["groups"][0]["rotation"]=json!({"var":"missing"});bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["rotation"]=json!({"var":"shape_index"});bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["scale"]=json!(true);bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["shapes"][0]["repeat"]=json!({"count":1,"limit":126});bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["groups"][0]["shapes"][2]["on_click"]=json!({"unknown":1});bad(spec);
        let mut spec=at(&doc);spec["groups"][0]["labels"][0]["repeat"]=json!({"count":1,"limit":48});bad(spec);
        let mut spec=at(&doc);let mut g=spec["groups"][0].clone();for _ in 0..6{g=json!({"groups":[g]});}spec["groups"]=json!([g]);bad(spec);
        for source in [
            "<SceneGroup/>",
            "<Graphics width={300} height={200}><Box/></Graphics>",
            "<Graphics spec={{width:300,height:200}} width={300}/>",
            "state n=1;<Graphics width={300} height={200}><SceneShape id='x' geometry={{kind:'circle',center:[1,1],radius:1}} fill='#fff' onClick={()=>reset()}/></Graphics>",
        ]{assert!(parse(source).is_err(),"accepted {source}");}
    }
    #[test]
    fn transform_composition_and_runtime_bounds(){
        let tr=|x,y,angle,scale|SceneTransform::resolve(Some(&[Expr::Lit(RuntimeValue::Num(x)),Expr::Lit(RuntimeValue::Num(y))]),Some(&Expr::Lit(RuntimeValue::Num(angle))),Some(&Expr::Lit(RuntimeValue::Num(scale))),&Vars::new()).unwrap();
        let a=tr(10.,20.,std::f64::consts::FRAC_PI_2,2.);let b=tr(3.,4.,0.,0.5);
        close(a.compose(b).apply([8.,-6.]).unwrap(),a.apply(b.apply([8.,-6.]).unwrap()).unwrap());
        close(a.compose(b).apply([8.,-6.]).unwrap(),[8.,34.]);
        assert_ne!(a.compose(b).apply([8.,-6.]).unwrap(),b.compose(a).apply([8.,-6.]).unwrap());
        assert!(tr(10000.,0.,0.,20.).apply([1000.,0.]).is_err());
        let (mut vars,mut spec)=fixture();
        let SceneNode::Group(outer)=&mut spec.nodes[1] else{panic!()};
        let SceneNode::Group(inner)=outer.nodes.last_mut().unwrap() else{panic!()};
        inner.scale=Some(Expr::Lit(RuntimeValue::Num(0.)));
        assert!(spec.resolve_leaves(&vars).is_err());
        vars.insert("toolVisible".into(),RuntimeValue::Bool(false));assert!(spec.resolve_leaves(&vars).is_ok());
    }
}

#[cfg(test)]
mod ordered_scene_tests {
    use super::*;
    use crate::dsl::{parse,Node};
    use serde_json::{json,Value};
    const JSX:&str=include_str!("../tests/fixtures/v53_ordered_scene.jsx");
    const JSON:&str=include_str!("../tests/fixtures/v53_ordered_scene.json");
    fn fixture()->(Vars,GraphicsSpec){
        let jsx=parse(JSX).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{:?}",parse(JSON).unwrap()));
        let Node::Document{state,mut children,..}=jsx else{panic!()};
        let Node::Card{mut children,..}=children.remove(0) else{panic!()};
        let Node::Graphics{spec}=children.remove(1) else{panic!()};
        (state,spec)
    }
    #[test]
    fn ordered_scene_preserves_depth_first_geometry_and_overlay_order(){
        let (mut vars,spec)=fixture();
        let ids=|leaves:&SceneLeaves<'_>|leaves.shapes.iter().map(|(p,_,_,_)|p.id.clone()).collect::<Vec<_>>();
        let initial=spec.resolve_leaves(&vars).unwrap();
        assert_eq!(ids(&initial),["back","middle","core","cap","front"]);
        assert_eq!(spec.all_shapes().map(|p|p.id.as_str()).collect::<Vec<_>>(),["back","middle","core","cap","front"]);
        assert_eq!(initial.labels.iter().map(|(l,_,_,_)|l.text.as_deref().unwrap()).collect::<Vec<_>>(),["Background","Core","Assembly","Foreground"]);
        assert_eq!(initial.shapes[2].1.apply([0.,0.]).unwrap(),[150.,70.]);
        assert_eq!(initial.shapes[3].1.apply([100.,65.]).unwrap(),[170.,95.]);
        assert_eq!(initial.shapes[4].1,SceneTransform::IDENTITY);
        assert!(initial.labels[0].1.is_none()&&initial.labels[3].1.is_none());
        vars.insert("showGroup".into(),RuntimeValue::Bool(false));
        let hidden=spec.resolve_leaves(&vars).unwrap();
        assert_eq!(ids(&hidden),["back","front"]);
        assert_eq!(hidden.labels.len(),2);
        assert_eq!(spec.all_shapes().count(),5,"validation must not skip invisible branches");
    }
    #[test]
    fn ordered_scene_rejects_mixed_invalid_and_overbudget_content(){
        let doc:Value=serde_json::from_str(JSON).unwrap();
        let spec=&doc["children"][0]["children"][1]["spec"];
        let check=|s:Value|{let mut doc=doc.clone();doc["children"][0]["children"][1]["spec"]=s;assert!(parse(&doc.to_string()).is_err(),"accepted {doc}");};
        for field in ["shapes","labels","groups"]{
            let mut s=spec.clone();s[field]=json!([]);check(s);
            let mut s=spec.clone();s["nodes"][2][field]=json!([]);check(s);
        }
        let mut s=spec.clone();s["nodes"][2]["nodes"][1]["nodes"][0]["id"]=json!("back");check(s);
        let mut s=spec.clone();s["nodes"][2]["visible"]=json!(false);s["nodes"][2]["nodes"][0]["fill"]=json!({"var":"missing"});check(s);
        let mut s=spec.clone();s["nodes"][2]["nodes"][1]["nodes"][0]["repeat"]=json!({"count":0,"limit":128});check(s);
        let mut s=spec.clone();s["nodes"][2]["nodes"][0]["unknown_field"]=json!(1);check(s);
        let mut s=spec.clone();s["nodes"][2]["nodes"]=json!([]);check(s);
        let mut s=spec.clone();s["nodes"][2]["nodes"]=json!(null);check(s);
        let mut s=spec.clone();s["nodes"][0]["type"]=json!("unknown");check(s);
        let mut s=spec.clone();let mut node=s["nodes"][0].clone();for _ in 0..7{node=json!({"type":"group","nodes":[node]});}s["nodes"]=json!([node]);check(s);
        assert!(parse("<Graphics width={300} height={200} shapes={[]}><SceneShape id='x' geometry={{kind:'circle',center:[1,1],radius:1}} fill='#fff'/></Graphics>").is_err());
    }
    #[test]
    fn legacy_arrays_keep_legacy_order_and_strict_types(){
        let root=serde_json::from_str::<Value>(JSON).unwrap()["children"][0]["children"][1]["spec"]["nodes"][0].clone();
        let mut shape=root;shape.as_object_mut().unwrap().remove("type");
        let mut other=shape.clone();other["id"]=json!("other");
        let base=json!({"width":360,"height":200,"shapes":[shape],"groups":[{"shapes":[other]}]});
        let spec:GraphicsSpec=serde_json::from_value(base.clone()).unwrap();assert!(spec.validate().is_ok());
        assert_eq!(spec.all_shapes().map(|p|p.id.as_str()).collect::<Vec<_>>(),["back","other"]);
        let mut mixed=base.clone();mixed["nodes"]=json!([]);assert!(serde_json::from_value::<GraphicsSpec>(mixed).is_err());
        let mut null=base;null["labels"]=json!(null);assert!(serde_json::from_value::<GraphicsSpec>(null).is_err());
    }
}

#[cfg(test)]
mod collection_scene_tests {
    use super::*;
    use crate::dsl::{parse,Node};
    use crate::runtime_value::RuntimeValue;
    fn scene(source:&str)->(GraphicsSpec,Vars){
        fn find(n:Node)->Option<GraphicsSpec>{match n{Node::Graphics{spec}=>Some(spec),Node::Document{children,..}|Node::Card{children,..}|Node::Column{children,..}=>children.into_iter().find_map(find),_=>None}}
        let n=parse(source).unwrap();let vars=match &n{Node::Document{state,..}=>state.clone(),_=>Vars::new()};(find(n).unwrap(),vars)
    }
    #[test]
    fn scene_group_projection_memo_reuses_current_array_across_fit_and_clones_v86(){
        let source="state cells=[2,7,9];state limit=10;state other=0;<Graphics><SceneGroup each={filter(cells,n=>n<=limit)} capacity={3} as='cell' key={cell}><SceneBlock>{cell}</SceneBlock></SceneGroup></Graphics>";
        let (spec,mut vars)=scene(source);let (repeat,_)=spec.flow_grid().unwrap();
        let initial=spec.fit_flow(&vars,600.).unwrap().unwrap();assert_eq!(repeat.each.computations(),1);
        assert_eq!(initial.resolve_leaves(&vars).unwrap().shapes.len(),3);assert_eq!(repeat.each.computations(),1);
        vars.insert("other".into(),RuntimeValue::Num(7.));let cloned=spec.clone();let narrow=cloned.fit_flow(&vars,260.).unwrap().unwrap();assert_eq!(narrow.resolve_leaves(&vars).unwrap().shapes.len(),3);assert_eq!(repeat.each.computations(),1);
        assert_eq!(spec.resolve_leaves(&vars).unwrap().shapes.len(),3);assert_eq!(repeat.each.computations(),1);
        vars.insert("limit".into(),RuntimeValue::Num(7.));let filtered=cloned.fit_flow(&vars,600.).unwrap().unwrap();let leaves=filtered.resolve_leaves(&vars).unwrap();assert_eq!(leaves.shapes.iter().map(|l|l.3[0].as_str()).collect::<Vec<_>>(),["n:2","n:7"]);assert_eq!(repeat.each.computations(),2);
        assert_eq!(initial.resolve_leaves(&vars).unwrap().shapes.len(),3,"fitted snapshot must remain immutable");
        vars.insert("cells".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(7.),RuntimeValue::Num(2.)]).unwrap());let reordered=spec.resolve_leaves(&vars).unwrap();assert_eq!(reordered.shapes[0].3,["n:7"]);assert_eq!(repeat.each.computations(),3);
        vars.insert("cells".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(2.);4]).unwrap());assert!(cloned.fit_flow(&vars,600.).is_err());
        vars.remove("cells");assert!(spec.resolve_leaves(&vars).is_err());
        vars.insert("cells".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(7.),RuntimeValue::Num(2.)]).unwrap());assert_eq!(spec.resolve_leaves(&vars).unwrap().shapes[0].3,["n:7"]);assert_eq!(repeat.each.computations(),5);
    }

    #[test]
    fn implicit_tile_groups_default_to_flow_and_share_frontends(){
        let jsx=r#"state cells=[2,7,9];<Graphics><SceneGroup each={cells} capacity={48} as="cell"><SceneBlock>{cell}</SceneBlock></SceneGroup></Graphics>"#;
        let json=r#"{"type":"document","state":{"cells":[2,7,9]},"children":[{"type":"graphics","spec":{"nodes":[{"type":"group","each":{"var":"cells"},"capacity":48,"alias":"cell","nodes":[{"type":"block","value":{"var":"cell"}}]}]}}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        let explicit=jsx.replace("<Graphics>","<Graphics flow={true}>");
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(&explicit).unwrap()));
        let (spec,vars)=scene(jsx);assert!(spec.flow);
        let (_,grid)=spec.flow_grid().unwrap();assert_eq!((grid.columns,grid.cell),(6,[132.,52.]));
        let wide=spec.fit_flow(&vars,600.).unwrap().unwrap();
        let narrow=spec.fit_flow(&vars,300.).unwrap().unwrap();
        assert_eq!((wide.width,wide.height),(600.,64.));
        assert_eq!((narrow.width,narrow.height),(300.,120.));
        assert_eq!(narrow.resolve_leaves(&vars).unwrap().shapes.len(),3);
        // A declared capacity is a safety bound, not an upfront reservation.
        let source=jsx.replace("capacity={48}","capacity={40} columns={1}");
        let (large,vars)=scene(&source);assert!(large.fit_flow(&vars,600.).is_ok());
        let (partial,_)=scene(&jsx.replace("capacity={48}","capacity={3} columns={2}"));
        assert_eq!(partial.flow_grid().unwrap().1.cell,[132.,52.]);
        let (partial,_)=scene(&jsx.replace("capacity={48}","capacity={3} cellSize={[70,42]}"));
        assert_eq!(partial.flow_grid().unwrap().1.columns,6);
    }
    #[test]
    fn default_flow_never_guesses_fixed_coordinate_geometry(){
        for source in [
            "ui;<Graphics flow={false}><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock>{scene_index}</SceneBlock></SceneGroup></Graphics>",
            "ui;<Graphics><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneCircle radius={4}/></SceneGroup></Graphics>",
            "ui;<Graphics><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock>X</SceneBlock><SceneCircle radius={4}/></SceneGroup></Graphics>",
            "ui;<Graphics><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock at={[0,0]} size={[50,40]}>X</SceneBlock></SceneGroup></Graphics>",
            "ui;<Graphics width={200} height={160}><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock>X</SceneBlock></SceneGroup></Graphics>",
            "ui;<Graphics layout='dag'><SceneBlock id='a'>A</SceneBlock><SceneBlock id='b'>B</SceneBlock><SceneConnect from='a' to='b'/></Graphics>",
        ]{let (spec,_)=scene(source);assert!(!spec.flow,"{source}");}
        let (auto,vars)=scene("ui;<Graphics centered={true}><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock>{scene_index}</SceneBlock></SceneGroup></Graphics>");
        assert!(auto.flow&&auto.centered);
        let (fixed,_)=scene("ui;<Graphics flow={false} centered={true}><SceneGroup repeat={4} columns={2} cellSize={[50,40]}><SceneBlock>{scene_index}</SceneBlock></SceneGroup></Graphics>");
        assert_eq!((fixed.width,fixed.height),(132.,112.));
        assert_eq!((fixed.fit_flow(&vars,80.).unwrap().unwrap().width,fixed.height),(132.,112.));
    }
    #[test]
    fn flow_enforces_declared_max_columns_and_live_bounds(){
        let source="state cells=[1,2,3];<Graphics><SceneGroup each={cells} capacity={16} columns={1} cellSize={[100,200]}><SceneBlock>{scene_item}</SceneBlock></SceneGroup></Graphics>";
        let (spec,mut vars)=scene(source);
        assert!(spec.fit_flow(&vars,600.).unwrap().unwrap().height>600.);
        let (compound,_)=scene(&source.replace("<Graphics>","<Graphics flow={true}>").replace("</SceneGroup>","<SceneCircle radius={4}/></SceneGroup>"));
        assert!(compound.fit_flow(&vars,600.).is_err());
        let (oversized,_)=scene(&source.replace("cellSize={[100,200]}","cellSize={[100,1024]}").replace("[1,2,3]","[1,2,3,4,5]"));
        let mut large=vars.clone();large.insert("cells".into(),RuntimeValue::array(None,(1..=5).map(|i|RuntimeValue::Num(i as f64)).collect()).unwrap());
        assert!(oversized.fit_flow(&large,600.).is_err());
        vars.insert("cells".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(1.)]).unwrap());
        assert!(spec.fit_flow(&vars,600.).is_ok());
    }
    #[test]
    fn dense_intrinsic_tiles_use_readable_tracks_and_bounded_vertical_extent(){
        let source="ui;<Graphics><SceneGroup repeat={18} columns={1}><SceneBlock>Verification</SceneBlock></SceneGroup></Graphics>";
        let (spec,vars)=scene(source);
        let fit=spec.fit_flow(&vars,300.).unwrap().unwrap();
        let grid=fit.flow_grid().unwrap().1;
        assert_eq!(grid.columns,1);
        assert_eq!(fit.height,1080.);
        assert_eq!(fit.width,300.);
        let leaves=fit.resolve_leaves(&vars).unwrap();
        assert_eq!(leaves.shapes.len(),18);
        assert_eq!(leaves.shapes[17].1.apply([0.,0.]).unwrap()[1],1024.);
        // A compact fixed-width view must not silently add columns just to
        // satisfy the old fixed-canvas height restriction.
        let (spec,vars)=scene("ui;<Graphics><SceneGroup repeat={48}><SceneBlock>Check</SceneBlock></SceneGroup></Graphics>");
        let fit=spec.fit_flow(&vars,150.).unwrap().unwrap();
        assert_eq!(fit.flow_grid().unwrap().1.columns,1);
        assert_eq!(fit.height,2880.);
        assert!(fit.width<=150.);
    }
    #[test]
    fn graphics_event_work_is_charged_once_and_aggregate_is_bounded(){
        let source=include_str!("../tests/fixtures/v72_audit/checklist.jsx");
        let (spec,_)=scene(source);
        assert!(spec.cost()<50_000);
        let handler=spec.all_shapes().next().unwrap();
        assert!(handler.on_click.expressions().map(Expr::cost).sum::<usize>()>500);
        // Each update is legal in isolation; a single click evaluating both
        // exceeds the independent aggregate budget.
        let expensive="state a=[record({x:1})];state b=[record({x:1})];<Graphics width={200} height={100}><SceneBlock id='x' at={[10,10]} size={[80,40]} onClick={()=>{setA(map(a,r=>with_field(r,'x',2)));setB(map(b,r=>with_field(r,'x',2)));}}>X</SceneBlock></Graphics>";
        let err=parse(expensive).unwrap_err();
        assert!(err.contains("Graphics event computation budget exceeded"),"{err}");
        assert!(parse(&expensive.replace("setB(map(b,r=>with_field(r,'x',2)));","")).is_ok());
    }
    #[test]
    fn mixed_scene_events_share_the_typed_handler_and_frontends(){
        let jsx=include_str!("../tests/fixtures/v73_mixed/transaction.jsx");
        let json=include_str!("../tests/fixtures/v73_mixed/transaction.json");
        let root=parse(jsx).unwrap();
        assert_eq!(format!("{root:?}"),format!("{:?}",parse(json).unwrap()));
        let Node::Document{state,datasets,children,..}=root else{panic!()};
        let Node::Graphics{spec}=&children[0]else{panic!()};
        let leaves=spec.resolve_leaves(&state).unwrap();
        let (p,_,env,_)=&leaves.shapes[0];
        assert!(std::sync::Arc::ptr_eq(&p.on_click,&leaves.shapes[1].0.on_click));
        let env=env.as_ref().unwrap();
        let (values,edits)=crate::data_ui::resolve_mutation(&state,env,&p.on_click.values,&p.on_click.edits).unwrap();
        assert_eq!(values["chosen"],RuntimeValue::Text("a".into()));assert_eq!(values["clicks"],RuntimeValue::Num(1.));
        let (rows,_)=crate::collection::stage_edits(&Default::default(),&datasets,&edits).unwrap();
        assert_eq!(rows["audit"][1].id,"a");assert_eq!(rows["audit"][1].values["revision"],RuntimeValue::Num(1.));
        assert!(parse(include_str!("../tests/fixtures/v73_mixed/review.jsx")).is_ok());
        let edit_only=jsx.replace("setChosen(id);setClicks(clicks+1);update(audit,id,{revision:clicks+1});move(audit,id);","update(audit,id,{revision:clicks+1});");
        let (spec,_)=scene(&edit_only);let handler=&spec.all_shapes().next().unwrap().on_click;
        assert!(handler.values.is_empty()&&!handler.is_empty());assert_eq!(handler.edits.len(),1);
        for (old,new) in [("update(audit,id,{revision:clicks+1})","update(audit,id,{revision:'bad'})"),("update(audit,id,{revision:clicks+1})","update(missing,id,{revision:clicks+1})"),("key={id}",""),("revision:clicks+1","unknown:clicks+1")] {
            assert!(parse(&jsx.replace(old,new)).is_err(),"Accepted {new}");
        }
        assert!(parse("collection audit={schema:{n:'number'},capacity:1,rows:[{id:'a',values:{n:0}}]};<Graphics width={200} height={100} simulation={{initial:{sim_x:0}}}><SceneBlock id='x' at={[10,10]} size={[80,40]} onClick={()=>update(audit,'a',{n:1})}>X</SceneBlock></Graphics>").unwrap_err().contains("Simulation events cannot edit document collections"));
    }
    #[test]
    fn scene_collection_expressions_share_event_work_and_operation_bounds(){
        let expensive="state a=[record({x:1})];collection audit={schema:{v:{array:{record:{x:'number'}}}},capacity:1,rows:[{id:'a',values:{v:[record({x:1})]}}]};<Graphics width={200} height={100}><SceneBlock id='x' at={[10,10]} size={[80,40]} onClick={()=>{update(audit,'a',{v:map(a,r=>with_field(r,'x',2))});update(audit,'a',{v:map(a,r=>with_field(r,'x',3))});}}>X</SceneBlock></Graphics>";
        let error=parse(expensive).unwrap_err();assert!(error.contains("Graphics event computation budget exceeded"),"{error}");
        assert!(parse(&expensive.replace("update(audit,'a',{v:map(a,r=>with_field(r,'x',3))});","")).is_ok());
        let many=format!("collection audit={{schema:{{n:'number'}},capacity:1,rows:[{{id:'a',values:{{n:0}}}}]}};<Graphics width={{200}} height={{100}}><SceneBlock id='x' at={{[10,10]}} size={{[80,40]}} onClick={{()=>{{{}}}}}>X</SceneBlock></Graphics>","clear(audit);".repeat(9));
        assert!(parse(&many).is_err());
    }
    #[test]
    fn intrinsic_tile_fit_grows_only_the_affected_rows_and_reuses_geometry(){
        let source="state cells=['A','Long label','B','C'];<Graphics><SceneGroup each={cells} capacity={8} columns={2} as='cell'><SceneBlock>{cell}</SceneBlock></SceneGroup></Graphics>";
        let (spec,mut vars)=scene(source);
        assert!(spec.intrinsic_tile_label().is_some());
        // Independent, deterministic measurement oracle. Desktop tests use
        // Rune shaping; this test isolates layout and per-row placement.
        let measure=|_:&SceneLabel,text:&str,width:Option<f32>|{
            let natural:f32=if text=="Long label"{400.}else{10.};
            match width{None=>(natural,16.),Some(w)=>(natural.min(w),(natural/w).ceil()*16.)}
        };
        let fit=spec.fit_flow_using(&vars,600.,Some(&measure)).unwrap().unwrap();
        let g=fit.flow_grid().unwrap().1;
        assert_eq!(g.columns,2);
        // One wrapped label on the first row; the second retains its base height.
        let narrow=spec.fit_flow_using(&vars,300.,Some(&measure)).unwrap().unwrap();
        let grid=narrow.flow_grid().unwrap().1;
        assert_eq!(grid.columns,1);
        assert_eq!(grid.fitted_row_heights.len(),4);
        // Use an even longer wrapped measurement to exercise row-height growth.
        let tall=|l:&SceneLabel,text:&str,width:Option<f32>|{
            let (w,h)=measure(l,text,width);(w,if text=="Long label"&&width.is_some(){80.}else{h})
        };
        let fit=spec.fit_flow_using(&vars,600.,Some(&tall)).unwrap().unwrap();
        let g=fit.flow_grid().unwrap().1;
        assert_eq!(g.fitted_row_heights,vec![94.,52.]);
        assert_eq!(fit.height,162.);
        let leaves=fit.resolve_leaves(&vars).unwrap();
        for (i,(_,transform,scope,_)) in leaves.shapes.iter().enumerate(){
            assert_eq!(scope.as_ref().unwrap().get(CELL_HEIGHT).unwrap().num(),Some(if i<2{94.}else{52.}));
            assert_eq!(transform.apply([0.,0.]).unwrap()[1],if i<2{4.}else{106.});
        }
        vars.insert("cells".into(),RuntimeValue::array(None,vec![RuntimeValue::Text("A".into()),RuntimeValue::Text("B".into())]).unwrap());
        let fit=spec.fit_flow_using(&vars,600.,Some(&tall)).unwrap().unwrap();
        assert_eq!(fit.height,64.);
        assert_eq!(fit.flow_grid().unwrap().1.fitted_row_heights,vec![52.]);
    }
    #[test]
    fn intrinsic_measurement_never_changes_explicit_or_self_referential_scenes(){
        let reject=|_:&SceneLabel,_:&str,_:Option<f32>|->(f32,f32){panic!("Non-intrinsic geometry measured")};
        for source in [
            "ui;<Graphics flow={false}><SceneGroup repeat={2} columns={2} cellSize={[120,52]}><SceneBlock>Long label</SceneBlock></SceneGroup></Graphics>",
            "ui;<Graphics flow={true}><SceneGroup repeat={2} columns={2} cellSize={[120,52]}><SceneBlock>Long label</SceneBlock><SceneCircle radius={7}/></SceneGroup></Graphics>",
            "ui;<Graphics><SceneGroup repeat={2} columns={2} cellSize={[120,52]}><SceneBlock>{scene_cell_width}</SceneBlock></SceneGroup></Graphics>",
        ]{
            let (spec,vars)=scene(source);
            assert!(spec.intrinsic_tile_label().is_none());
            let expected=spec.fit_flow(&vars,500.).unwrap().unwrap();
            let actual=spec.fit_flow_using(&vars,500.,Some(&reject)).unwrap().unwrap();
            assert_eq!(format!("{expected:?}"),format!("{actual:?}"));
        }
    }
    #[test]
    fn flow_grid_reflows_compacts_and_preserves_fixed_geometry(){
        let jsx=r#"state cells=[2,7,9];<Graphics flow={true}><SceneGroup each={cells} capacity={3} as="cell" columns={3} cellSize={[120,52]} gap={8}><SceneBlock>{cell}</SceneBlock></SceneGroup></Graphics>"#;
        let json=r#"{"type":"document","state":{"cells":[2,7,9]},"children":[{"type":"graphics","spec":{"flow":true,"nodes":[{"type":"group","each":{"var":"cells"},"capacity":3,"alias":"cell","columns":3,"cell_size":[120,52],"gap":8,"nodes":[{"type":"block","value":{"var":"cell"}}]}]}}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        let (spec,mut vars)=scene(jsx);assert!(spec.transparent);
        let wide=spec.fit_flow(&vars,600.).unwrap().unwrap();assert_eq!((wide.width,wide.height),(600.,64.));
        let narrow=spec.fit_flow(&vars,260.).unwrap().unwrap();assert_eq!((narrow.width,narrow.height),(260.,120.));
        let points=narrow.resolve_leaves(&vars).unwrap().shapes.into_iter().map(|(_,t,_,_)|t.apply([0.,0.]).unwrap()).collect::<Vec<_>>();
        assert_eq!(points,vec![[4.,4.],[134.,4.],[4.,64.]]);
        let one=vars["cells"].array_at(0).unwrap();vars.insert("cells".into(),RuntimeValue::array(None,vec![one]).unwrap());
        let one=spec.fit_flow(&vars,600.).unwrap().unwrap();assert_eq!((one.width,one.height),(248.,64.));
        vars.insert("cells".into(),RuntimeValue::array(Some(crate::runtime_value::ValueType::Number),vec![]).unwrap());
        assert!(spec.fit_flow(&vars,600.).unwrap().is_none());
        let (fixed,_)=scene(&jsx.replace("flow={true}","flow={false}"));assert!(!fixed.flow);assert_eq!((fixed.width,fixed.height),(400.,76.));
    }
    #[test]
    fn flow_cell_relative_geometry_does_not_distort_explicit_shapes(){
        let (spec,vars)=scene("ui;<Graphics flow={true}><SceneGroup repeat={2} columns={2} cellSize={[120,52]}><SceneBlock>A</SceneBlock><SceneCircle radius={7}/><SceneRect at={[8,9]} size={[11,13]}/></SceneGroup></Graphics>");
        let fitted=spec.fit_flow(&vars,500.).unwrap().unwrap();
        let leaves=fitted.resolve_leaves(&vars).unwrap();
        let (block,_,local,_)=&leaves.shapes[0];let local=local.as_ref().unwrap();
        let Geometry::RoundedRect{size,..}=&block.geometry else{panic!()};assert_eq!(size[0].eval(local).unwrap().num(),Some(240.));
        let (circle,_,local,_)=&leaves.shapes[1];let local=local.as_ref().unwrap();let Geometry::Circle{center,radius}=&circle.geometry else{panic!()};
        assert_eq!(center[0].eval(local).unwrap().num(),Some(120.));assert_eq!(center[1].eval(local).unwrap().num(),Some(26.));assert_eq!(radius.eval(local).unwrap().num(),Some(7.));
        let (rect,_,local,_)=&leaves.shapes[2];let local=local.as_ref().unwrap();let Geometry::Rect{size,..}=&rect.geometry else{panic!()};assert_eq!(size[0].eval(local).unwrap().num(),Some(11.));assert_eq!(size[1].eval(local).unwrap().num(),Some(13.));
    }
    #[test]
    fn flow_requires_regular_root_and_explicit_background_is_preserved(){
        for bad in ["ui;<Graphics flow={true} width={200} height={100}><SceneGroup repeat={2} columns={2} cellSize={[50,40]}><SceneBlock>A</SceneBlock></SceneGroup></Graphics>","ui;<Graphics flow={true}><SceneBlock at={[10,10]} size={[80,40]}>X</SceneBlock></Graphics>","ui;<Graphics flow={true}><SceneGroup repeat={2} columns={2} cellSize={[50,40]} rotation={1}><SceneBlock>A</SceneBlock></SceneGroup></Graphics>"]{assert!(parse(bad).is_err(),"Accepted {bad}");}
        let (s,_)=scene("ui;<Graphics flow={true} transparent={false}><SceneGroup repeat={2} columns={2} cellSize={[50,40]}><SceneBlock>A</SceneBlock></SceneGroup></Graphics>");assert!(!s.transparent);
        let (s,_)=scene("ui;<Graphics width={200} height={100}><SceneBlock at={[10,10]} size={[80,40]}>X</SceneBlock></Graphics>");assert!(s.transparent);
    }
    #[test]
    fn collection_scene_group_frontend_parity_and_geometry(){
        let jsx=r#"state cells=[record({value:2}),record({value:7})];<Graphics width={260} height={160}><SceneGroup each={cells} capacity={2} as="cell" columns={2} cellSize={[80,60]} gap={10} translate={[10,20]}><SceneRect at={[0,0]} size={[80,60]} tone="info"/><SceneLabel at={[0,0]} size={[80,60]}>{cell.value}</SceneLabel></SceneGroup></Graphics>"#;
        let json=r#"{"type":"document","state":{"cells":[{"record":{"value":2}},{"record":{"value":7}}]},"children":[{"type":"graphics","spec":{"width":260,"height":160,"nodes":[{"type":"group","each":{"var":"cells"},"capacity":2,"alias":"cell","grid":{"columns":2,"cell":[80,60],"gap":10},"translate":[10,20],"nodes":[{"type":"rect","at":[0,0],"size":[80,60],"tone":"info"},{"type":"label","at":[0,0],"size":[80,60],"value":{"op":"field","args":[{"var":"cell"},"value"]}}]}]}}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        let (spec,vars)=scene(jsx);let leaves=spec.resolve_leaves(&vars).unwrap();
        assert_eq!((leaves.shapes.len(),leaves.labels.len()),(2,2));
        for (i,(l,t,scope,_)) in leaves.labels.iter().enumerate(){
            assert_eq!(t.unwrap().apply([0.,0.]).unwrap(),[10.+90.*i as f32,20.]);
            let scope=scope.as_ref().unwrap();assert_eq!(l.value.as_ref().unwrap().eval(scope).unwrap().num(),Some([2.,7.][i]));
            assert!(std::sync::Arc::ptr_eq(scope,leaves.shapes[i].2.as_ref().unwrap()));
            assert_eq!(scope.get("scene_index").unwrap().num(),Some(i as f64));
        }
        assert!(!vars.contains_key("cell"));
    }
    #[test]
    fn group_capacity_filtering_empty_and_typed_scope(){
        let jsx=r#"state items=[1,2,3];state limit=3;<Graphics width={200} height={160}><SceneGroup each={filter(items,x=>x<=limit)} capacity={3} columns={3} cellSize={[40,40]}><SceneCircle center={[20,20]} radius={scene_item+1}/><SceneLabel at={[0,0]} size={[40,40]}>{scene_item}</SceneLabel></SceneGroup></Graphics>"#;
        let (spec,mut vars)=scene(jsx);
        assert_eq!(spec.resolve_leaves(&vars).unwrap().shapes.len(),3);
        vars.insert("limit".into(),RuntimeValue::Num(1.));assert_eq!(spec.resolve_leaves(&vars).unwrap().shapes.len(),1);
        vars.insert("limit".into(),RuntimeValue::Num(0.));assert!(spec.resolve_leaves(&vars).unwrap().shapes.is_empty());
        vars.insert("limit".into(),RuntimeValue::Num(4.));vars.insert("items".into(),RuntimeValue::array(None,[1.,2.,3.,4.].into_iter().map(RuntimeValue::Num).collect()).unwrap());
        assert!(matches!(spec.resolve_leaves(&vars),Err(e) if e.contains("capacity")));
    }
    #[test]
    fn nested_group_sources_and_connector_instances(){
        let source=include_str!("../tests/fixtures/v66_groups/24_nested.jsx");
        let (spec,vars)=scene(source);let leaves=spec.resolve_leaves(&vars).unwrap();
        assert_eq!(leaves.shapes.len(),8);assert_eq!(leaves.labels.len(),14);
        let (_,t,scope,_)=&leaves.shapes[5];assert_eq!(t.apply([0.,0.]).unwrap(),[335.,64.]);
        assert_eq!(scope.as_ref().unwrap().get("part").unwrap().num(),Some(1.));assert_eq!(scope.as_ref().unwrap().get("cell").unwrap().num(),Some(0.));
        let (spec,vars)=scene(include_str!("../tests/fixtures/v66_groups/25_motifs.jsx"));
        let leaves=spec.resolve_leaves(&vars).unwrap();assert_eq!((leaves.shapes.len(),leaves.labels.len()),(9,6));
        assert_eq!(leaves.shapes[3].1.apply([0.,0.]).unwrap(),[190.,12.]);
    }
    #[test]
    fn collection_scene_rejects_bad_types_aliases_and_expanded_budgets(){
        let cases=[
            "<SceneGroup each={1} capacity={2}><SceneCircle center={[10,10]} radius={2}/></SceneGroup>",
            "<SceneGroup each={[1]}><SceneCircle center={[10,10]} radius={2}/></SceneGroup>",
            "<SceneGroup each={[1]} capacity={2}><SceneCircle center={[10,10]} radius={scene_item.bad}/></SceneGroup>",
            "<SceneGroup repeat={2} as='shape_index'><SceneCircle center={[10,10]} radius={2}/></SceneGroup>",
            "<SceneGroup repeat={2} columns={0} cellSize={[40,40]}><SceneCircle center={[10,10]} radius={2}/></SceneGroup>",
            "<SceneGroup repeat={2}><SceneCircle id='cell' center={[10,10]} radius={2} selectable={true}/></SceneGroup>",
            "<SceneGroup each={[]} capacity={64}><SceneBlock at={[0,0]} size={[10,10]}>X</SceneBlock></SceneGroup>",
            "<SceneGroup repeat={12}><SceneGroup repeat={12} as='inner' indexAs='j'><SceneCircle center={[10,10]} radius={2}/></SceneGroup></SceneGroup>",
            "<SceneGroup repeat={2}><SceneGroup repeat={2}><SceneCircle center={[10,10]} radius={2}/></SceneGroup></SceneGroup>",
            "<SceneGroup each={scene_item} capacity={2}><SceneCircle center={[10,10]} radius={2}/></SceneGroup>",
        ];
        for c in cases{assert!(parse(&format!("ui;<Graphics width={{200}} height={{160}}>{c}</Graphics>")).is_err(),"Accepted {c}");}
        assert!(parse("state cell=1;<Graphics width={200} height={160}><SceneGroup repeat={2} as='cell'><SceneCircle center={[10,10]} radius={2}/></SceneGroup></Graphics>").is_err());
        assert!(parse("ui;<Graphics width={200} height={160}><SceneGroup repeat={2}><SceneCircle center={[10,10]} radius={2}/></SceneGroup><SceneCircle center={[10,10]} radius={scene_item}/></Graphics>").is_err());
    }
    #[test]
    fn collection_scene_root_grid_fit_and_default_cell_frame(){
        let auto="ui;<Graphics flow={false}><SceneGroup repeat={5} columns={3} cellSize={[50,40]} gap={5}><SceneBlock>{scene_index}</SceneBlock></SceneGroup></Graphics>";
        let explicit="ui;<Graphics width={184} height={109}><SceneGroup repeat={5} columns={3} cellSize={[50,40]} gap={5} translate={[12,12]}><SceneBlock at={[0,0]} size={[50,40]}>{scene_index}</SceneBlock></SceneGroup></Graphics>";
        assert_eq!(format!("{:?}",parse(auto).unwrap()),format!("{:?}",parse(explicit).unwrap()));
        let (spec,vars)=scene(auto);assert_eq!((spec.width,spec.height),(184.,109.));
        let leaves=spec.resolve_leaves(&vars).unwrap();assert_eq!(leaves.shapes[4].1.apply([0.,0.]).unwrap(),[67.,57.]);
        assert!(parse("ui;<Graphics flow={false}><SceneGroup repeat={4} columns={1} cellSize={[50,200]}><SceneBlock>X</SceneBlock></SceneGroup></Graphics>").is_err());
        assert!(parse("ui;<Graphics><SceneGroup repeat={2} columns={2} cellSize={[50,40]} translate={[0,0]}><SceneBlock>X</SceneBlock></SceneGroup></Graphics>").is_err());
    }
    #[test]
    fn collection_scene_dot_grid_default_center(){
        let (spec,vars)=scene("ui;<Graphics><SceneGroup repeat={6} columns={3} cellSize={[24,24]} gap={0}><SceneCircle radius={5}/></SceneGroup></Graphics>");
        assert_eq!((spec.width,spec.height),(96.,72.));
        let leaves=spec.resolve_leaves(&vars).unwrap();
        for (i,(shape,t,local,_)) in leaves.shapes.iter().enumerate(){
            let Geometry::Circle{center,..}=&shape.geometry else{panic!()};let local=local.as_ref().unwrap();
            assert_eq!(t.apply(center.each_ref().map(|e|e.eval(local).unwrap().num().unwrap() as f32)).unwrap(),[24.+24.*(i%3) as f32,24.+24.*(i/3) as f32]);
        }
    }
    #[test]
    fn collection_scene_matrix_matches_old_authored_geometry(){
        let (old,vars)=scene(include_str!("../tests/fixtures/v66_compare/matrix_v65.jsx"));
        let (new,_)=scene(include_str!("../tests/fixtures/v66_groups/22_matrix.jsx"));
        assert_eq!((old.width,old.height),(new.width,new.height));
        let old_leaves=old.resolve_leaves(&vars).unwrap();let new_leaves=new.resolve_leaves(&vars).unwrap();
        assert_eq!(new_leaves.shapes.len(),32);assert_eq!(new_leaves.labels.len(),16);
        let (block,_,_,_)=&old_leaves.shapes[0];let (circle,_,_,_)=&old_leaves.shapes[1];let (label,_,_,_)=&old_leaves.labels[0];
        for i in 0..16{
            let mut v=vars.clone();v.insert("shape_index".into(),RuntimeValue::Num(i as f64));
            let (new_block,block_t,local,_)=&new_leaves.shapes[2*i];let local=local.as_ref().unwrap();
            let (new_circle,circle_t,_,_)=&new_leaves.shapes[2*i+1];let (new_label,label_t,_,_)=&new_leaves.labels[i];
            let point=|e:&[Expr;2],v:&dyn VarRead|e.each_ref().map(|e|e.eval(v).unwrap().num().unwrap() as f32);
            let Geometry::RoundedRect{at,size,..}=&block.geometry else{panic!()};let Geometry::RoundedRect{at:new_at,size:new_size,..}=&new_block.geometry else{panic!()};
            assert_eq!(point(at,&v),block_t.apply(point(new_at,local)).unwrap());assert_eq!(point(size,&v),point(new_size,local));
            let Geometry::Circle{center,radius}=&circle.geometry else{panic!()};let Geometry::Circle{center:new_center,radius:new_radius}=&new_circle.geometry else{panic!()};
            assert_eq!(point(center,&v),circle_t.apply(point(new_center,local)).unwrap());assert_eq!(radius.eval(&v).unwrap(),new_radius.eval(local).unwrap());
            assert_eq!(label.value.as_ref().unwrap().eval(&v).unwrap(),new_label.value.as_ref().unwrap().eval(local).unwrap());
            assert_eq!(point(&label.at,&v),label_t.unwrap().apply(point(&new_label.at,local)).unwrap());
            for (p,q) in [(block,new_block),(circle,new_circle)]{for (a,b) in [(&p.fill,&q.fill),(&p.stroke,&q.stroke)]{assert_eq!(a.as_ref().map(|e|e.eval(&v).unwrap()),b.as_ref().map(|e|e.eval(local).unwrap()));}}
        }
    }
    #[test]
    fn collection_scene_gallery_compiles(){
        for source in [include_str!("../tests/fixtures/v66_groups/22_matrix.jsx"),include_str!("../tests/fixtures/v66_groups/23_partitions.jsx"),include_str!("../tests/fixtures/v66_groups/24_nested.jsx"),include_str!("../tests/fixtures/v66_groups/25_motifs.jsx"),include_str!("../tests/fixtures/v66_groups/26_dot_grid.jsx")]{parse(source).unwrap();}
    }
}

#[cfg(test)]
mod keyed_scene_tests {
    use super::*;
    use crate::dsl::{parse,Node};
    fn compile(source:&str)->(GraphicsSpec,Vars){
        let Node::Document{state,children,..}=parse(source).unwrap() else{panic!()};
        let Node::Graphics{spec}=&children[0]else{panic!()};(spec.clone(),state)
    }
    #[test]
    fn keyed_groups_share_frontends_and_nested_identity(){
        let jsx=r#"state rows=[record({id:'a',score:4}),record({id:'b',score:8})];state picked='';<Graphics width={200} height={100}><SceneGroup each={rows} capacity={2} as='r' key={r.id} columns={2} cellSize={[80,60]}><SceneGroup repeat={2} as='j' indexAs='k' key={j} translate={[j*20,0]}><SceneCircle id='cell' center={[10,10]} radius={5} onClick={()=>setPicked(r.id)}/></SceneGroup></SceneGroup></Graphics>"#;
        let json=r#"{"type":"document","state":{"rows":[{"record":{"id":"a","score":4}},{"record":{"id":"b","score":8}}],"picked":""},"children":[{"type":"graphics","spec":{"width":200,"height":100,"nodes":[{"type":"group","each":{"var":"rows"},"capacity":2,"alias":"r","key":{"op":"field","args":[{"var":"r"},"id"]},"grid":{"columns":2,"cell":[80,60]},"nodes":[{"type":"group","repeat":2,"alias":"j","index_alias":"k","key":{"var":"j"},"translate":[{"op":"mul","args":[{"var":"j"},20]},0],"nodes":[{"type":"circle","id":"cell","center":[10,10],"radius":5,"on_click":{"picked":{"op":"field","args":[{"var":"r"},"id"]}}}]}]}]}}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        let(spec,mut vars)=compile(jsx);let initial=spec.resolve_leaves(&vars).unwrap();
        let keys=initial.shapes.iter().map(|p|p.3.clone()).collect::<Vec<_>>();
        assert_eq!(keys,vec![vec!["s:a","n:0"],vec!["s:a","n:1"],vec!["s:b","n:0"],vec!["s:b","n:1"]]);
        let rows=vars["rows"].clone();vars.insert("rows".into(),RuntimeValue::array(None,vec![rows.array_at(1).unwrap(),rows.array_at(0).unwrap()]).unwrap());
        let reversed=spec.resolve_leaves(&vars).unwrap();assert_eq!(reversed.shapes[0].3,keys[2]);assert_eq!(reversed.shapes[3].3,keys[1]);
    }
    #[test]
    fn keyed_gallery_fixtures_compile(){
        for source in [include_str!("../tests/fixtures/v67_keys/interactive.jsx"),include_str!("../tests/fixtures/v67_keys/matrix.jsx")]{assert!(parse(source).is_ok(),"{:?}",parse(source).err());}
    }
    #[test]
    fn keyed_group_rejects_bad_keys_and_unkeyed_ancestors(){
        for source in [
            "state picked='';<Graphics><SceneGroup repeat={2} columns={2} cellSize={[40,40]} key={true}><SceneBlock id='x' onClick={()=>setPicked('x')}>X</SceneBlock></SceneGroup></Graphics>",
            "state picked='';<Graphics width={200} height={100}><SceneGroup repeat={2}><SceneGroup repeat={1} as='a' indexAs='i' key={a}><SceneCircle id='x' center={[10,10]} radius={4} onClick={()=>setPicked('x')}/></SceneGroup></SceneGroup></Graphics>",
            "ui;<Graphics width={200} height={100}><SceneGroup key='x'><SceneCircle center={[10,10]} radius={4}/></SceneGroup></Graphics>",
        ]{assert!(parse(source).is_err(),"Accepted {source}");}
        for key in ["'dup'","''","0.5"]{
            let source=format!("state n=2;<Graphics><SceneGroup repeat={{2}} columns={{2}} cellSize={{[40,40]}} key={{{key}}}><SceneBlock>X</SceneBlock></SceneGroup></Graphics>");
            let(spec,vars)=compile(&source);assert!(spec.resolve_leaves(&vars).is_err(),"Accepted {key}");
        }
    }
}
