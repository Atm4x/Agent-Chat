use crate::environment::{VarRead,InlineBindings,Overlay,SceneFrame};
use crate::{dsl::{Expr,RuntimeValue,Vars},presentation::{ControlEventContext,Scope,VisualState,BG,EDGE,INK,MUTED,ACCENT,c,label},ui::State};
use rune::{El,Shape,LineCap,canvas,col,row};
use rune_kit::{ScrollBar,ScrollBarStyle};
use crate::graphics_model::*;
use std::{collections::HashMap,fmt::Write,time::Instant,sync::OnceLock};

type Point=[f32;2];
type Key=(Scope,String);
fn num(e:&Expr,v:&dyn VarRead)->Result<f32,String>{let x=e.eval(v)?.num().ok_or("Graphics expected number")?;if x.abs()>10000.{return Err("Graphics coordinate out of range".into());}Ok(x as f32)}
fn point(e:&[Expr;2],v:&dyn VarRead)->Result<Point,String>{Ok([num(&e[0],v)?,num(&e[1],v)?])}
fn lerp(a:Point,b:Point,t:f32)->Point{[a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t]}
fn circle_samples()->&'static [Point;48]{
    static SAMPLES:OnceLock<[Point;48]>=OnceLock::new();
    SAMPLES.get_or_init(||std::array::from_fn(|i|{let t=i as f32*std::f32::consts::TAU/48.;[t.cos(),t.sin()]}))
}
fn corner_samples()->&'static [Point;36]{
    static SAMPLES:OnceLock<[Point;36]>=OnceLock::new();
    SAMPLES.get_or_init(||std::array::from_fn(|k|{let i=k/9;let j=k%9;let a=(i as f32-1.+j as f32/8.)*std::f32::consts::FRAC_PI_2;[a.cos(),a.sin()]}))
}
#[path="graphics_geometry.rs"] mod geometry_cache;
use geometry_cache::{Recipe,Contour,GeometryCache};
use agent_chat_presentation::graphics_projection as projection_cache;
use projection_cache::PreparedGeometry;
#[cfg(test)]
fn geometry(g:&Geometry,v:&dyn VarRead)->Result<(Vec<Point>,bool),String>{Ok(Recipe::resolve(g,v)?.contour())}
fn visit_dashes(points:&[Point],closed:bool,dash:[f32;2],budget:&mut usize,mut emit:impl FnMut(Vec<Point>))->Result<(),String>{
    let mut run=Vec::new();let mut draw=true;let mut remaining=dash[0];
    for i in 0..if closed{points.len()}else{points.len().saturating_sub(1)}{let a=points[i];let b=points[(i+1)%points.len()];let len=(b[0]-a[0]).hypot(b[1]-a[1]);if len<1e-5{continue;}let mut at=0.;while at<len{if *budget==0{return Err("Dashed stroke budget exceeded".into());}*budget-=1;let end=(at+remaining).min(len);if draw{if run.is_empty(){run.push(lerp(a,b,at/len));}run.push(lerp(a,b,end/len));}remaining-=end-at;at=end;if remaining<1e-4{if draw&&!run.is_empty(){emit(std::mem::take(&mut run));}draw=!draw;remaining=dash[if draw{0}else{1}];}}}
    if !run.is_empty(){emit(run);}Ok(())
}
#[cfg(test)]
fn dashed(points:&[Point],closed:bool,dash:[f32;2],budget:&mut usize)->Result<Vec<Vec<Point>>,String>{
    let mut result=Vec::new();visit_dashes(points,closed,dash,budget,|run|result.push(run))?;Ok(result)
}
fn arrow(points:&[Point],width:f32)->Option<Vec<Point>>{let b=*points.last()?;let a=points.iter().rev().skip(1).find(|p|(p[0]-b[0]).hypot(p[1]-b[1])>1e-4)?;let l=(b[0]-a[0]).hypot(b[1]-a[1]);let ux=(b[0]-a[0])/l;let uy=(b[1]-a[1])/l;let length=(width*4.).max(7.);let half=length*0.42;Some(vec![b,[b[0]-length*ux-half*uy,b[1]-length*uy+half*ux],[b[0]-length*ux+half*uy,b[1]-length*uy-half*ux]])}
fn scene_text_style(label:&SceneLabel,scale:f32)->rune::TextStyle{
    let size=label.font_size*scale;
    rune::TextStyle::new(size,label.weight).lh(size*1.25)
}
fn fit_native_scene(spec:&GraphicsSpec,vars:&dyn VarRead,available:f32)->Result<Option<GraphicsSpec>,String>{
    let measure=|label:&SceneLabel,text:&str,width:Option<f32>|{
        let style=scene_text_style(label,1.);
        rune::text::measure_with(text,&[],style,width,rune::text::RichLayoutOptions::new().wrap_anywhere())
    };
    if let Some(plan)=&spec.dag{return plan.fit(spec,vars,available,&measure).map(Some);}
    spec.fit_flow_using(vars,available,Some(&measure))
}
// A fixed scene's geometry is authored independently of its text. Shape and
// connector bounds stay unchanged: only complete lines from Rune's native text
// layout may occupy the label's inset box.
fn fixed_scene_text(value:String,style:rune::TextStyle,width:f32,height:f32,line_height:f32)->El{
    let (wrapped_width,wrapped_height)=rune::text::measure_with(
        &value,&[],style,Some(width.max(0.)),rune::text::RichLayoutOptions::new());
    let lines=((height+0.001)/line_height).floor() as usize;
    if width<=0.||lines==0 {
        return col().role("text").label(&value).help(value);
    }
    if wrapped_height<=height+0.001 && wrapped_width<=width+0.001 {
        return rune::text(value).font(style).wrap();
    }
    // Clamp only overflowing labels. Word wrapping with grapheme fallback
    // also keeps very long names from spilling past the right edge. Rune's
    // elision is visual; accessible text retains the original full string.
    rune::text(value.clone()).font(style).wrap_anywhere().max_lines(lines).help_when_truncated(value)
}
fn scene_label(l:&SceneLabel,vars:&dyn VarRead,w:f32,h:f32,transform:Option<SceneTransform>,label_scale:f32,intrinsic:bool)->Result<Option<(El,Option<String>)>,String>{
    if let Some(e)=&l.visible{if !e.eval(vars)?.boolean().ok_or("Graphics label visibility requires boolean")?{return Ok(None);}}
    let [mut x,mut y]=point(&l.at,vars)?;let [lw,lh]=point(&l.size,vars)?;
    if lw<=0.||lh<=0.{return Err("Invalid graphics label size".into());}
    // Grouped labels are upright annotations, anchored by the transformed center.
    if let Some(t)=transform{let center=t.apply([x+lw/2.,y+lh/2.])?;x=center[0]-lw/2.;y=center[1]-lh/2.;}
    if x<0.||y<0.||x+lw>w+0.01||y+lh>h+0.01{
        if transform.is_some(){return Ok(None);}
        return Err("Graphics label must fit in scene bounds".into());
    }
    let ink=resolve_paint_with(&l.color,vars,crate::layout_model::color,|color|Ok(crate::layout_ui::ink(color)))?;
    let alignment=match l.align{crate::layout_model::Alignment::Start=>rune::Align::Start,crate::layout_model::Alignment::End=>rune::Align::End,_=>rune::Align::Center};
    let layout_scale=label_scale;
    let label_scale=((layout_scale.clamp(0.1,1.))*100.).round()/100.;
    let font_size=l.font_size*label_scale;
    let padding=l.inset.min(lw/4.).min(lh/4.)*label_scale;
    // In a short block, spend vertical inset on the first complete line instead
    // of hiding text that fits the block itself. Horizontal inset remains intact.
    let vertical_padding=if intrinsic||l.tex.is_some(){padding}else{
        padding.min(((lh*layout_scale-font_size*1.25)/2.).max(0.))
    };
    let mut caption=None;
    let content=if let Some(tex)=&l.tex{
        rune_kit::math::scene_formula(tex,font_size,ink)
    }else{
        let value=l.resolved_text(vars)?;
        if l.block_target.is_some(){
            caption=Some(value.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect());
        }
        let style=scene_text_style(l,label_scale);
        let text=if intrinsic{
            rune::text(value).font(style).wrap_anywhere()
        }else{
            fixed_scene_text(value,style,lw*layout_scale-2.*padding,lh*layout_scale-2.*vertical_padding,font_size*1.25)
        };
        text.color(ink).align(alignment).align_y(rune::Align::Center).w_full().h_full()
    };
    Ok(Some((col().absolute(0.,0.).w_full().h_full().gap(0.).child(col().h_frac(y/h)).child(row().w_full().h_frac(lh/h).gap(0.).child(col().w_frac(x/w)).child(col().w_frac(lw/w).h_full().clip_rounded(0.).px(padding).py(vertical_padding).child(content))),caption)))
}
#[derive(Clone)]
struct Hit {id:String,index:Option<usize>,points:Contour,closed:bool,filled:bool,stroke:f32,event:std::sync::Arc<crate::dsl::ChangeHandler>,selectable:bool}
fn instance_id(template:&str,keys:&[String],index:Option<usize>)->String{
    let mut id=template.to_owned();
    if !keys.is_empty(){
        id.push_str("#g");
        for key in keys{write!(&mut id,"{}:{key}",key.len()).expect("string write");}
        if let Some(i)=index{write!(&mut id,"#i{i}").expect("string write");}
    }else if let Some(i)=index{write!(&mut id,"#{i}").expect("string write");}
    id
}
struct ProjectedShape<'a>{
    primitive:&'a Primitive,mark:Hit,local:Option<std::sync::Arc<SceneFrame<'a>>>,highlight:bool,fill:Option<rune::Color>,stroke:Option<rune::Color>,area:Option<rune::Area>,simple_fill:bool,
}
impl ProjectedShape<'_>{
    fn interactive(&self)->bool{self.mark.selectable||!self.mark.event.is_empty()}
}
fn visit_shapes<'a>(leaves:Vec<ShapeLeaf<'a>>,root:&dyn VarRead,selection:bool,mut cache:Option<&mut GeometryCache>,scene_hint:Option<u64>,mut visit:impl FnMut(ProjectedShape<'a>))->Result<(),String>{
    use std::hash::{Hash,Hasher};
    for (p,parent,local,keys) in leaves{
        let highlight=local.is_none()||!keys.is_empty()&&p.selectable;
        let vars=local.as_deref().map(|frame|frame as &dyn VarRead).unwrap_or(root);
        let count=p.repeat.as_ref().map(|r|r.count(vars)).transpose()?.unwrap_or(1);
        let hint=scene_hint.filter(|_|cache.is_some()).map(|scene|{let mut h=std::hash::DefaultHasher::new();scene.hash(&mut h);keys.hash(&mut h);h.finish()});
        let memo=hint.map(|_|p.projection.get_or_init(||projection_cache::GeometryMemo::new(p,crate::cache_budget::global())));
        for i in 0..count{
            let index=p.repeat.as_ref().map(|_|i);
            let indexed=InlineBindings([("shape_index",RuntimeValue::Num(i as f64))]);
            let env=Overlay{parent:vars,local:&indexed};
            let vars=if index.is_some(){&env as &dyn VarRead}else{vars};
            if let Some(e)=&p.visible{if !e.eval(vars)?.boolean().ok_or("Graphics visibility requires boolean")?{continue;}}
            let slot=hint.map_or(0,|h|h.wrapping_add(i as u64));
            let prepared=memo.and_then(|m|m.lookup(slot,parent,vars));
            let was_retained=prepared.is_some();
            let (pts,closed,world,retained_area)=if let Some(prepared)=prepared{
                (prepared.points,prepared.closed,None,prepared.area)
            }else{
                let recipe=Recipe::resolve(&p.geometry,vars)?;
                let transform=parent.compose(SceneTransform::resolve(p.translate.as_ref(),p.rotation.as_ref(),p.scale.as_ref(),vars)?);
                let (pts,closed,world)=if let Some(cache)=cache.as_deref_mut(){cache.project(recipe,transform)?}else{let (mut pts,closed)=recipe.contour();for q in &mut pts{*q=transform.apply(*q)?;}(Contour::Owned(pts),closed,None)};
                (pts,closed,world,None)
            };
            let fill=p.fill.as_ref().map(|e|resolve_paint_with(e,vars,valid_color,|s|rune::color::hex(s).ok_or("Invalid fill".into()))).transpose()?;
            let stroke=p.stroke.as_ref().map(|e|resolve_paint_with(e,vars,valid_color,|s|rune::color::hex(s).ok_or("Invalid stroke".into()))).transpose()?;
            let interactive=p.selectable||!p.on_click.is_empty();
            let id=if interactive||selection&&highlight{instance_id(&p.id,&keys,index)}else{String::new()};
            let mark=Hit{id,index,points:pts,closed,filled:closed&&fill.is_some(),stroke:if stroke.is_some(){p.stroke_width}else{0.},event:p.on_click.clone(),selectable:p.selectable};
            let opaque_fill=mark.filled&&fill.is_some_and(|ink|ink.a>0.0005);
            // Rune may retain this Shape and repaint it for scroll/clip changes
            // without calling this builder again. Do not leave a compound fill
            // unprepared solely because its world key is still on probation.
            let area=if opaque_fill{retained_area.or_else(||world.and_then(|key|cache.as_deref_mut().and_then(|cache|cache.area(key)))).or_else(|| {
                (cache.is_some() && prepare_cold_compound() && !geometry_cache::certified_simple_contour(&mark.points)).then(|| {
                    rune::Area::new(&rune::Path::new().polygon(mark.points.to_vec()),rune::FillRule::EvenOdd)
                })
            })}else{None};
            // A retained filled contour must own its prepared Area. A contour
            // first observed with transparent paint waits for an opaque fill.
            if !was_retained&&world.is_some()&&(!closed||p.fill.is_none()||area.is_some()){
                if let Some(memo)=memo{memo.retain(slot,parent,vars,PreparedGeometry{points:mark.points.clone(),closed,area:area.clone()});}
            }
            let simple_fill=cache.is_some()&&area.is_none()&&opaque_fill&&geometry_cache::certified_simple_contour(&mark.points);
            visit(ProjectedShape{primitive:p,mark,local:if interactive{local.clone()}else{None},highlight,fill,stroke,area,simple_fill});
        }
    }
    Ok(())
}
fn prepare_cold_compound()->bool{
    #[cfg(feature="ui-turn-diagnostic-snapshot")]
    {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        return *ENABLED.get_or_init(|| !(std::env::args().any(|a| a=="--ui-turn-snapshot")
            && std::env::var_os("AGENT_CHAT_TURN_BASELINE").is_some()));
    }
    #[cfg(not(feature="ui-turn-diagnostic-snapshot"))]
    true
}
#[derive(Clone,Copy)]
enum Activation { Pointer { point:Point, scene:[f32;2] }, Keyboard }
fn current_target_mutation(spec:&GraphicsSpec,vars:&dyn VarRead,defaults:&Vars,expected:&str,activation:Activation)->Result<crate::data_ui::ResolvedMutation,String>{
    let mut picked=None;
    visit_shapes(spec.resolve_leaves(vars)?.shapes,vars,false,None,None,|p|{
        if !p.interactive(){return;}
        match activation {
            // Paint order is unchanged: the last overlapping interactive
            // shape wins, even when it is not the expected old target.
            Activation::Pointer{point,..} if hit(&p.mark,point)=>picked=Some(p),
            Activation::Keyboard if picked.is_none()&&p.mark.id==expected&&keyboard_bounds(&p.mark,spec.width,spec.height).is_some()=>picked=Some(p),
            _=>{},
        }
    })?;
    let picked=picked.filter(|p|p.mark.id==expected).ok_or("Graphics target moved or is no longer available")?;
    let vars=picked.local.as_deref().map(|frame|frame as &dyn VarRead).unwrap_or(vars);
    let indexed=InlineBindings([("shape_index",RuntimeValue::Num(picked.mark.index.unwrap_or(0) as f64))]);
    let env=Overlay{parent:vars,local:&indexed};
    let vars=if picked.mark.index.is_some(){&env as &dyn VarRead}else{vars};
    let (mut updates,edits)=crate::data_ui::resolve_mutation(defaults,vars,&picked.mark.event.values,&picked.mark.event.edits)?;
    if picked.mark.selectable{if let Some(v)=&spec.selection{updates.insert(v.clone(),RuntimeValue::Text(picked.mark.id.clone()));}}
    Ok((updates,edits))
}
#[cfg(test)]
fn current_hit_mutation(spec:&GraphicsSpec,vars:&dyn VarRead,defaults:&Vars,expected:&str,point:Point)->Result<crate::data_ui::ResolvedMutation,String>{
    current_target_mutation(spec,vars,defaults,expected,Activation::Pointer{point,scene:[spec.width,spec.height]})
}
struct SceneAction {
    context:ControlEventContext,
    spec:GraphicsSpec,
    key:Key,
    available:f32,
}
impl SceneAction {
    fn activate(&self,s:&mut State,id:&str,activation:Activation)->Result<(),String>{
        let scope=self.key.0;
        let mut vars=self.context.current(s,scope)?;
        if let Some(t)=self.spec.timeline{
            let time=s.visual.graphics.clocks.get(&self.key).map_or(0.,|(clock,_)|clock.time(Instant::now(),t));
            vars.insert("scene_time".into(),RuntimeValue::Num(time));vars.insert("scene_progress".into(),RuntimeValue::Num(time/t.duration));
        }
        let fitted=if self.spec.flow||self.spec.dag.is_some(){
            Some(fit_native_scene(&self.spec,&vars,self.available)?.ok_or("Graphics target is no longer available")?)
        }else{None};
        let spec=fitted.as_ref().unwrap_or(&self.spec);
        if let Activation::Pointer{scene,..}=activation{
            if [spec.width,spec.height]!=scene{return Err("Graphics layout changed before the click completed".into());}
        }
        let (updates,edits)=current_target_mutation(spec,&vars,&self.context.defaults,id,activation)?;
        self.context.commit_resolved(s,scope,updates,&edits)
    }
}
fn distance(p:Point,a:Point,b:Point)->f32{let d=[b[0]-a[0],b[1]-a[1]];let l=d[0]*d[0]+d[1]*d[1];let t=if l>0.{(((p[0]-a[0])*d[0]+(p[1]-a[1])*d[1])/l).clamp(0.,1.)}else{0.};let q=lerp(a,b,t);(p[0]-q[0]).hypot(p[1]-q[1])}
fn hit(h:&Hit,p:Point)->bool{
    let mut inside=false;let n=h.points.len();if n<2{return false;}
    for i in 0..if h.closed{n}else{n-1}{let a=h.points[i];let b=h.points[(i+1)%n];if h.stroke>0.&&distance(p,a,b)<=h.stroke/2.+2.{return true;}if h.filled&&(a[1]>p[1])!=(b[1]>p[1])&&p[0]<(b[0]-a[0])*(p[1]-a[1])/(b[1]-a[1])+a[0]{inside=!inside;}}
    h.filled&&inside
}
fn segment_intersects(a:Point,b:Point,lo:Point,hi:Point)->bool{
    let (mut t0,mut t1)=(0_f32,1_f32);
    for i in 0..2{
        let d=b[i]-a[i];
        if d.abs()<1e-6{if a[i]<lo[i]||a[i]>hi[i]{return false;}continue;}
        let x=(lo[i]-a[i])/d;let y=(hi[i]-a[i])/d;
        t0=t0.max(x.min(y));t1=t1.min(x.max(y));if t0>t1{return false;}
    }true
}
fn keyboard_bounds(mark:&Hit,w:f32,h:f32)->Option<[f32;4]>{
    if mark.points.len()<2||(!mark.filled&&mark.stroke<=0.){return None;}
    let margin=mark.stroke.max(0.)/2.;let lo=[-margin,-margin];let hi=[w+margin,h+margin];
    let n=mark.points.len();
    let crosses=(0..if mark.closed{n}else{n-1}).any(|i|segment_intersects(mark.points[i],mark.points[(i+1)%n],lo,hi));
    if !crosses&&!(mark.filled&&[[0.,0.],[w,0.],[w,h],[0.,h]].iter().any(|&p|hit(mark,p))){return None;}
    let mut bounds=[f32::INFINITY,f32::INFINITY,f32::NEG_INFINITY,f32::NEG_INFINITY];
    for p in mark.points.iter(){bounds[0]=bounds[0].min(p[0]-margin);bounds[1]=bounds[1].min(p[1]-margin);bounds[2]=bounds[2].max(p[0]+margin);bounds[3]=bounds[3].max(p[1]+margin);}
    Some([bounds[0].clamp(0.,w),bounds[1].clamp(0.,h),bounds[2].clamp(0.,w),bounds[3].clamp(0.,h)])
}
#[derive(Clone)]
struct KeyboardTarget { id:String, name:String, bounds:[f32;4] }
impl KeyboardTarget {
    fn from_hit(mark:&Hit,w:f32,h:f32,names:&HashMap<String,String>)->Option<Self>{Some(Self{id:mark.id.clone(),name:names.get(&mark.id).filter(|v|!v.is_empty()).cloned().unwrap_or_else(||mark.id.clone()),bounds:keyboard_bounds(mark,w,h)?})}
    fn label(&self)->&str{&self.name}
    fn center(&self)->Point{[(self.bounds[0]+self.bounds[2])/2.,(self.bounds[1]+self.bounds[3])/2.]}
}
#[derive(Clone)]
struct KeyboardFocus { scene:Key, id:String, highlight:bool }
#[derive(Clone,Copy)]
struct DagViewport { width:f32, height:f32 }
impl DagViewport {
    fn new(w:f32,h:f32,available:f32)->Self{Self{width:w.min(available.max(1.)),height:h.min(440.)}}
    fn reveal(self,tx:&mut rune::Tx,key:&str,target:&KeyboardTarget){let [x,y]=target.center();tx.scroll_to_instant(key,(x-self.width/2.).max(0.),(y-self.height/2.).max(0.));}
}
#[derive(Clone,Copy,Default)]
struct Clock{elapsed:f64,started:Option<Instant>}
impl Clock{fn time(&self,now:Instant,t:Timeline)->f64{let x=self.elapsed+self.started.map(|s|now.saturating_duration_since(s).as_secs_f64()).unwrap_or(0.);if t.looping{x.rem_euclid(t.duration)}else{x.min(t.duration)}}}
struct PressedTarget {id:String, scene:[f32;2], viewport:[f32;2]}
#[derive(Default)]
pub struct GraphicsState {#[cfg(test)] pub(crate) disable_projection_memo:bool,geometry:std::cell::RefCell<GeometryCache>,keyboard_focus:Option<KeyboardFocus>,pressed:HashMap<Key,PressedTarget>,clocks:HashMap<Key,(Clock,Timeline)>,games:HashMap<Key,crate::simulation::Simulation>,pub(crate) plots:HashMap<Key,Viewport>}
impl GraphicsState{
    fn focused_target(&self,key:&Key)->Option<&KeyboardFocus>{self.keyboard_focus.as_ref().filter(|f|&f.scene==key)}
    fn focus_target(&mut self,key:&Key,id:&str,highlight:bool){self.keyboard_focus=Some(KeyboardFocus{scene:key.clone(),id:id.into(),highlight});}
    fn clear_focus(&mut self,key:&Key){if self.focused_target(key).is_some(){self.keyboard_focus=None;}}
    pub fn active(&mut self,visible:bool,messages:&std::collections::HashSet<i64>)->bool{let now=Instant::now();let mut active=false;for ((s,_),(clock,t)) in &mut self.clocks{if clock.started.is_some(){let time=clock.time(now,*t);if !visible||!messages.contains(&s.message)||(!t.looping&&time>=t.duration){clock.elapsed=time;clock.started=None;active=true;}else{active=true;}}}for ((scope,_),game) in &mut self.games{if game.running {if !visible||!messages.contains(&scope.message){game.pause();}else{game.advance(now);}active=true;}}active}
    fn game(&mut self,key:Key,spec:crate::simulation::SimulationSpec)->&mut crate::simulation::Simulation{self.games.entry(key).or_insert_with(||crate::simulation::Simulation::new(spec))}
    fn toggle_game(&mut self,key:Key,spec:crate::simulation::SimulationSpec){let playing=self.games.values().filter(|g|g.running).count()+self.clocks.values().filter(|(c,_)|c.started.is_some()).count();let already=self.games.get(&key).is_some_and(|g|g.running);if already||playing<4{self.game(key,spec).toggle(Instant::now());}}
    fn toggle(&mut self,key:Key,t:Timeline){let playing=self.clocks.values().filter(|(c,_)|c.started.is_some()).count()+self.games.values().filter(|g|g.running).count();let (clock,_)=self.clocks.entry(key).or_insert((Clock::default(),t));let now=Instant::now();if clock.started.is_some(){clock.elapsed=clock.time(now,t);clock.started=None;}else if playing<4 {if clock.elapsed>=t.duration{clock.elapsed=0.;}clock.started=Some(now);}}
    fn pause(&mut self,key:&Key){if let Some(game)=self.games.get_mut(key){game.pause();}if let Some((clock,t))=self.clocks.get_mut(key){if clock.started.is_some(){clock.elapsed=clock.time(Instant::now(),*t);clock.started=None;}}}
    pub fn reset(&mut self,scope:Scope){if self.keyboard_focus.as_ref().is_some_and(|f|f.scene.0==scope){self.keyboard_focus=None;}self.pressed.retain(|(s,_),_|*s!=scope);self.games.retain(|(s,_),_|*s!=scope);self.clocks.retain(|(s,_),_|*s!=scope);self.plots.retain(|(s,_),_|*s!=scope);}
    pub fn prune(&mut self,live:&std::collections::HashSet<i64>){if self.keyboard_focus.as_ref().is_some_and(|f|!live.contains(&f.scene.0.message)){self.keyboard_focus=None;}self.pressed.retain(|(s,_),_|live.contains(&s.message));self.games.retain(|(s,_),_|live.contains(&s.message));self.clocks.retain(|(s,_),_|live.contains(&s.message));self.plots.retain(|(s,_),_|live.contains(&s.message));}
}
#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Viewport {pub center:f64,pub zoom:f64}
impl Default for Viewport{fn default()->Self{Self{center:0.5,zoom:1.}}}
impl Viewport{
    pub fn domain(self,d:[f64;2])->[f64;2]{let w=d[1]-d[0];[d[0]+w*(self.center-0.5/self.zoom),d[0]+w*(self.center+0.5/self.zoom)]}
    pub fn change(self,factor:f64,shift:f64)->Self{let z=(self.zoom*factor).clamp(0.25,64.);Self{center:(self.center+shift/self.zoom).clamp(-8.,9.),zoom:z}}
}
fn button(s:&str,action:impl Fn(&mut State)+'static)->El{row().items_center().padding(8.).radius(8.).border(1.,c(EDGE)).hover(c("#182432")).child(label(s,12.,550.,INK)).on_press(action)}
/// Ownership-preserving adapter to the pinned Rune compound-fill operation.
/// Unlike Shape::fill this retains the even-odd rule for self-intersections.
/// Exact operation equality with Path::polygon + fill_path_with is tested.
fn fill_owned(shape:&mut Shape,points:Vec<Point>,color:rune::Color){
    if points.len()>=3{shape.ops.push(rune::shape::Op::FillCompound{contours:vec![points],rule:rune::FillRule::EvenOdd,color,anti_alias:true});}
}
fn stroke_owned(shape:&mut Shape,points:Vec<Point>,closed:bool,width:f32,cap:LineCap,color:rune::Color){
    *shape=std::mem::take(shape).stroke_with(points,closed,width,cap,color);
}
fn paint_shape(shape:&mut Shape,mut projected:ProjectedShape<'_>,selected:Option<&String>,focus:Option<&KeyboardFocus>,spec:&GraphicsSpec,dash_budget:&mut usize,keyboard_outline:&mut Option<(Vec<Point>,bool)>)->Result<Option<Hit>,String>{
    let interactive=projected.interactive();let p=projected.primitive;let mark=&mut projected.mark;let closed=mark.closed;
    let highlighted=projected.highlight&&selected==Some(&mark.id);
    if mark.filled {
        let ink=projected.fill.expect("filled shape has paint");
        if let Some(area)=&projected.area{*shape=std::mem::take(shape).fill_area(area,ink);}else{
            let points=if !interactive&&projected.stroke.is_none()&&!highlighted{std::mem::take(&mut mark.points).into_vec()}else{mark.points.to_vec()};
            if projected.simple_fill{*shape=std::mem::take(shape).fill(points,ink);}else{fill_owned(shape,points,ink);}
        }
    }
    if let Some(ink)=projected.stroke {
        let arrow=if p.arrow_end{arrow(&mark.points,p.stroke_width)}else{None};
        if let Some(d)=p.dash{
            visit_dashes(&mark.points,closed,d,dash_budget,|run|stroke_owned(shape,run,false,p.stroke_width,LineCap::Butt,ink))?;
        }else{
            let points=if !interactive&&!highlighted{std::mem::take(&mut mark.points).into_vec()}else{mark.points.to_vec()};
            stroke_owned(shape,points,closed,p.stroke_width,LineCap::Round,ink);
        }
        if let Some(arrow)=arrow{fill_owned(shape,arrow,ink);}
    }
    if highlighted{
        let points=if interactive{mark.points.to_vec()}else{std::mem::take(&mut mark.points).into_vec()};
        stroke_owned(shape,points,closed,2.5,LineCap::Round,c(ACCENT));
    }
    if interactive {
        if spec.simulation.is_none()&&focus.is_some_and(|f|f.highlight&&f.id==mark.id)&&keyboard_bounds(mark,spec.width,spec.height).is_some(){*keyboard_outline=Some((mark.points.to_vec(),closed));}
        Ok(Some(projected.mark))
    }else{Ok(None)}
}
pub fn render(spec:&GraphicsSpec,scope:Scope,path:&str,vars:&dyn VarRead,state:&VisualState,event_context:Option<ControlEventContext>)->Result<El,String>{
    let key=(scope,path.to_owned());let mut time=0.;let mut playing=false;
    if let Some(t)=spec.timeline{if let Some((clock,_))=state.graphics.clocks.get(&key){time=clock.time(Instant::now(),t);playing=clock.started.is_some();}}
    let clock_vars=InlineBindings([("scene_time",RuntimeValue::Num(time)),("scene_progress",RuntimeValue::Num(spec.timeline.map_or(0.,|t|time/t.duration)))]);
    let clock_env=Overlay{parent:vars,local:&clock_vars};
    let vars=if spec.timeline.is_some(){&clock_env as &dyn VarRead}else{vars};
    let game=state.graphics.games.get(&key);
    let simulation_vars=spec.simulation.as_ref().map(|sim|game.map(|g|g.values()).unwrap_or_else(||crate::simulation::Simulation::new(sim.clone()).values()));
    let simulation_env=simulation_vars.as_ref().map(|local|Overlay{parent:vars,local});
    let vars=simulation_env.as_ref().map(|e|e as &dyn VarRead).unwrap_or(vars);
    let authored=spec;
    let layout_key=format!("scene-layout-{}-{}-{path}",scope.message,scope.block);
    // Observe the full-width outer container, not the canvas whose size we change.
    let adaptive=authored.flow||authored.dag.is_some();
    let available=if adaptive{rune::memo::layout_with(&layout_key,|rect|rect[2].floor()).unwrap_or(authored.width)}else{authored.width};
    let fitted=if adaptive{match fit_native_scene(authored,vars,available){
        Ok(Some(fitted))=>Some(fitted),
        Ok(None)=>return Ok(col().key(layout_key).w_full().gap(6.).children((!authored.title.is_empty()).then(||label(&authored.title,15.,600.,INK))).child(label("No items to display",12.,400.,MUTED))),
        Err(error)=>return Ok(col().key(layout_key).w_full().gap(6.).children((!authored.title.is_empty()).then(||label(&authored.title,15.,600.,INK))).child(label(error,12.,500.,"#e0ad98"))),
    }}else{None};
    let spec=fitted.as_ref().unwrap_or(authored);
    let selected=spec.selection.as_ref().and_then(|k|vars.get(k)).map(RuntimeValue::display);
    let mut shape=Shape::new();let mut hits=Vec::new();let mut dash_budget=4096;let mut keyboard_outline=None;
    let focus=state.graphics.focused_target(&key);
    let leaves=spec.resolve_leaves(vars)?;
    let mut paint_error=None;
    // DAG fitting rewrites leaf expressions every time, so its temporary
    // plans must not retain an additional render cache.
    let scene_hint=(!authored.dag.is_some()).then(||{use std::hash::{Hash,Hasher};let mut h=std::hash::DefaultHasher::new();key.hash(&mut h);h.finish()});
    #[cfg(test)] let scene_hint=if state.graphics.disable_projection_memo{None}else{scene_hint};
    visit_shapes(leaves.shapes,vars,selected.is_some(),Some(&mut state.graphics.geometry.borrow_mut()),scene_hint,|projected|{
        if paint_error.is_none(){match paint_shape(&mut shape,projected,selected.as_ref(),focus,spec,&mut dash_budget,&mut keyboard_outline){Ok(Some(mark))=>hits.push(mark),Ok(None)=>{},Err(error)=>paint_error=Some(error)}}
    })?;
    // The old two-pass projection validated every geometry before paint.
    // Continue validation after a paint failure to preserve that precedence.
    if let Some(error)=paint_error{return Err(error);}
    if let Some((pts,closed))=keyboard_outline{shape=shape.stroke_with(pts,closed,3.,LineCap::Round,c("#f5cb7e"));}
    let w=spec.width;let h=spec.height;
    let dag_viewport=spec.dag.as_ref().map(|_|DagViewport::new(w,h,available));
    let viewport_key=format!("scene-viewport-{}-{}-{path}",scope.message,scope.block);
    let focus_id=format!("scene-key-{}-{}-{path}",scope.message,scope.block);
    // Native layout read is tracked by Rune even inside a memoized scene. Intrinsic
    // flow sizing uses the outer available width, not the resulting canvas.
    let label_scale=if dag_viewport.is_some()||spec.all_labels().next().is_none(){1.}else{rune::memo::layout_with(&focus_id,move |rect|(rect[2]/w).clamp(0.,1.)).unwrap_or(1.)};
    let intrinsic=spec.intrinsic_tile_label().is_some()||spec.dag.is_some();
    let mut names=HashMap::new();
    #[cfg(feature="ui-turn-diagnostic-snapshot")]
    if std::env::args().any(|a|a=="--ui-turn-snapshot")
        && std::env::var_os("AGENT_CHAT_TURN_PLACEHOLDER").is_some()
        && std::env::var("AGENT_CHAT_TURN_SCENE").ok().and_then(|v|v.parse::<i64>().ok())==Some(scope.message)
    { shape=Shape::new(); }
    let mut body=if dag_viewport.is_some(){col().size(w,h).min_w(w).min_h(h)}else{col().w_full().max_w(w).aspect_ratio(w/h)}.clip_rounded(8.);if !spec.transparent{body=body.fill(c(BG));}body=body.child(canvas(shape.view_box(w,h)).absolute(0.,0.).w_full().h_full());for (l,transform,local,keys) in leaves.labels{
        let vars=local.as_deref().map(|frame|frame as &dyn VarRead).unwrap_or(vars);
        let count=l.repeat.as_ref().map(|r|r.count(vars)).transpose()?.unwrap_or(1);
        for i in 0..count{
            let indexed=InlineBindings([("shape_index",RuntimeValue::Num(i as f64))]);
            let env=Overlay{parent:vars,local:&indexed};
            let vars=if l.repeat.is_some(){&env as &dyn VarRead}else{vars};
            if let Some((e,caption))=scene_label(l,vars,w,h,transform,label_scale,intrinsic)?{if let (Some(id),Some(caption))=(&l.block_target,caption){names.insert(instance_id(id,&keys,l.repeat.as_ref().map(|_|i)),caption);}body=body.child(e);}
        }
    }
    if spec.timeline.is_some()||spec.simulation.is_some()||!hits.is_empty(){let visible_key=key.clone();body=body.on_visible(move|s:&mut State,on,_|{if !on{s.visual.graphics.pressed.remove(&visible_key);s.visual.graphics.clear_focus(&visible_key);s.visual.graphics.pause(&visible_key);}});}
    let event_game=spec.simulation.clone();let event_key=key.clone();
    let game_keyboard=spec.simulation.as_ref().is_some_and(|s|!s.keyboard.is_empty());
    let event=event_context.map(|context|std::rc::Rc::new(SceneAction{context,spec:authored.clone(),key:key.clone(),available}));
    let targets=std::rc::Rc::new(if event_game.is_none(){hits.iter().filter_map(|m|KeyboardTarget::from_hit(m,w,h,&names)).collect::<Vec<_>>()}else{Vec::new()});
    body=body.key(focus_id.clone());
    if game_keyboard{
        let keyboard_key=key.clone();let clear_key=key.clone();
        body=body.focusable(true).role("group").label("Interactive game keyboard controls")
        .on_physical_input(move|s:&mut State,event,_|{
            let Some(game)=s.visual.graphics.games.get_mut(&keyboard_key)else{return false;};
            match event {
                rune::PhysicalInput::FocusLost=>{game.clear_keys();false},
                rune::PhysicalInput::Key{key,mods,pressed,repeat,..}=>{
                    if *pressed&&(mods.cmd||mods.ctrl||mods.alt||mods.logo){return false;}
                    crate::simulation::GameKey::from_physical(*key).is_some_and(|k|game.keyboard_event(k,*pressed,*repeat))
                },_=>false,
            }
        }).on_focus_lost(move|s:&mut State,_|{if let Some(game)=s.visual.graphics.games.get_mut(&clear_key){game.clear_keys();}});
    }else if !targets.is_empty(){
        let caption=focus.and_then(|f|targets.iter().position(|t|t.id==f.id)).map(|i|format!("{} · target {} of {}",targets[i].label(),i+1,targets.len())).unwrap_or_else(||format!("{} interactive targets",targets.len()));
        let caption=if spec.title.is_empty(){caption}else{format!("{} · {caption}",spec.title)};
        let focus_key=key.clone();let focus_targets=targets.clone();let focus_view=viewport_key.clone();
        let action_key=key.clone();let action_targets=targets.clone();let action=event.clone();let action_view=viewport_key.clone();
        body=body.focusable(true).role("button").role_description("Interactive graphic target").label(caption).help("Arrow keys choose a target; Enter or Space activates it; Tab leaves the graphic")
            .on_focus_change(move|s:&mut State,on,tx|{
                if on{
                    if s.visual.graphics.focused_target(&focus_key).is_none()&&tx.focus_visible(){
                        let target=&focus_targets[0];s.visual.graphics.focus_target(&focus_key,&target.id,true);
                        if let Some(view)=dag_viewport{view.reveal(tx,&focus_view,target);}
                    }
                }else{s.visual.graphics.clear_focus(&focus_key);}
            })
            .on_key(move|s:&mut State,ev,tx|{
                if ev.mods!=rune::Mods::default(){return false;}
                use rune::Key;
                let current=s.visual.graphics.focused_target(&action_key).and_then(|f|action_targets.iter().position(|t|t.id==f.id));
                let n=action_targets.len();
                let next=match ev.key{
                    Key::Right|Key::Down=>Some(current.map_or(0,|i|(i+1)%n)),
                    Key::Left|Key::Up=>Some(current.map_or(n-1,|i|(i+n-1)%n)),
                    Key::Home=>Some(0),Key::End=>Some(n-1),_=>None,
                };
                if let Some(i)=next{
                    let target=&action_targets[i];s.visual.graphics.focus_target(&action_key,&target.id,true);
                    if let Some(view)=dag_viewport{view.reveal(tx,&action_view,target);}
                    return true;
                }
                if ev.key==Key::Enter||matches!(&ev.key,Key::Text(t) if t==" "){
                    if !tx.key_repeat(){if let (Some(i),Some(action))=(current,&action){
                        let target=&action_targets[i];
                        s.visual.graphics.focus_target(&action_key,&target.id,true);
                        if let Some(view)=dag_viewport{view.reveal(tx,&action_view,target);}
                        if let Err(error)=action.activate(s,&target.id,Activation::Keyboard){s.visual_error(error);}
                    }}
                    return true;
                }
                false
            });
        if let Some(action)=&event{for (i,target) in targets.iter().enumerate(){
            let target=target.clone();let action=action.clone();let focus_id=focus_id.clone();let view_key=viewport_key.clone();let key=key.clone();
            body=body.a11y_action(format!("target:{}",target.id),format!("Activate {} · {} of {}",target.label(),i+1,targets.len()),move|s:&mut State,tx|{
                match action.activate(s,&target.id,Activation::Keyboard){
                    Ok(())=>{s.visual.graphics.focus_target(&key,&target.id,true);tx.focus(focus_id.clone(),true);if let Some(view)=dag_viewport{view.reveal(tx,&view_key,&target);}},
                    Err(error)=>s.visual_error(error),
                }
            });
        }}
    }
    if !hits.is_empty()||game_keyboard{
        let hits=std::rc::Rc::new(hits);
        if event_game.is_none(){
            let down_hits=hits.clone();let down_key=event_key.clone();
            body=body.on_any_press(move|s:&mut State,button,p,tx|{
                if button!=rune::PointerButton::Primary{return;}
                s.visual.graphics.pressed.remove(&down_key);
                if p.w>0.&&p.h>0.&&p.x>=0.&&p.y>=0.&&p.x<=p.w&&p.y<=p.h{
                    let point=[p.x*w/p.w,p.y*h/p.h];
                    if let Some(mark)=down_hits.iter().rev().find(|m|hit(m,point)){s.visual.graphics.pressed.insert(down_key.clone(),PressedTarget{id:mark.id.clone(),scene:[w,h],viewport:[p.w,p.h]});}
                }
                tx.live_only();
            });
        }
        body=body.on_press(move|s:&mut State,tx: &mut rune::Tx|{
            if game_keyboard{tx.focus(focus_id.clone(),true);}
            let Some(p)=tx.press_point()else{
                if let (Some(action),Some(id))=(&event,s.visual.graphics.focused_target(&event_key).map(|f|f.id.clone())){
                    if targets.iter().any(|t|t.id==id){if let Err(error)=action.activate(s,&id,Activation::Keyboard){s.visual_error(error);}}
                }
                return;
            };
            if p.w<=0.||p.h<=0.{return;}
            let point=[p.x*w/p.w,p.y*h/p.h];
            let pressed=s.visual.graphics.pressed.remove(&event_key);
            let Some(mark)=hits.iter().rev().find(|m|hit(m,point))else{return;};
            if let Some(sim)=&event_game{if !mark.event.is_empty(){s.visual.graphics.game(event_key.clone(),sim.clone()).event_at(&mark.event.values,mark.index);}return;}
            if !pressed.as_ref().is_some_and(|press|press.id==mark.id&&press.scene==[w,h]&&(press.viewport[0]-p.w).abs()<0.25&&(press.viewport[1]-p.h).abs()<0.25){return;}
            let result=event.as_ref().ok_or_else(||"Missing graphics event context".to_owned()).and_then(|event|event.activate(s,&mark.id,Activation::Pointer{point,scene:[w,h]}));
            match result{Ok(())=>{if targets.iter().any(|t|t.id==mark.id){s.visual.graphics.focus_target(&event_key,&mark.id,false);}else{s.visual.graphics.clear_focus(&event_key);}},Err(error)=>s.visual_error(error)}
        });
    }
    if let Some(view)=dag_viewport{
        let style=ScrollBarStyle::native(c("#414d5d"),c("#718096")).inside().always_visible();
        body=col().key(viewport_key).w_full().max_w(w).h(view.height).min_w(0.).scroll_xy().clip_rounded(8.).child(body).scroll_bars_xy_styled(style,style.horizontal());
    }
    let mut result=col().key(layout_key).w_full().gap(8.);if !spec.title.is_empty(){result=result.child(label(&spec.title,15.,600.,INK));}result=result.child(if spec.centered{col().w_full().items_center().child(body)}else{body});
    if let Some(t)=spec.timeline{let a=key.clone();let b=key.clone();result=result.child(row().gap(8.).items_center().child(button(if playing{"Pause"}else{"Play"},move|s|s.visual.graphics.toggle(a.clone(),t))).child(button("Restart",move|s|{s.visual.graphics.clocks.remove(&b);})).child(label(format!("{time:.2} / {:.2} s",t.duration),12.,450.,MUTED)));}
    if let Some(sim)=&spec.simulation{
        let is_running=game.is_some_and(|g|g.running);let done=game.is_some_and(|g|g.finished);let failed=game.is_some_and(|g|g.error.is_some());
        let a=key.clone();let b=key.clone();let start_spec=sim.clone();
        let mut bar=row().gap(8.).items_center().child(button(if is_running{"Pause"}else{"Play"},move|s|s.visual.graphics.toggle_game(a.clone(),start_spec.clone())).disabled(done||failed)).child(button("Restart",move|s|{s.visual.graphics.games.remove(&b);}));
        for ctrl in &sim.controls{let key=key.clone();let sim=sim.clone();let updates=ctrl.set.clone();bar=bar.child(button(&ctrl.label,move|s|s.visual.graphics.game(key.clone(),sim.clone()).event(&updates)).disabled(done||failed));}
        result=result.child(bar).child(label(if done{"Finished"}else if failed{"Stopped · invalid transition"}else if is_running{"Running · local simulation"}else{"Paused · local simulation"},11.,500.,MUTED));
        if !sim.keyboard.is_empty(){result=result.child(label("Click the scene to use its keyboard controls. Keys are local to the focused game.",11.,450.,MUTED));}
        if let Some(g)=game {if let Some(e)=&g.error {result=result.child(label(e,12.,500.,"#e0ad98"));}}
        for hud in &sim.hud{result=result.child(label(crate::dsl::interpolate(hud,vars),13.,550.,INK));}
    }
    Ok(result)
}
#[cfg(test)]mod tests{use super::*;
#[test]fn viewport_roundtrip(){let d=[-10.,10.];let v=Viewport::default().change(2.,0.);assert_eq!(v.domain(d),[-5.,5.]);assert_eq!(v.change(1.,0.5).domain(d),[0.,10.]);assert_eq!(v.change(1e9,0.).zoom,64.);}
#[test]fn polygon_and_stroke_hits(){let h=Hit{id:"a".into(),index:None,points:Contour::Owned(vec![[0.,0.],[10.,0.],[0.,10.]]),closed:true,filled:true,stroke:0.,event:Default::default(),selectable:true};assert!(hit(&h,[2.,2.]));assert!(!hit(&h,[9.,9.]));}
#[test]fn timeline_clamp_and_loop(){let now=Instant::now();let clock=Clock{elapsed:5.,started:None};assert_eq!(clock.time(now,Timeline{duration:2.,looping:false}),2.);assert_eq!(clock.time(now,Timeline{duration:2.,looping:true}),1.);}
#[test]fn rejects_event_target(){let x=r##"{"type":"graphics","spec":{"width":300,"height":200,"shapes":[{"id":"a","geometry":{"kind":"circle","center":[10,10],"radius":5},"fill":"#ffffff","on_click":{"secret":1}}]}}"##;assert!(crate::dsl::parse(x).is_err());}
}

#[cfg(test)]
mod repeated_shapes_tests {
    use super::*;
    #[test]
    fn repeat_count_is_bounded_and_integral() {
        let repeat:ShapeRepeat=serde_json::from_str(r#"{"count":{"var":"n"},"limit":8}"#).unwrap();
        let vars=|n|Vars::from([("n".into(),RuntimeValue::Num(n))]);
        assert_eq!(repeat.count(&vars(0.)).unwrap(),0);assert_eq!(repeat.count(&vars(8.)).unwrap(),8);
        for n in [-1.,1.5,9.,f64::INFINITY]{assert!(repeat.count(&vars(n)).is_err());}
    }
    #[test]
    fn expanded_budget_and_reserved_id_are_checked() {
        let x=r##"{"width":300,"height":200,"shapes":[{"id":"coin","repeat":{"count":3,"limit":3},"geometry":{"kind":"circle","center":[10,10],"radius":5},"fill":"#ffffff"}]}"##;
        let mut spec:GraphicsSpec=serde_json::from_str(x).unwrap();assert!(spec.validate().is_ok());
        let SceneNode::Shape(shape)=&mut spec.nodes[0] else{panic!()};shape.repeat.as_mut().unwrap().limit=129;assert!(spec.validate().is_err());
        let SceneNode::Shape(shape)=&mut spec.nodes[0] else{panic!()};shape.repeat.as_mut().unwrap().limit=3;shape.id="coin#1".into();assert!(spec.validate().is_err());
    }
}

#[cfg(test)]mod scientific_graphics_tests{
    use super::*;
    #[test]
    fn owned_even_odd_operations_match_pinned_rune_path_v88(){
        let ink=c("#627384");
        for pts in [vec![],vec![[1.,2.]],vec![[0.,0.],[8.,8.]],vec![[0.,0.],[10.,10.],[0.,10.],[10.,0.]],vec![[1.,1.],[6.,1.],[4.,5.]]]{
            let expected=Shape::new().fill_path_with(&rune::Path::new().polygon(pts.to_vec()),rune::FillRule::EvenOdd,ink);
            let mut actual=Shape::new();fill_owned(&mut actual,pts,ink);assert_eq!(actual,expected);
        }
        let g:Geometry=serde_json::from_str(r#"{"kind":"circle","center":[3,7],"radius":9}"#).unwrap();
        let expected=(0..48).map(|i|{let t=i as f32*std::f32::consts::TAU/48.;[3.+9.*t.cos(),7.+9.*t.sin()]}).collect::<Vec<_>>();
        let (actual,closed)=geometry(&g,&Vars::new()).unwrap();assert!(closed);assert!(actual.iter().zip(&expected).all(|(a,b)|a[0].to_bits()==b[0].to_bits()&&a[1].to_bits()==b[1].to_bits()));
    }
    #[test]
    fn streaming_paint_preserves_hit_points_dash_and_highlight_order_v88(){
        let spec:GraphicsSpec=serde_json::from_str(r##"{"width":200,"height":100,"shapes":[{"id":"poly","geometry":{"kind":"polygon","points":[[0,0],[20,20],[0,20],[20,0]]},"fill":"#abcdef","stroke":"#123456","dash":[4,2],"arrow_end":true,"selectable":true},{"id":"circle","geometry":{"kind":"circle","center":[60,40],"radius":10},"fill":"#445566"}]}"##).unwrap();
        let vars=Vars::new();let leaves=spec.resolve_leaves(&vars).unwrap();let mut actual=Shape::new();let mut expected=Shape::new();let mut actual_budget=4096;let mut expected_budget=4096;let mut outline=None;let mut hit_count=0;let selected="poly".to_owned();
        visit_shapes(leaves.shapes,&vars,true,None,None,|projected|{
            let p=projected.primitive;let mark=&projected.mark;let pts=&mark.points;
            if mark.filled{expected=std::mem::take(&mut expected).fill_path_with(&rune::Path::new().polygon(pts.to_vec()),rune::FillRule::EvenOdd,projected.fill.unwrap());}
            if let Some(ink)=projected.stroke{if let Some(d)=p.dash{for run in dashed(pts,mark.closed,d,&mut expected_budget).unwrap(){expected=std::mem::take(&mut expected).stroke_with(run,false,p.stroke_width,LineCap::Butt,ink);}}else{expected=std::mem::take(&mut expected).stroke_with(pts.to_vec(),mark.closed,p.stroke_width,LineCap::Round,ink);}if p.arrow_end{if let Some(arrow)=arrow(pts,p.stroke_width){expected=std::mem::take(&mut expected).fill_path_with(&rune::Path::new().polygon(arrow),rune::FillRule::EvenOdd,ink);}}}
            if projected.highlight&&mark.id==selected{expected=std::mem::take(&mut expected).stroke_with(pts.to_vec(),mark.closed,2.5,LineCap::Round,c(ACCENT));}
            let original=if projected.interactive(){Some(mark.points.clone())}else{None};
            let hit=paint_shape(&mut actual,projected,Some(&selected),None,&spec,&mut actual_budget,&mut outline).unwrap();
            assert_eq!(hit.as_ref().map(|h|&h.points),original.as_ref());hit_count+=usize::from(hit.is_some());
        }).unwrap();
        assert_eq!(actual,expected);assert_eq!(actual_budget,expected_budget);assert_eq!(hit_count,1);assert!(outline.is_none());
    }
    #[test]
    fn native_cached_areas_preserve_pixels_and_current_hits_v89(){
        let spec:GraphicsSpec=serde_json::from_str(r##"{"width":220,"height":180,"nodes":[{"type":"group","rotation":0.12,"translate":[10,6],"nodes":[{"type":"shape","id":"circle","geometry":{"kind":"circle","center":[55,48],"radius":32},"fill":"#628caebf","stroke":"#d3dce6","selectable":true},{"type":"shape","id":"rect","geometry":{"kind":"rounded_rect","at":[50,42],"size":[75,48],"radius":8},"fill":"#c38553aa","stroke":"#124567","dash":[4,2]},{"type":"shape","id":"cross","geometry":{"kind":"polygon","points":[[20,70],[130,145],[20,145],[130,70],[80,150]]},"fill":"#43c5a180"},{"type":"shape","id":"path","geometry":{"kind":"path","start":[125,45],"segments":[{"kind":"quad","control":[170,5],"to":[185,60]},{"kind":"cubic","control1":[200,100],"control2":[125,110],"to":[125,45]}],"closed":true},"fill":"#9955cc77","stroke":"#eeeeee"}]}]}"##).unwrap();
        let vars=Vars::new();let selected="circle".to_owned();let mut cache=GeometryCache::default();
        let build=|cache:Option<&mut GeometryCache>|{let mut shape=Shape::new();let mut hits=Vec::new();let mut budget=4096;let mut outline=None;visit_shapes(spec.resolve_leaves(&vars).unwrap().shapes,&vars,true,cache,None,|p|{if let Some(h)=paint_shape(&mut shape,p,Some(&selected),None,&spec,&mut budget,&mut outline).unwrap(){hits.push(h);}}).unwrap();(shape.view_box(spec.width,spec.height),hits,budget)};
        let (expected,expected_hits,expected_budget)=build(None);let _=build(Some(&mut cache));let (actual,hits,budget)=build(Some(&mut cache));
        assert!(actual.ops.iter().any(|op|matches!(op,rune::shape::Op::FillArea{..})));assert_eq!(budget,expected_budget);assert_eq!(hits.len(),expected_hits.len());
        for (a,b) in hits.iter().zip(&expected_hits){assert_eq!(a.id,b.id);assert_eq!(a.points,b.points);for x in (0..220).step_by(5){for y in (0..180).step_by(5){assert_eq!(hit(a,[x as f32,y as f32]),hit(b,[x as f32,y as f32]));}}}
        fn pixels(shape:Shape,scale:f32)->Vec<u8>{let mut rt=rune::Runtime::new(shape,|s:&Shape,_|canvas(s.clone()).size(220.,180.).key("oracle"),(220.,180.),rune::Env::new(true,scale));rt.frame(0.);let mut painter=rune::render::cpu_boot::CpuPainter::new(1);painter.capture_subtree(&mut rt,"oracle").unwrap().with_rgba(|_,_,rgba|rgba.to_vec()).unwrap()}
        for scale in [1.,2.]{assert_eq!(pixels(expected.clone(),scale),pixels(actual.clone(),scale),"cached native area differs at scale {scale}");}
    }
    #[test]
    fn retained_geometry_uses_exact_inputs_and_forks_mutable_plans_v91(){
        let spec:GraphicsSpec=serde_json::from_str(r##"{"width":220,"height":180,"nodes":[{"type":"group","translate":[{"var":"offset"},0],"nodes":[{"type":"shape","id":"circle","repeat":{"count":3,"limit":3},"geometry":{"kind":"circle","center":[{"op":"add","args":[30,{"op":"mul","args":[30,{"var":"shape_index"}]}]},45],"radius":{"var":"radius"}},"fill":{"var":"ink"},"selectable":true,"stroke":"#d3dce6","dash":[4,2]}]}]}"##).unwrap();
        let mut vars=Vars::from([("offset".into(),RuntimeValue::Num(0.)),("radius".into(),RuntimeValue::Num(10.)),("ink".into(),RuntimeValue::Text("#224466".into()))]);
        let mut cached=GeometryCache::default();let mut reference=GeometryCache::default();
        fn build(spec:&GraphicsSpec,vars:&Vars,cache:&mut GeometryCache,hint:Option<u64>)->Result<(Shape,Vec<(String,Vec<[u32;2]>)>,usize),String>{
            let mut shape=Shape::new();let mut hits=vec![];let mut budget=4096;let mut outline=None;let mut error=None;
            visit_shapes(spec.resolve_leaves(vars)?.shapes,vars,true,Some(cache),hint,|p|if error.is_none(){match paint_shape(&mut shape,p,None,None,spec,&mut budget,&mut outline){Ok(Some(h))=>hits.push((h.id,h.points.iter().map(|p|p.map(f32::to_bits)).collect())),Ok(None)=>{},Err(e)=>error=Some(e)}})?;
            if let Some(e)=error{return Err(e);}Ok((shape,hits,budget))
        }
        let build_pair=|spec:&GraphicsSpec,vars:&Vars,cached:&mut GeometryCache,reference:&mut GeometryCache|{
            let a=build(spec,vars,cached,Some(91)).unwrap();let b=build(spec,vars,reference,None).unwrap();assert_eq!(a,b);a
        };
        let _=build_pair(&spec,&vars,&mut cached,&mut reference);let _=build_pair(&spec,&vars,&mut cached,&mut reference);
        let p=spec.all_shapes().next().unwrap();let memo=p.projection.get().unwrap();assert_eq!(memo.stats().1,3);
        let a=build_pair(&spec,&vars,&mut cached,&mut reference);assert_eq!(memo.stats().0,3);
        vars.insert("ink".into(),RuntimeValue::Text("#335577".into()));let b=build_pair(&spec,&vars,&mut cached,&mut reference);assert_ne!(a.0,b.0);assert_eq!(a.1,b.1);assert_eq!(memo.stats().0,6);
        vars.insert("ink".into(),RuntimeValue::Text("#33557700".into()));let _=build_pair(&spec,&vars,&mut cached,&mut reference);assert_eq!(memo.stats().0,9);
        vars.insert("ink".into(),RuntimeValue::Text("#335577".into()));let _=build_pair(&spec,&vars,&mut cached,&mut reference);assert_eq!(memo.stats().0,12);
        let mut fork=spec.clone();let SceneNode::Group(g)=&mut fork.nodes[0]else{panic!()};let SceneNode::Shape(p)=&mut g.nodes[0]else{panic!()};assert!(p.projection.get().is_some());p.geometry=serde_json::from_str(r#"{"kind":"circle","center":[140,60],"radius":9}"#).unwrap();assert!(p.projection.get().is_none());
        let a=build_pair(&fork,&vars,&mut cached,&mut reference);let b=build_pair(&spec,&vars,&mut cached,&mut reference);assert_ne!(a.1,b.1);assert_eq!(memo.stats().0,15);
        vars.insert("offset".into(),RuntimeValue::Num(4.));let moved=build_pair(&spec,&vars,&mut cached,&mut reference);assert_ne!(b.1,moved.1);assert_eq!(memo.stats().0,15);
        let _=build_pair(&spec,&vars,&mut cached,&mut reference);let _=build_pair(&spec,&vars,&mut cached,&mut reference);assert_eq!(memo.stats().0,18);
        vars.insert("radius".into(),RuntimeValue::Num(-1.));assert_eq!(build(&spec,&vars,&mut cached,Some(91)).unwrap_err(),build(&spec,&vars,&mut reference,None).unwrap_err());
        vars.remove("radius");assert_eq!(build(&spec,&vars,&mut cached,Some(91)).unwrap_err(),build(&spec,&vars,&mut reference,None).unwrap_err());
    }

    #[test]
    fn native_simple_moving_cold_fills_match_compound_pixels_v107(){
        fn pixels(shape:Shape,scale:f32)->Vec<Vec<u8>>{
            let mut rt=rune::Runtime::new(shape,|s:&Shape,_|col().w_full().h_full()
                .key("oracle").scroll(rune::ScrollSpec { stick_bottom:false })
                .child(canvas(s.clone()).w_full().h(180.).min_h(180.)),
                (220.,120.),rune::Env::new(true,scale));
            let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
            let mut frames=vec![];
            for (width,offset) in [(220.,0.),(220.,19.),(220.,43.),(183.,23.),(220.,0.)] {
                rt.set_viewport((width,120.),scale);
                rt.update(|_,tx|tx.scroll_to_instant("oracle",0.,offset));
                rt.frame(0.016);
                frames.push(painter.capture_subtree(&mut rt,"oracle").unwrap()
                    .with_rgba(|_,_,rgba|rgba.to_vec()).unwrap());
            }
            assert_ne!(frames[0],frames[1],"native scroll must actually change the visible raster");
            frames
        }
        let spec:GraphicsSpec=serde_json::from_str(r##"{"width":220,"height":180,"nodes":[{"type":"group","rotation":{"var":"angle"},"translate":[{"var":"x"},12],"nodes":[{"type":"shape","id":"circle","geometry":{"kind":"circle","center":[55,48],"radius":32},"fill":"#628caebf","stroke":"#d3dce6","selectable":true},{"type":"shape","id":"rect","geometry":{"kind":"rounded_rect","at":[50,42],"size":[75,48],"radius":8},"fill":"#c38553aa","stroke":"#124567","dash":[4,2]},{"type":"shape","id":"cross","geometry":{"kind":"polygon","points":[[20,70],[130,145],[20,145],[130,70],[80,150]]},"fill":"#43c5a180"}]}]}"##).unwrap();
        let mut cache=GeometryCache::default();let selected="circle".to_owned();
        for (x,angle) in [(0.,0.),(2.5,0.03),(13.,0.17),(-7.25,-0.05)]{
            let vars=Vars::from([("x".to_owned(),RuntimeValue::Num(x)),("angle".to_owned(),RuntimeValue::Num(angle))]);
            let build=|cache:Option<&mut GeometryCache>|{let mut shape=Shape::new();let mut hits=Vec::new();let mut budget=4096;let mut outline=None;visit_shapes(spec.resolve_leaves(&vars).unwrap().shapes,&vars,true,cache,None,|p|{if let Some(h)=paint_shape(&mut shape,p,Some(&selected),None,&spec,&mut budget,&mut outline).unwrap(){hits.push(h);}}).unwrap();(shape.view_box(spec.width,spec.height),hits,budget)};
            let (expected,expected_hits,expected_budget)=build(None);let (actual,hits,budget)=build(Some(&mut cache));
            assert!(actual.ops.iter().any(|op|matches!(op,rune::shape::Op::Fill{points,..} if geometry_cache::certified_simple_contour(points))));
            assert!(actual.ops.iter().any(|op|matches!(op,rune::shape::Op::FillArea{..})));
            assert!(!actual.ops.iter().any(|op|matches!(op,rune::shape::Op::FillCompound{..})));
            assert_eq!(budget,expected_budget);assert_eq!(hits.len(),expected_hits.len());for (a,b) in hits.iter().zip(&expected_hits){assert_eq!(a.id,b.id);assert_eq!(a.points,b.points);}
            for scale in [1.,2.]{assert_eq!(pixels(expected.clone(),scale),pixels(actual.clone(),scale),"cold native fill differs at x={x} angle={angle} scale={scale}");}
        }
    }
    #[test]fn dash_and_arrow_geometry(){let p=[[0.,0.],[10.,0.],[10.,10.]];let mut budget=30;let d=dashed(&p,false,[4.,2.],&mut budget).unwrap();assert_eq!(d[0],vec![[0.,0.],[4.,0.]]);assert_eq!(d[1],vec![[6.,0.],[10.,0.]]);assert_eq!(arrow(&p,2.).unwrap()[0],[10.,10.]);assert!(dashed(&p,false,[2.,2.],&mut 0).is_err());}
    #[test]fn rounded_rect_is_bounded(){let g:Geometry=serde_json::from_str(r#"{"kind":"rounded_rect","at":[4,7],"size":[40,20],"radius":5}"#).unwrap();let (p,closed)=geometry(&g,&Vars::new()).unwrap();assert!(closed);assert!(p.iter().all(|q|q[0]>=3.999&&q[0]<=44.001&&q[1]>=6.999&&q[1]<=27.001));}
}

#[cfg(test)]
#[test]
fn fixed_scene_labels_keep_whole_lines_at_two_native_widths(){
    use crate::{presentation::{Presentation,kit},ui::State};
    thread_local!{static DOC:Presentation=Presentation::parse(concat!(
        "```agent-ui\nui;<Graphics width={880} height={535}>",
        "<SceneBlock at={[633,90]} size={[225,35]} inset={8} fontSize={16} labelColor='#ffffff' fill='#172c42'>01 · Теплораспределительная крышка</SceneBlock>",
        "<SceneBlock at={[633,222]} size={[225,35]} inset={8} fontSize={16} labelColor='#ffffff' fill='#172c42'>03 · Вычислительные кристаллы</SceneBlock>",
        "<SceneBlock at={[633,277]} size={[225,35]} inset={8} fontSize={16} labelColor='#ffffff' fill='#172c42'>04 · Кристалл ввода-вывода</SceneBlock>",
        "<SceneBlock at={[633,380]} size={[225,52]} inset={6} fontSize={16} labelColor='#ffffff' fill='#172c42'>Обычная строка</SceneBlock>",
        "<SceneBlock at={[633,440]} size={[225,65]} inset={6} fontSize={16} labelColor='#ffffff' fill='#172c42'>Первая строка с пояснением Вторая строка остаётся целой</SceneBlock>",
        "</Graphics>\n```")); }
    let names=["01 · Теплораспределительная крышка","03 · Вычислительные кристаллы",
        "04 · Кристалл ввода-вывода","Обычная строка","Первая строка с пояснением Вторая строка остаётся целой"];
    let mut bounds=vec![];
    for width in [854.,500.]{
        let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|col().key("scene-test").w_full().child(DOC.with(|p|p.render(64,s,&kit(),"test"))),(width,600.),rune::Env::new(true,1.));
        for _ in 0..8{rt.frame(0.016);}
        let text_bounds=names.map(|name|{
            let text=rt.elements().into_iter().find(|e|e.text.as_deref()==Some(name)).expect(name);
            (text.rect,text.text_style.expect("font").size)
        });
        let mut painter=rune::render::cpu_boot::CpuPainter::new(1);
        let frame=painter.capture_subtree(&mut rt,"scene-test").unwrap();
        frame.with_rgba(|w,h,rgba|{
            for (i,([x,y,rw,rh],font)) in text_bounds.into_iter().enumerate(){
                let x0=x.floor().max(0.) as usize;
                let x1=((x+rw).ceil() as usize).min(w as usize);
                let y0=y.floor().max(0.) as usize;
                let y1=((y+rh).ceil() as usize).min(h as usize);
                let rows:Vec<_>=(y0..y1).filter(|yy|(x0..x1).any(|xx|{
                    let at=(yy*w as usize+xx)*4;
                    rgba[at..at+3].iter().all(|c|*c>210)&&rgba[at+3]>210
                })).collect();
                let first=*rows.first().expect(names[i]);let last=*rows.last().unwrap();
                let span=(last-first+1) as f32;
                assert!(first>y0&&last+1<y1,"ink touches the clip: width={width}, label={}, ink={first}..{last}, box={y0}..{y1}",names[i]);
                if i<4{assert!(span<=font.ceil()+1.,"partial extra line: width={width}, label={}, span={span}, font={font}",names[i]);}
                else{assert!(span>font,"roomy label should still wrap to multiple lines: width={width}, span={span}, font={font}");}
            }
        }).unwrap();
        bounds.push(text_bounds[0].0);
    }
    assert!(bounds[1][0]<bounds[0][0]&&bounds[1][2]<bounds[0][2]);
}

#[cfg(test)]
#[test]
fn fixed_scene_label_tooltip_is_conditional_and_does_not_consume_clicks(){
    use crate::{presentation::{Presentation,kit},ui::State};
    const JSX:&str=concat!(
        "state picked='';<Graphics width={880} height={535} selection='picked'>",
        "<SceneBlock id='long' selectable={true} at={[633,500]} size={[225,35]} inset={8}>01 · Теплораспределительная крышка</SceneBlock>",
        "<SceneBlock at={[633,430]} size={[225,35]} inset={8}>Коротко</SceneBlock></Graphics>");
    thread_local!{static DOC:Presentation=Presentation::parse(&format!("```agent-ui\n{JSX}\n```"));}
    let crate::dsl::Node::Document{state:defaults,..}=crate::dsl::parse(JSX).unwrap() else{panic!()};
    let scope=Scope{message:65,block:0};
    for width in [854.,500.]{
        let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
        let mut rt=rune::Runtime::new(state,|s:&State,_|DOC.with(|p|p.render(65,s,&kit(),"test")),(width,750.),rune::Env::new(true,1.));
        let settle=|rt:&mut rune::Runtime<State>|{for _ in 0..50{rt.frame(0.016);}};
        settle(&mut rt);
        let caption="01 · Теплораспределительная крышка";
        let find=|rt:&rune::Runtime<State>,text:&str|rt.elements().into_iter().find(|e|e.text.as_deref()==Some(text)).expect(text);
        let long=find(&rt,caption);
        let short=find(&rt,"Коротко");
        assert!(long.text_cut&&long.help.as_deref()==Some(caption));
        assert!(!short.text_cut&&short.help.is_none());
        let center=|[x,y,w,h]:[f32;4]|(x+w/2.,y+h/2.);
        let (sx,sy)=center(short.rect);rt.pointer_move(sx,sy);settle(&mut rt);
        // Interactive diagrams may advertise general keyboard help, but complete
        // captions must not receive their own expansion popup.
        assert!(!rt.help_tooltip().is_some_and(|(text,_)|text=="Коротко"||text==caption));
        let (lx,ly)=center(long.rect);rt.pointer_move(lx,ly);settle(&mut rt);
        let (shown,[x,y,w,h])=rt.help_tooltip().expect("native expansion tooltip");
        assert_eq!(shown,caption);
        assert!(x>=0.&&x+w<=width+0.5&&y>=0.&&y+h<=750.5,"tooltip outside window: {width} {x} {y} {w} {h}");
        let scene=rt.elements().into_iter().find(|e|e.key.as_deref().is_some_and(|k|k.starts_with("scene-key-65-0-"))).unwrap().rect;
        assert!(y+h>scene[1]+scene[3],"tooltip must be able to paint beyond the scene clip");
        rt.pointer_down(lx,ly);rt.pointer_up(lx,ly);settle(&mut rt);
        assert_eq!(rt.state.visual.vars(scope,&defaults)["picked"],RuntimeValue::Text("long".into()));
    }
}

#[cfg(test)]
#[test]
fn scene_label_font_follows_native_layout_through_memo(){
    use crate::{presentation::{Presentation,kit},ui::State};
    thread_local!{static DOC:Presentation=Presentation::parse("```agent-ui\nui;<Graphics width={600} height={180}><SceneBlock at={[10,10]} size={[580,160]} fontSize={20}>Responsive label</SceneBlock></Graphics>\n```");}
    let state=State::new(crate::store::Store::open(std::path::Path::new(":memory:")).unwrap(),"test".into());
    let mut rt=rune::Runtime::new(state,|s:&State,_|DOC.with(|p|p.render(64,s,&kit(),"test")),(600.,260.),rune::Env::new(true,1.));
    let find=|rt:&rune::Runtime<State>|rt.elements().into_iter().find(|e|e.text.as_deref()==Some("Responsive label")).expect("scene label");
    for _ in 0..4{rt.frame(0.016);}let wide=find(&rt).text_style.expect("text style").size;
    rt.set_viewport((300.,260.),1.);for _ in 0..5{rt.frame(0.016);}let narrow=find(&rt).text_style.expect("text style").size;
    assert!(narrow<wide*0.65&&narrow>wide*0.35,"{wide} {narrow}");
    rt.set_viewport((600.,260.),1.);for _ in 0..5{rt.frame(0.016);}let restored=find(&rt).text_style.expect("text style").size;assert!((restored-wide).abs()<0.5,"{wide} {restored}");
}

#[cfg(test)]
mod keyed_hit_tests{
    use super::*;
    use crate::dsl::{parse,Node};
    #[test]
    fn current_hit_uses_fresh_row_and_rejects_replaced_geometry(){
        let source="state rows=[record({id:'a',score:4}),record({id:'b',score:8})];state total=0;state count=0;state selected='';<Graphics selection='selected'><SceneGroup each={rows} capacity={2} as='r' key={r.id} columns={2} cellSize={[70,50]}><SceneBlock id='cell' selectable={true} onClick={()=>{setTotal(total+r.score);setCount(count+1);}}>{r.score}</SceneBlock></SceneGroup></Graphics>";
        let Node::Document{state:defaults,children,..}=parse(source).unwrap() else{panic!()};let Node::Graphics{spec}=&children[0]else{panic!()};
        let id=instance_id("cell",&["s:a".into()],None);let point=[42.,37.];
        let (first,edits)=current_hit_mutation(spec,&defaults,&defaults,&id,point).unwrap();assert!(edits.is_empty());assert_eq!(first["total"].num(),Some(4.));assert_eq!(first["selected"],RuntimeValue::Text(id.clone()));
        let mut current=defaults.clone();current.extend(first);
        let replace=|v:&dyn VarRead,expr:&str|{let e:Expr=serde_json::from_str(expr).unwrap();e.eval(v).unwrap()};
        let row=replace(&current,r#"{"record":{"id":"a","score":9}}"#);
        let b=current["rows"].array_at(1).unwrap();
        current.insert("rows".into(),RuntimeValue::array(None,vec![row.clone(),b.clone()]).unwrap());
        let (next,edits)=current_hit_mutation(spec,&current,&defaults,&id,point).unwrap();assert!(edits.is_empty());assert_eq!(next["total"].num(),Some(13.));assert_eq!(next["count"].num(),Some(2.));
        current.insert("rows".into(),RuntimeValue::array(None,vec![b.clone(),row.clone()]).unwrap());
        assert!(current_hit_mutation(spec,&current,&defaults,&id,point).is_err());
        let moved=[120.,37.];assert!(current_hit_mutation(spec,&current,&defaults,&id,moved).is_ok());
        let (keyboard,_)=current_target_mutation(spec,&current,&defaults,&id,Activation::Keyboard).unwrap();assert_eq!(keyboard["total"].num(),Some(13.));
        current.insert("rows".into(),RuntimeValue::array(None,vec![b]).unwrap());
        assert!(current_hit_mutation(spec,&current,&defaults,&id,moved).is_err());
        assert!(current_target_mutation(spec,&current,&defaults,&id,Activation::Keyboard).is_err());
    }
    #[test]
    fn retained_geometry_keeps_keyed_order_and_fresh_events_v91(){
        let source="state rows=[record({id:'a',x:30,score:4}),record({id:'b',x:100,score:8})];state total=0;<Graphics width={200} height={100}><SceneGroup each={rows} capacity={2} as='r' key={r.id} translate={[r.x,0]}><SceneCircle id='cell' center={[0,30]} radius={r.score} fill='#628cae' onClick={()=>setTotal(total+r.score)}/></SceneGroup></Graphics>";
        let Node::Document{state:defaults,children,..}=parse(source).unwrap()else{panic!()};let Node::Graphics{spec}=&children[0]else{panic!()};
        let mut current=defaults.clone();let mut cache=GeometryCache::default();
        let render=|vars:&Vars,cache:&mut GeometryCache|{let mut result=vec![];visit_shapes(spec.resolve_leaves(vars).unwrap().shapes,vars,false,Some(cache),Some(17),|p|result.push((p.mark.id,p.mark.points))).unwrap();result};
        let _=render(&current,&mut cache);let a=render(&current,&mut cache);let p=spec.all_shapes().next().unwrap();let memo=p.projection.get().unwrap();assert_eq!(memo.stats().1,2);
        let rows=current["rows"].clone();current.insert("rows".into(),RuntimeValue::array(None,vec![rows.array_at(1).unwrap(),rows.array_at(0).unwrap()]).unwrap());
        let b=render(&current,&mut cache);assert_eq!(b[0],a[1]);assert_eq!(b[1],a[0]);assert_eq!(memo.stats().0,2);
        let id=instance_id("cell",&["s:a".into()],None);assert_eq!(current_hit_mutation(spec,&current,&defaults,&id,[30.,30.]).unwrap().0["total"].num(),Some(4.));
        let replacement:RuntimeValue=serde_json::from_str(r#"{"record":{"id":"a","x":60,"score":9}}"#).unwrap();
        current.insert("rows".into(),RuntimeValue::array(None,vec![rows.array_at(1).unwrap(),replacement]).unwrap());
        // A queued click must reconstruct current geometry even before a new render.
        assert!(current_hit_mutation(spec,&current,&defaults,&id,[30.,30.]).is_err());
        assert_eq!(current_hit_mutation(spec,&current,&defaults,&id,[60.,30.]).unwrap().0["total"].num(),Some(9.));
        let changed=render(&current,&mut cache);assert_eq!(changed[0],b[0]);assert_ne!(changed[1].1,b[1].1);assert_eq!(memo.stats().0,3);
    }
    #[test]
    fn streaming_target_keeps_topmost_interactive_order_and_late_errors_v88(){
        let source="state n=0;state radius=5;<Graphics width={200} height={100}><SceneShape id='lower' geometry={{kind:'rect',at:[0,0],size:[40,40]}} fill='#fff' onClick={()=>setN(1)}/><SceneShape id='upper' geometry={{kind:'rect',at:[0,0],size:[40,40]}} fill='#fff' onClick={()=>setN(2)}/><SceneShape id='passive' geometry={{kind:'circle',center:[20,20],radius:radius}} fill='#fff'/></Graphics>";
        let Node::Document{state,children,..}=parse(source).unwrap()else{panic!()};let Node::Graphics{spec}=&children[0]else{panic!()};
        assert!(current_hit_mutation(spec,&state,&state,"lower",[10.,10.]).is_err());
        assert_eq!(current_hit_mutation(spec,&state,&state,"upper",[10.,10.]).unwrap().0["n"].num(),Some(2.));
        let mut bad=state.clone();bad.insert("radius".into(),RuntimeValue::Num(-1.));
        assert_eq!(current_hit_mutation(spec,&bad,&state,"upper",[10.,10.]).unwrap_err(),"Invalid radius");
    }
    #[test]
    fn identity_is_length_delimited_and_type_tagged(){
        let key=|v:&[&str],i|instance_id("cell",&v.iter().map(|s|s.to_string()).collect::<Vec<_>>(),i);
        assert_ne!(key(&["s:a","s:b"],None),key(&["s:as:b"],None));
        assert_ne!(key(&["s:x#i1"],None),key(&["s:x"],Some(1)));
        assert_ne!(key(&["s:1"],None),key(&["n:1"],None));
        assert_eq!(key(&[],Some(2)),"cell#2");
    }
}
