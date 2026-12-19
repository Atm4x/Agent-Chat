use crate::environment::VarRead;
use crate::dsl::{Expr, Mark, Node};
#[cfg(any(test, feature="test-support"))] use crate::dsl::Vars;
use crate::dsl::RuntimeValue;
use std::collections::{BTreeMap, BTreeSet};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(1);
const MAX_VERSION_ENTRIES:usize=512;
const MAX_VERSION_CHARGE:usize=1024*1024;
fn generation()->u64 {
    // Never wrap a version into one that Rune may still remember.
    GENERATION.try_update(Ordering::Relaxed,Ordering::Relaxed,|n|n.checked_add(1)).expect("render generation exhausted")
}

/// One exact dependency snapshot per stable visual path. Tokens are issued
/// only after comparing values, never derived from a structural hash.
struct VersionEntry {
    inputs: Vec<(Option<RuntimeValue>,usize)>,
    rows: Vec<Option<u64>>,
    charge:usize,
    version:u64,
    touched:u64,
}
struct Versions {
    nodes:BTreeMap<usize,BTreeMap<String,VersionEntry>>,
    count:usize,
    charge:usize,
    clock:u64,
    lease:crate::cache_budget::CacheLease,
}
fn value_charge(value:Option<&RuntimeValue>)->usize {
    16 + value.map_or(0,RuntimeValue::memo_charge)
}
impl Default for Versions {fn default()->Self{Self::with_budget(crate::cache_budget::global())}}
impl Versions {
    fn with_budget(budget:std::sync::Arc<crate::cache_budget::CacheBudget>)->Self{Self{nodes:BTreeMap::new(),count:0,charge:0,clock:0,lease:budget.reserve(0).expect("zero cache charge")}}
    fn remove(&mut self,address:usize,path:&str){
        if let Some(entries)=self.nodes.get_mut(&address){if let Some(entry)=entries.remove(path){self.count-=1;self.charge-=entry.charge;}if entries.is_empty(){self.nodes.remove(&address);}}
    }
    #[cfg(any(test, feature="test-support"))]
    fn version(&mut self,address:usize,path:&str,deps:&[String],vars:&dyn VarRead)->u64 {
        self.version_with_rows(address,path,deps,vars,&[],|_|None)
    }
    fn version_with_rows(&mut self, address:usize, path:&str, deps:&[String], vars:&dyn VarRead, row_deps:&[String], snapshot:impl Fn(&str)->Option<u64>)->u64 {
        self.version_inputs(address,path,deps.iter().map(|name|vars.get(name)),row_deps.iter().map(|name|snapshot(name)))
    }
    /// All input positions are determined by the immutable node plan. A row
    /// version uses the same bounded cache and exact equality as a node.
    fn version_inputs<'a>(&mut self,address:usize,path:&str,inputs:impl Iterator<Item=Option<&'a RuntimeValue>>,snapshots:impl Iterator<Item=Option<u64>>)->u64 {
        self.clock=self.clock.checked_add(1).expect("render cache clock exhausted");
        let touched=self.clock;
        let entries=self.nodes.entry(address).or_default();
        let version=if let Some(entry)=entries.get_mut(path) {
            let old_charge=entry.charge;
            let mut changed=false;
            for (current,(previous,charge)) in inputs.zip(&mut entry.inputs) {
                let differs=!crate::runtime_value::optional_same_bits(current,previous.as_ref());
                let rebase=current.zip(previous.as_ref()).is_some_and(|(a,b)|a.distinct_compound_storage(b));
                if differs||rebase {
                    let next_charge=value_charge(current);
                    entry.charge=entry.charge-*charge+next_charge;
                    *charge=next_charge;
                    *previous=current.cloned();
                    changed|=differs;
                }
            }
            for (current,previous) in snapshots.zip(&mut entry.rows){
                changed|=*previous!=current;
                *previous=current;
            }
            if changed {entry.version=generation();}
            self.charge=self.charge-old_charge+entry.charge;
            entry.touched=touched;
            entry.version
        }else{
            let inputs:Vec<_>=inputs.map(|v|(v.cloned(),value_charge(v))).collect();
            let rows:Vec<_>=snapshots.collect();
            let charge=128+path.len()+inputs.iter().map(|(_,n)|*n).sum::<usize>()+rows.len()*std::mem::size_of::<Option<u64>>();
            let version=generation();
            entries.insert(path.to_owned(),VersionEntry{inputs,rows,charge,version,touched});
            self.count+=1;self.charge+=charge;version
        };
        // An oversized current snapshot must not evict unrelated useful
        // versions. Skip that one entry and issue a fresh token on next read.
        if self.nodes.get(&address).and_then(|entries|entries.get(path)).is_some_and(|entry|entry.charge>MAX_VERSION_CHARGE){
            self.remove(address,path);
        }
        self.trim();
        // If another document consumed the global allowance, do not retain
        // this updated snapshot. Other snapshots and their tokens remain valid.
        if !self.lease.resize(self.charge){self.remove(address,path);assert!(self.lease.resize(self.charge));}
        version
    }
    /// Rune drops unmounted row memos at commit. Release the matching exact
    /// input snapshots when this particular list is rebuilt, not when an
    /// ancestor memo skips traversing the list. Other instances are untouched.
    fn release_untouched_items(&mut self,address:usize,parent:&str,separator:&str,since:u64){
        let Some(entries)=self.nodes.get_mut(&address)else{return;};
        let mut count=0;let mut charge=0;
        entries.retain(|key,entry|{
            let removed=entry.touched<=since&&key.strip_prefix(parent).is_some_and(|tail|tail.starts_with(separator));
            if removed{count+=1;charge+=entry.charge;}!removed
        });
        if count==0{return;}
        if entries.is_empty(){self.nodes.remove(&address);}
        self.count-=count;self.charge-=charge;
        assert!(self.lease.resize(self.charge));
    }
    fn trim(&mut self){
        while self.count>MAX_VERSION_ENTRIES||self.charge>MAX_VERSION_CHARGE {
            let Some((address,path))=self.nodes.iter().flat_map(|(address,entries)|entries.iter().map(move |(path,entry)|(*address,path,entry.touched))).min_by_key(|(_,_,touched)|*touched).map(|(address,path,_)|(address,path.clone())) else {break};
            let entries=self.nodes.get_mut(&address).expect("located render cache node");
            let removed=entries.remove(&path).expect("located render cache entry");
            self.count-=1;self.charge-=removed.charge;
            if entries.is_empty(){self.nodes.remove(&address);}
        }
    }
}

#[derive(Clone)]
pub struct RenderPlan {
    root: Rc<Node>,
    dependencies: Rc<BTreeMap<usize, DependencyPlan>>,
    repeat_items: Rc<BTreeMap<usize, DependencyPlan>>,
    generation: u64,
    versions:Rc<RefCell<Versions>>,
    lexical_plans: Rc<BTreeMap<usize,crate::data_ui::DerivedPlan>>,
}

struct DependencyPlan {
    vars: Vec<String>,
    datasets: Vec<String>,
}
impl From<&Dependencies> for DependencyPlan {
    fn from(deps:&Dependencies)->Self { Self{vars:deps.0.iter().cloned().collect(),datasets:deps.1.iter().cloned().collect()} }
}
#[derive(Default)]
struct Dependencies(BTreeSet<String>,BTreeSet<String>);
impl Dependencies {
    fn expr(&mut self, expr: &Expr) { expr.refs(&mut self.0); }
    fn text(&mut self, text: &str) { crate::dsl::template_refs(text,&mut self.0); }
    fn prop(&mut self, prop:&crate::dsl::TextProp){match prop{crate::dsl::TextProp::Template(s)=>self.text(s),crate::dsl::TextProp::Expression(e)=>self.expr(e)}}
    fn point(&mut self, point: &[Expr; 2]) { for expr in point { self.expr(expr); } }
    fn source(&mut self,source:&crate::collection::RowSource){
        match source {
            crate::collection::RowSource::Dataset(name)=>{self.1.insert(name.clone());},
            crate::collection::RowSource::Expression(source)=>self.expr(source.items()),
        }
    }
    fn merge(&mut self,other:Self){self.0.extend(other.0);self.1.extend(other.1);}
    fn style(&mut self,style:&crate::layout_model::BoxStyle){
        for (expr,_,_) in style.numeric_exprs(){self.expr(expr);}
        for expr in style.paint_exprs(){self.expr(expr);}
    }
}

fn graphics_dependencies(nodes:&[crate::graphics_model::SceneNode])->Option<Dependencies>{
    use crate::graphics_model::SceneNode;
    let mut deps=Dependencies::default();
    for node in nodes{
        match node{
            SceneNode::Group(g)=>{
                let mut local=graphics_dependencies(&g.nodes)?;
                for e in g.expressions(){local.expr(e);}
                if let Some(r)=&g.repeat{
                    if let Some(key)=&r.key{local.expr(key);}
                    local.0.remove(&r.alias);local.0.remove(&r.index_alias);deps.expr(&r.each);
                }
                if g.grid.is_some(){local.0.remove(crate::graphics_model::CELL_WIDTH);local.0.remove(crate::graphics_model::CELL_HEIGHT);}
                deps.0.extend(local.0);
            }
            SceneNode::Shape(p)=>{
                if p.selectable||!p.on_click.is_empty(){return None;}
                for e in p.expressions(){deps.expr(e);}
                let _:Result<(),std::convert::Infallible>=p.geometry.try_for_each_expr(|e|{deps.expr(e);Ok(())});
            }
            SceneNode::Label(l)=>{
                if l.tex.is_some(){return None;}
                for e in l.expressions(){deps.expr(e);}
                if let Some(text)=&l.text{deps.text(text);}
            }
        }
    }
    Some(deps)
}

fn pure_dependencies(node: &Node) -> Option<Dependencies> {
    let mut deps = Dependencies::default();
    use Node::*;
    match node {
        Text { text, .. } | Badge { text, .. } => deps.text(text),
        ComputedText { value, .. } => deps.expr(value),
        Typography { spec } => deps.text(&spec.text),
        RichText { runs } => for run in runs { deps.text(&run.text); },
        Icon { .. } | Divider => {},
        Value { label, value, .. } | Progress { label, value, .. } => { deps.prop(label); deps.expr(value); },
        Metrics { items } => {
            if let Some(e)=items.expression(){deps.expr(e);}
            for item in items.literal() { deps.prop(&item.label); deps.expr(&item.value); }
        },
        SegmentBar { spec } => for item in &spec.segments { deps.text(&item.label); deps.expr(&item.value); },
        Table { columns, rows, .. } => {
            for title in columns { deps.prop(title); }
            for row in rows { for expr in row { deps.expr(expr); } }
        },
        Benchmark { spec } => for row in &spec.rows { deps.expr(&row.baseline); deps.expr(&row.candidate); },
        // Table event closures capture the compiled path and stable row IDs,
        // never the displayed row or its index. They re-resolve state on use.
        DataTable {source,columns,query,sort,selection} => {
            deps.source(source);
            for column in columns{deps.prop(&column.label);deps.prop(&column.unit);}
            deps.0.extend([query,sort,selection].into_iter().filter_map(|v|v.clone()));
        },
        Donut { title, items } => {
            deps.prop(title);
            if let Some(e)=items.expression(){deps.expr(e);}
            for item in items.literal(){deps.prop(&item.label);deps.expr(&item.value);}
        },
        Waterfall { title, items, .. } => {
            deps.prop(title);
            for item in items { deps.prop(&item.label); deps.expr(&item.value); }
        },
        Heatmap { value, .. } => {
            deps.expr(value); deps.0.remove("x"); deps.0.remove("y");
            for prop in node.text_props(){deps.prop(prop); }
        },
        Parametric { series, .. } => {
            for series in series { deps.expr(&series.x); deps.expr(&series.y); }
            deps.0.remove("t"); for prop in node.text_props(){deps.prop(prop); }
        },
        Surface3d { spec } => {
            deps.expr(&spec.value); deps.0.remove("x"); deps.0.remove("y");
            deps.expr(&spec.azimuth); deps.expr(&spec.elevation);
        },
        Graphics { spec } => {
            // Event closures, clock/simulation state and pending math raster jobs
            // have dependencies outside the document's scalar environment.
            if spec.timeline.is_some() || spec.simulation.is_some() || spec.selection.is_some() {
                return None;
            }
            deps.0.extend(graphics_dependencies(&spec.nodes)?.0);
            deps.0.remove("shape_index");
        },
        Scene { marks, .. } => for mark in marks {
            match mark {
                Mark::Line { from, to, .. } => { deps.point(from); deps.point(to); },
                Mark::Rect { at, size, .. } => { deps.point(at); deps.point(size); },
                Mark::Circle { center, radius, .. } => { deps.point(center); deps.expr(radius); },
                Mark::Polyline { points, .. } => for point in points { deps.point(point); },
            }
        },
        _ => return None,
    }
    for (expr,_,_) in node.numeric_props(){deps.expr(expr);}
    for expr in node.domain_props(){deps.expr(expr);}
    Some(deps)
}

fn address(node: &Node) -> usize { node as *const Node as usize }
fn compile(node: &Node, map: &mut BTreeMap<usize, DependencyPlan>, items:&mut BTreeMap<usize,DependencyPlan>, lexical:&mut BTreeMap<usize,crate::data_ui::DerivedPlan>) -> Option<Dependencies> {
    use Node::*;
    let mut groups:Vec<&[Node]>=Vec::new();
    let mut container=Some(Dependencies::default());
    match node {
        Document{children,..}|Column{children,..}|Row{children,..}|Grid{children,..}=>groups.push(children),
        Box{style,children}=>{container.as_mut().unwrap().style(style);groups.push(children);},
        Card{title,children}|Callout{title,children,..}=>{container.as_mut().unwrap().prop(title);groups.push(children);},
        Section{title,description,children}=>{let deps=container.as_mut().unwrap();deps.prop(title);deps.prop(description);groups.push(children);},
        If{condition,then,otherwise}=>{container.as_mut().unwrap().expr(condition);groups.extend([then.as_slice(),otherwise.as_slice()]);},
        LocalScope{derived,children,..}=>{
            if !derived.is_empty(){if let Ok(plan)=crate::data_ui::DerivedPlan::compile_lexical(derived){lexical.insert(address(node),plan);}}
            container=None;groups.push(children);
        },
        Repeat{source,filter,style,children,..}=>{
            let deps=container.as_mut().unwrap();deps.source(source);
            if let Some(filter)=filter{deps.expr(filter);}
            if let Some(style)=style{deps.style(style);}
            // Row-local names may not exist in the outer environment. Keep
            // them conservatively: the source token accounts for every row;
            // outer lexical captures still participate even with nested aliases.
            groups.push(children);
        },
        Disclosure{children,..}|Form{children,..}|Popover{children,..}|Tooltip{children,..}|FieldFeedback{children,..}=>{container=None;groups.push(children);},
        Tabs{tabs,..}|Carousel{slides:tabs,..}=>{container=None;groups.extend(tabs.iter().map(|tab|tab.children.as_slice()));},
        _=>container=None,
    }
    if let Some(deps)=&mut container {for (expr,_,_) in node.numeric_props(){deps.expr(expr);}}
    let repeat=matches!(node,Repeat{..});
    let mut descendants=container.is_some().then(Dependencies::default);
    for child in groups.into_iter().flatten(){
        let child_deps=compile(child,map,items,lexical);
        if let (Some(deps),Some(child_deps))=(&mut descendants,child_deps){deps.merge(child_deps);}else{descendants=None;}
    }
    if repeat {
        // Item content is independent of the source/order/filter/style used
        // to mount the item. Children still contribute every captured value
        // and dataset, including sources of any nested Repeat/DataTable.
        if let Some(deps)=&descendants {items.insert(address(node),deps.into());}
    }
    if let (Some(deps),Some(children))=(&mut container,descendants){deps.merge(children);}else{container=None;}
    let deps=pure_dependencies(node).or(container);
    if let Some(deps)=&deps{map.insert(address(node),deps.into());}
    deps
}

impl RenderPlan {
    pub fn new(node: Node) -> Self {
        let root = Rc::new(node);
        let mut deps = BTreeMap::new();
        let mut lexical=BTreeMap::new();let mut repeat_items=BTreeMap::new();
        compile(&root, &mut deps,&mut repeat_items,&mut lexical);
        Self { root, dependencies: Rc::new(deps), repeat_items:Rc::new(repeat_items), lexical_plans:Rc::new(lexical), generation: generation(), versions:Default::default() }
    }
    pub fn root(&self) -> &Node { &self.root }
    pub fn lexical_plan(&self,node:&Node)->Option<&crate::data_ui::DerivedPlan>{self.lexical_plans.get(&address(node))}
    pub fn version_with_rows(&self,node:&Node,path:&str,vars:&dyn VarRead,snapshot:impl Fn(&str)->Option<u64>)->Option<u64>{
        let address=address(node);
        self.version_for(address,path,self.dependencies.get(&address)?,vars,snapshot)
    }
    pub fn repeat_item_version(&self,node:&Node,path:&str,vars:&dyn VarRead,snapshot:impl Fn(&str)->Option<u64>)->Option<u64>{
        let address=address(node);
        self.version_for(address,path,self.repeat_items.get(&address)?,vars,snapshot)
    }
    fn version_for(&self,address:usize,path:&str,deps:&DependencyPlan,vars:&dyn VarRead,snapshot:impl Fn(&str)->Option<u64>)->Option<u64>{
        if deps.vars.is_empty()&&deps.datasets.is_empty(){return Some(self.generation);}
        Some(self.versions.borrow_mut().version_with_rows(address,path,&deps.vars,vars,&deps.datasets,snapshot))
    }
    /// The table's stable row key includes the canonical ID, document scope
    /// and complete lexical instance path. The inputs describe only the
    /// displayed cells, evaluated units, alignment and selected state.
    pub fn table_row_version<'a>(&self,node:&Node,row_key:&str,inputs:impl Iterator<Item=Option<&'a RuntimeValue>>)->u64 {
        debug_assert!(matches!(node,Node::DataTable{..}));
        self.versions.borrow_mut().version_inputs(address(node),row_key,inputs,std::iter::empty())
    }
    pub fn begin_items(&self,node:&Node)->Option<u64>{
        (matches!(node,Node::DataTable{..})||self.repeat_items.contains_key(&address(node)))
            .then(||self.versions.borrow().clock)
    }
    pub fn finish_items(&self,node:&Node,parent:&str,since:u64){
        let separator=match node{Node::DataTable{..}=>"-row-",Node::Repeat{..}=>"-item-",_=>unreachable!("item memo node")};
        self.versions.borrow_mut().release_untouched_items(address(node),parent,separator,since);
    }
    #[cfg(any(test, feature="test-support"))]
    pub fn version_at(&self,node:&Node,path:&str,vars:&dyn VarRead)->Option<u64>{self.version_with_rows(node,path,vars,|_|None)}
    #[cfg(any(test, feature="test-support"))]
    pub fn version(&self,node:&Node,vars:&dyn VarRead)->Option<u64>{self.version_at(node,"",vars)}

}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn responsive_bars_have_one_comparison_width() {
        fn view(_: &(), _: &mut rune::Cx<()>) -> rune::El {
            let k = crate::visual_style::controls(&rune_kit::Kit::neutral(true));
            rune_kit::BarChart::new("compare").stacked_labels()
                .bar("A very long label that must not squeeze the comparison track", -12345.0)
                .bar("B", 5.0).bar("C", 1000000.0).build(&k)
        }
        for width in [230.0, 420.0, 720.0] {
            let mut rt = rune::Runtime::new((), view, (width, 500.0), rune::Env::new(true, 1.0));
            rt.frame(0.0);rt.settle_all();
            let elements=rt.elements();
            let track=|i|elements.iter().find(|e|e.key.as_deref()==Some(&format!("compare-track-{i}"))).expect("track").rect;
            let first=track(0);assert!((first[2]-width).abs()<0.5,"{first:?} width={width}");
            for i in [1,2]{let r=track(i);assert!((r[0]-first[0]).abs()<0.5&&(r[2]-first[2]).abs()<0.5,"{first:?} {r:?}");}
        }
    }
    #[test]
    fn dynamic_item_projection_dependencies_are_tracked() {
        let source="state rows=[record({label:'A',value:1})];state other=false;<Column><Metrics items={rows}/><Donut title='Share' items={rows}/></Column>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let first=plan.version(node,state).unwrap();let mut vars=state.clone();
        vars.insert("other".into(),RuntimeValue::Bool(true));assert_eq!(plan.version(node,&vars),Some(first));
        let ty=crate::runtime_value::ValueType::of(&state["rows"].array_at(0).unwrap());
        vars.insert("rows".into(),RuntimeValue::array(Some(ty),vec![]).unwrap());assert_ne!(plan.version(node,&vars),Some(first));
    }
    #[test]
    fn reactive_numeric_props_invalidate_pure_subtrees() {
        let source="state cap=10;state h=200;state d=[0,1];state other=0;<Column><Progress label='p' value={1} max={cap}/><Heatmap title='h' xDomain={d} yDomain={[0,1]} height={h} value={x+y}/><Parametric title='p' domain={d} height={h} series={[{name:'p',x:t,y:t*t}]}/></Column>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let original=plan.version(node,state).unwrap();let mut vars=state.clone();vars.insert("other".into(),RuntimeValue::Num(1.));assert_eq!(plan.version(node,&vars),Some(original));
        for (name,value) in [("cap",RuntimeValue::Num(20.)),("h",RuntimeValue::Num(300.)),("d",RuntimeValue::array(None,vec![RuntimeValue::Num(0.),RuntimeValue::Num(2.)]).unwrap())] {
            let mut vars=state.clone();vars.insert(name.into(),value);assert_ne!(plan.version(node,&vars),Some(original),"Dependency {name}");
        }
    }
    #[test]
    fn nested_chart_text_properties_invalidate_pure_subtrees() {
        let source="state caption='Latency';state axis='Time';state irrelevant=0;<Column><Metrics items={[{label:caption,value:8}]}/><Donut title='Share' items={[{label:caption,value:1}]}/><Parametric title='Curve' xLabel={axis} domain={[0,1]} series={[{name:caption,x:t,y:t*t}]}/><Heatmap title='Surface' yLabel={axis} xDomain={[0,1]} yDomain={[0,1]} value={x+y}/></Column>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let before=plan.version(node,state).unwrap();
        let mut vars=state.clone();vars.insert("irrelevant".into(),RuntimeValue::Num(9.));assert_eq!(plan.version(node,&vars),Some(before));
        vars.insert("axis".into(),RuntimeValue::Text("Position".into()));assert_ne!(plan.version(node,&vars),Some(before));
        vars=state.clone();vars.insert("caption".into(),RuntimeValue::Text("Memory".into()));assert_ne!(plan.version(node,&vars),Some(before));
    }
    #[test]
    fn collection_graphics_memo_tracks_outer_and_inner_sources_without_local_names(){
        let source="state rows=[record({bits:[1,2]})];state n=2;state irrelevant=0;<Graphics width={200} height={100}><SceneGroup each={rows} capacity={1} as='r' indexAs='i'><SceneGroup each={filter(r.bits,b=>b<=n)} capacity={2} as='b' indexAs='j' columns={2} cellSize={[40,40]}><SceneBlock>{b+i+j}</SceneBlock></SceneGroup></SceneGroup></Graphics>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        assert_eq!(&plan.dependencies.get(&address(node)).unwrap().vars,&vec!["n".to_owned(),"rows".to_owned()]);
        let before=plan.version(node,state).unwrap();let mut vars=state.clone();vars.insert("irrelevant".into(),RuntimeValue::Num(1.));assert_eq!(plan.version(node,&vars),Some(before));
        vars.insert("n".into(),RuntimeValue::Num(1.));assert_ne!(plan.version(node,&vars),Some(before));
        vars=state.clone();let ty=crate::runtime_value::ValueType::of(&state["rows"].array_at(0).unwrap());vars.insert("rows".into(),RuntimeValue::array(Some(ty),vec![]).unwrap());assert_ne!(plan.version(node,&vars),Some(before));
    }
    #[test]
    fn scene_key_dependencies_are_scoped(){
        let source="state ids=['a','b'];state prefix='x';state irrelevant=0;<Graphics><SceneGroup each={ids} capacity={2} as='item' key={concat(prefix,item)} columns={2} cellSize={[40,40]}><SceneBlock>{item}</SceneBlock></SceneGroup></Graphics>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        assert_eq!(&plan.dependencies.get(&address(node)).unwrap().vars,&vec!["ids".to_owned(),"prefix".to_owned()]);
        let before=plan.version(node,state).unwrap();let mut vars=state.clone();vars.insert("irrelevant".into(),RuntimeValue::Num(2.));assert_eq!(plan.version(node,&vars),Some(before));vars.insert("prefix".into(),RuntimeValue::Text("y".into()));assert_ne!(plan.version(node,&vars),Some(before));
    }
    #[test]
    fn pure_graphics_dependencies_cover_nested_geometry_paint_and_label_scope(){
        let source=r#"state tx=30;state ty=20;state angle=0;state zoom=1;state shown=true;state count=2;state radius=5;state fill='#257b83';state stroke='#fff';state leafAngle=0;state leafScale=1;state leafX=0;state leafShown=true;state text='A';state labelX=5;state labelWidth=70;state labelShown=true;state labelColor='ink';state labelCount=1;state labelValue=10;state unrelated=0;
        <Graphics width={360} height={200}>
          <SceneGroup translate={[tx,ty]} rotation={angle} scale={zoom} visible={shown}>
            <SceneShape id='circle' repeat={{count:count,limit:4}} geometry={{kind:'circle',center:[20+shape_index*15,20],radius:radius}} fill={fill} stroke={stroke} rotation={leafAngle} scale={leafScale} translate={[leafX,0]} visible={leafShown}/>
            <SceneLabel at={[labelX,50]} size={[labelWidth,20]} text='{{text}}' visible={labelShown} color={labelColor}/>
            <SceneLabel repeat={{count:labelCount,limit:4}} at={[shape_index*20,80]} size={[20,20]} value={labelValue+shape_index}/>
          </SceneGroup>
        </Graphics>"#;
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let keys=&plan.dependencies.get(&address(node)).unwrap().vars;
        assert_eq!(keys.len(),state.len()-1);assert!(!keys.contains(&"shape_index".into()));
        for (k,v) in state{
            let first=plan.version(node,state).unwrap();
            let next=match v{RuntimeValue::Num(n)=>RuntimeValue::Num(n+1.),RuntimeValue::Text(t)=>RuntimeValue::Text(format!("{t}x")),RuntimeValue::Bool(b)=>RuntimeValue::Bool(!b),_=>unreachable!()};
            let mut vars=state.clone();vars.insert(k.clone(),next);
            assert_eq!(plan.version(node,&vars)==Some(first),k=="unrelated","{k}");
        }
        let path=RenderPlan::new(crate::dsl::parse("state ax=1;state bx=2;state cx=3;state dx=4;state ex=5;state fx=6;state gx=7;<Graphics width={200} height={200}><SceneShape id='path' geometry={{kind:'path',start:[ax,0],segments:[{kind:'line',to:[bx,0]},{kind:'quad',control:[cx,0],to:[dx,0]},{kind:'cubic',control1:[ex,0],control2:[fx,0],to:[gx,0]}]}} stroke='#fff'/></Graphics>").unwrap());
        let Node::Document{state,children,..}=path.root()else{panic!()};
        assert_eq!(path.dependencies.get(&address(&children[0])).unwrap().vars.len(),state.len());
    }
    #[test]
    fn graphics_memo_excludes_external_runtime_dependencies(){
        for source in [
            "state picked='';<Graphics width={200} height={200} selection='picked'><SceneShape id='p' geometry={{kind:'circle',center:[10,10],radius:5}} fill='#fff' selectable={true}/></Graphics>",
            "state n=0;<Graphics width={200} height={200}><SceneShape id='p' geometry={{kind:'circle',center:[10,10],radius:5}} fill='#fff' onClick={()=>setN(n+1)}/></Graphics>",
            "<Graphics width={200} height={200} timeline={{duration:2}}><SceneShape id='p' geometry={{kind:'circle',center:[10,10],radius:5}} fill='#fff'/></Graphics>",
            "<Graphics width={200} height={200}><SceneLabel at={[10,10]} size={[100,50]} tex='x^2'/></Graphics>",
        ]{
            let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
            let (node,vars)=match plan.root(){Node::Document{state,children,..}=>(&children[0],state.clone()),node=>(node,Vars::new())};
            assert_eq!(plan.version(node,&vars),None,"{source}");
        }
    }
    #[test]
    fn layout_style_expressions_participate_in_memo_dependencies(){
        let plan=RenderPlan::new(crate::dsl::parse("state n=100;state o=1;state fill='panel';state off=0;state r=8;state unrelated=0;<Box widthPx={n} opacity={o} background={fill} offset={[off,0]} radius={r}/>").unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};
        let before=plan.version(&children[0],state).unwrap();
        let mut vars=state.clone();vars.insert("unrelated".into(),RuntimeValue::Num(2.));assert_eq!(plan.version(&children[0],&vars),Some(before));
        for (key,value) in [("n",RuntimeValue::Num(101.)),("o",RuntimeValue::Num(0.5)),("fill",RuntimeValue::Text("edge".into())),("off",RuntimeValue::Num(5.)),("r",RuntimeValue::Num(9.))] {
            let mut vars=state.clone();vars.insert(key.into(),value);assert_ne!(plan.version(&children[0],&vars),Some(before),"{key}");
        }
    }
    #[test]
    fn expanded_layout_and_shortcut_properties_invalidate_pure_containers(){
        let source="state gap=12;state count=2;state weight=1;state width=80;state ink='#fff';state border=1;state other=0;<Column gap={gap}><Grid columns={count}><Box direction='row' padding={gap} border={{color:ink,width:border}}><Box flex={weight} minWidth={width}/><Box flex={1}/></Box></Grid></Column>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());let Node::Document{state,children,..}=plan.root()else{panic!()};
        let root=&children[0];
        for (name,value) in state {let before=plan.version(root,state).unwrap();let mut vars=state.clone();vars.insert(name.clone(),match value{RuntimeValue::Num(n)=>RuntimeValue::Num(n+1.),RuntimeValue::Text(_)=>RuntimeValue::Text("#aaa".into()),_=>panic!()});assert_eq!(plan.version(root,&vars)==Some(before),name=="other","{name}");}
    }
    #[test]
    fn computed_text_uses_shared_dependency_plan() {
        let source = r#"state n=2;state other=0;<Column><Text>Squared: {n*n}</Text><Text>Constant</Text></Column>"#;
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let Node::Column{children,..}=&children[0]else{panic!()};
        let mut vars=state.clone();let first=plan.version(&children[0],&vars);let constant=plan.version(&children[1],&vars);
        vars.insert("other".into(),RuntimeValue::Num(9.));assert_eq!(plan.version(&children[0],&vars),first);
        vars.insert("n".into(),RuntimeValue::Num(3.));assert_ne!(plan.version(&children[0],&vars),first);assert_eq!(plan.version(&children[1],&vars),constant);
    }
    #[test]
    fn vector_dependencies_hash_contents_and_signed_zero() {
        let plan=RenderPlan::new(crate::dsl::parse("state samples=[0,2];state other=0;<Value label='Value' value={samples[0]}/>").unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};
        let mut vars=state.clone();let first=plan.version(&children[0],&vars).unwrap();
        vars.insert("other".into(),RuntimeValue::Num(7.));assert_eq!(plan.version(&children[0],&vars),Some(first));
        vars.insert("samples".into(),RuntimeValue::Vector(crate::number_vector::NumberVector::new(vec![-0.,2.]).unwrap()));
        let second=plan.version(&children[0],&vars).unwrap();assert_ne!(first,second);
        vars.insert("samples".into(),RuntimeValue::Vector(crate::number_vector::NumberVector::new(vec![-0.,2.]).unwrap()));
        assert_eq!(plan.version(&children[0],&vars),Some(second));
    }
    #[test]
    fn compound_dependencies_hash_nested_contents_and_lexical_captures(){
        let plan=RenderPlan::new(crate::dsl::parse("state x=2;state rows=[record({score:0})];state unrelated=0;<Value label='Query' value={map(rows,r=>r.score+x)}/>").unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];let mut vars=state.clone();let first=plan.version(node,&vars).unwrap();
        assert_eq!(&plan.dependencies.get(&address(node)).unwrap().vars,&vec!["rows".to_owned(),"x".to_owned()]);
        vars.insert("unrelated".into(),RuntimeValue::Num(9.));assert_eq!(plan.version(node,&vars),Some(first));
        vars.insert("rows".into(),serde_json::from_str(r#"[{"record":{"score":-0.0}}]"#).unwrap());let second=plan.version(node,&vars).unwrap();assert_ne!(first,second);
        vars.insert("x".into(),RuntimeValue::Num(3.));assert_ne!(plan.version(node,&vars),Some(second));
    }
    #[test]
    fn leaf_versions_track_only_declared_inputs_and_keep_source_identity() {
        let source = r#"{"type":"document","state":{"n":0,"x":0,"label":"a"},"children":[{"type":"text","text":"{{label}}"},{"type":"value","label":"v","value":{"var":"n"}},{"type":"heatmap","title":"Grid {{label}}","x_domain":[0,1],"y_domain":[0,1],"value":{"op":"add","args":[{"var":"x"},{"var":"n"}]}},{"type":"button","label":"Reset","action":{"kind":"reset"}}]}"#;
        let plan = RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document { state, children, .. } = plan.root() else { panic!() };
        let mut vars=state.clone();
        let versions=|vars:&Vars|children.iter().map(|n|plan.version(n,vars)).collect::<Vec<_>>();
        let first=versions(&vars);
        vars.insert("x".into(),RuntimeValue::Num(7.));assert_eq!(first,versions(&vars));
        vars.insert("n".into(),RuntimeValue::Num(-0.));let changed=versions(&vars);assert_eq!(first[0],changed[0]);assert_ne!(first[1],changed[1]);assert_ne!(first[2],changed[2]);assert_eq!(first[3],None);
        vars.remove("label");let changed2=versions(&vars);assert_ne!(changed[0],changed2[0]);assert_ne!(changed[2],changed2[2]);
        let copy=plan.clone();assert_eq!(plan.version(&children[0],&vars),copy.version(&children[0],&vars));
        let another=RenderPlan::new(crate::dsl::parse(source).unwrap());let Node::Document{children:other,..}=another.root() else{panic!()};assert_ne!(plan.version(&children[0],&vars),another.version(&other[0],&vars));
    }
    #[test]
    #[ignore = "manual paired render dependency profile"]
    fn profile_render_versions_v88() {
        let plan=RenderPlan::new(crate::dsl::parse("state rows=[record({id:'a',score:0,label:'a'})];state phase=0;<Value label='Query' value={sum(map(rows,r=>r.score))+phase}/>").unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let mut vars=state.clone();
        let rows=(0..48).map(|i|RuntimeValue::record(Vars::from([("id".into(),RuntimeValue::Text(format!("row-{i}"))),("score".into(),RuntimeValue::Num(i as f64)),("label".into(),RuntimeValue::Text("moderately long stable label".into()))])).unwrap()).collect();
        vars.insert("rows".into(),RuntimeValue::array(None,rows).unwrap());
        for changing in [false,true] {
            for i in 0..100 {if changing{*vars.get_mut("phase").unwrap()=RuntimeValue::Num(i as f64);}std::hint::black_box(plan.version(node,&vars));}
            let start=std::time::Instant::now();let stats=crate::test_alloc::measure(||for i in 0..20000 {if changing{*vars.get_mut("phase").unwrap()=RuntimeValue::Num(i as f64);}std::hint::black_box(plan.version(node,&vars));});
            println!("render versions changing={changing}: elapsed_ms={:.3} alloc={} realloc={} requested={} live={} peak={}",start.elapsed().as_secs_f64()*1000.,stats.allocations,stats.reallocations,stats.requested,stats.live_delta,stats.peak_delta);
        }
    }

    #[test]
    fn exact_versions_are_path_scoped_bounded_and_rebase_equal_values_v88(){
        let plan=RenderPlan::new(crate::dsl::parse("state xs=[0,2];<Value label='Value' value={xs[0]}/>").unwrap());
        let Node::Document{state,children,..}=plan.root()else{panic!()};let node=&children[0];
        let mut vars=state.clone();let left=plan.version_at(node,"left",&vars).unwrap();
        vars.insert("xs".into(),RuntimeValue::Vector(crate::number_vector::NumberVector::new(vec![-0.,2.]).unwrap()));
        let right=plan.version_at(node,"right",&vars).unwrap();assert_ne!(left,right);
        assert_eq!(plan.version_at(node,"left",state),Some(left));assert_eq!(plan.version_at(node,"right",&vars),Some(right));
        let equal=RuntimeValue::Vector(crate::number_vector::NumberVector::new(vec![-0.,2.]).unwrap());
        assert!(equal.distinct_compound_storage(&vars["xs"]));vars.insert("xs".into(),equal);
        assert_eq!(plan.version_at(node,"right",&vars),Some(right));
        let cache=plan.versions.borrow();let snap=cache.nodes[&address(node)]["right"].inputs[0].0.as_ref().unwrap();
        assert!(!snap.distinct_compound_storage(&vars["xs"]));drop(cache);
        vars.remove("xs");let absent=plan.version_at(node,"right",&vars).unwrap();assert_ne!(right,absent);assert_eq!(plan.version_at(node,"right",&vars),Some(absent));
        for i in 0..MAX_VERSION_ENTRIES+4{plan.version_at(node,&format!("row-{i}"),state);}
        let cache=plan.versions.borrow();assert!(cache.count<=MAX_VERSION_ENTRIES&&cache.charge<=MAX_VERSION_CHARGE);drop(cache);
        assert_ne!(plan.version_at(node,"left",state),Some(left),"evicted token must never be reused");
    }
    #[test]
    fn exact_version_weight_bound_rejects_large_snapshot_v88(){
        let mut versions=Versions::default();let deps=vec!["large".to_owned()];let small=Vars::from([("large".into(),RuntimeValue::Text("small".into()))]);
        let kept=versions.version(1,"kept",&deps,&small);let charge=versions.charge;
        let vars=Vars::from([("large".into(),RuntimeValue::Text("x".repeat(MAX_VERSION_CHARGE)))]);
        let a=versions.version(1,"path",&deps,&vars);assert_eq!(versions.count,1);assert_eq!(versions.charge,charge);
        assert_ne!(versions.version(1,"path",&deps,&vars),a);assert_eq!(versions.version(1,"kept",&deps,&small),kept);
    }

    #[test]
    fn global_version_admission_never_reuses_stale_tokens_v89(){
        let root=std::sync::Arc::new(crate::cache_budget::CacheBudget::new(1000));let mut a=Versions::with_budget(root.clone());let mut b=Versions::with_budget(root.clone());
        let deps=vec!["x".to_owned()];let vars=Vars::from([("x".into(),RuntimeValue::Text("a".repeat(500)))]);
        let first=a.version(1,"a",&deps,&vars);assert_eq!(a.count,1);let charge=a.charge;assert!(charge>500&&charge<1000);
        let denied=b.version(2,"b",&deps,&vars);assert_eq!(b.count,0);assert_ne!(denied,b.version(2,"b",&deps,&vars));assert_eq!(root.used(),charge);assert_eq!(a.version(1,"a",&deps,&vars),first);
        drop(a);assert_eq!(root.used(),0);let admitted=b.version(2,"b",&deps,&vars);assert_eq!(admitted,b.version(2,"b",&deps,&vars));assert_eq!(b.count,1);drop(b);assert_eq!(root.used(),0);
    }

    #[test]
    fn named_dataset_render_dependencies_use_snapshot_identity_v92(){
        let source="collection runs={schema:{score:'number'},capacity:2,rows:[{id:'a',values:{score:1}}]};state other=0;state threshold=0;<Column><DataTable each={runs} columns={[{field:'score',label:'Score'}]}/><For each={runs} as='run' filter={run.score>=threshold}><Value label='Score' value={run.score}/></For></Column>";
        let plan=RenderPlan::new(crate::dsl::parse(source).unwrap());
        let Node::Document{state,children,datasets,..}=plan.root()else{panic!()};let node=&children[0];
        let original=datasets["runs"].initial_snapshot().identity();
        let mut vars=state.clone();let first=plan.version_with_rows(node,"root",&vars,|_|Some(original)).unwrap();
        vars.insert("other".into(),RuntimeValue::Num(1.));assert_eq!(plan.version_with_rows(node,"root",&vars,|_|Some(original)),Some(first));
        let new=crate::collection::RowSnapshot::from(datasets["runs"].initial().to_vec()).identity();
        let next=plan.version_with_rows(node,"root",&vars,|_|Some(new)).unwrap();assert_ne!(next,first);
        vars.insert("threshold".into(),RuntimeValue::Num(2.));assert_ne!(plan.version_with_rows(node,"root",&vars,|_|Some(new)),Some(next));
        assert_eq!(plan.dependencies[&address(node)].datasets,vec!["runs".to_owned()]);
    }

    #[test]
    fn unmounted_item_versions_release_only_the_rebuilt_list_v93(){
        let budget=std::sync::Arc::new(crate::cache_budget::CacheBudget::new(1024*1024));
        let mut versions=Versions::with_budget(budget.clone());
        let value=RuntimeValue::Text("payload".repeat(16));
        let update=|v:&mut Versions,node,path|v.version_inputs(node,path,std::iter::once(Some(&value)),std::iter::empty());
        let parent=update(&mut versions,1,"root-0");
        let first=update(&mut versions,1,"v-1-0-root-0-row-61");
        let removed=update(&mut versions,1,"v-1-0-root-0-row-62");
        let other=update(&mut versions,1,"v-1-0-root-0-2-row-61");
        let different=update(&mut versions,2,"v-1-0-root-0-row-61");
        let before=versions.charge;let start=versions.clock;
        assert_eq!(update(&mut versions,1,"v-1-0-root-0-row-61"),first);
        versions.release_untouched_items(1,"v-1-0-root-0","-row-",start);
        assert_eq!(versions.count,4);assert!(versions.charge<before);
        assert_eq!(update(&mut versions,1,"root-0"),parent);
        assert_eq!(update(&mut versions,1,"v-1-0-root-0-2-row-61"),other);
        assert_eq!(update(&mut versions,2,"v-1-0-root-0-row-61"),different);
        assert_ne!(update(&mut versions,1,"v-1-0-root-0-row-62"),removed);
    }

}
