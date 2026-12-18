use crate::environment::VarRead;
use crate::dsl::{Expr, RuntimeValue, TextTone};
#[cfg(test)] use crate::dsl::Vars;
use serde::Deserialize;
use crate::numeric_prop::{Rule,literal};

pub fn color(s: &str) -> bool {
    matches!(s,"ink"|"muted"|"accent"|"success"|"danger"|"warning"|"surface"|"panel"|"edge"|"background"|"info_soft"|"success_soft"|"warning_soft"|"danger_soft") || s.strip_prefix('#').is_some_and(|v| matches!(v.len(),3|6|8)&&v.bytes().all(|b|b.is_ascii_hexdigit()))
}
fn range(x:f32,min:f32,max:f32)->bool{ x.is_finite()&&(min..=max).contains(&x) }
#[derive(Clone,Copy,Debug,Default,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Axis { #[default] Column, Row, Grid }
#[derive(Clone,Copy,Debug,Default,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Alignment { Start, Center, End, #[default] Stretch }
#[derive(Clone,Copy,Debug,Default,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Justify { #[default] Start, Center, End, Between }
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Width { Fill, Fit }
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Border {pub color:Expr, #[serde(default="one")]pub width:Expr}
fn one()->Expr{literal(1.)}
fn gap()->Expr{literal(8.)}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxStyle {
    #[serde(default)]pub direction:Axis,
    #[serde(default)]pub align:Alignment,
    #[serde(default)]pub justify:Option<Justify>,
    #[serde(default="gap")]pub gap:Expr,
    #[serde(default)]pub padding:Option<Expr>,
    #[serde(default)]pub radius:Option<Expr>,
    #[serde(default)]pub background:Option<Expr>,
    #[serde(default)]pub border:Option<Border>,
    #[serde(default)]pub width:Option<Width>,
    #[serde(default)]pub width_px:Option<Expr>,
    #[serde(default)]pub min_width:Option<Expr>,
    #[serde(default)]pub max_width:Option<Expr>,
    #[serde(default)]pub height:Option<Expr>,
    #[serde(default)]pub opacity:Option<Expr>,
    #[serde(default)]pub offset:Option<[Expr;2]>,
    #[serde(default)]pub transition:Option<TransitionSpec>,
    #[serde(default)]pub flex:Option<Expr>,
    #[serde(default)]pub columns:Option<Expr>,
    #[serde(default)]pub min_column_width:Option<Expr>,
    #[serde(default)]pub wrap:bool,
    #[serde(default)]pub clip:bool,
}
#[derive(Clone,Copy,Debug,Default,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Easing { Linear, EaseIn, #[default] EaseOut, EaseInOut }
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionSpec {
    pub duration_ms:u32,
    #[serde(default)]pub easing:Easing,
    #[serde(default)]pub paint_spring_ms:Option<u32>,
}
impl TransitionSpec {
    fn validate(&self)->Result<(),String>{
        if !(16..=2000).contains(&self.duration_ms)||self.paint_spring_ms.is_some_and(|n|!(16..=2000).contains(&n)) {return Err("Transition durations must be 16–2000 ms".into());}Ok(())
    }
}
const SPACING:Rule=Rule::Inclusive(0.,40.);
const DIMENSION:Rule=Rule::Inclusive(0.,1024.);
const RADIUS:Rule=Rule::Inclusive(0.,48.);
const OPACITY:Rule=Rule::Inclusive(0.,1.);
const OFFSET:Rule=Rule::Inclusive(-256.,256.);
const FLEX:Rule=Rule::Inclusive(0.01,20.);
const TRACKS:Rule=Rule::Integer(1,8);
const MIN_TRACK:Rule=Rule::Inclusive(80.,600.);
const BORDER_WIDTH:Rule=Rule::Inclusive(0.,6.);
#[derive(Debug)]
pub struct ResolvedBox<'a> {
    pub style:&'a BoxStyle,
    pub gap:f32,
    pub padding:f32,
    pub justify:Justify,
    pub radius:f32,
    pub background:Option<String>,
    pub border:Option<(String,f32)>,
    pub width_px:Option<f32>,
    pub min_width:Option<f32>,
    pub max_width:Option<f32>,
    pub height:Option<f32>,
    pub opacity:f32,
    pub offset:[f32;2],
    pub flex:Option<f32>,
    pub columns:Option<usize>,
    pub min_column_width:Option<f32>,
}
impl BoxStyle {
    pub fn numeric_exprs(&self)->impl Iterator<Item=(&Expr,Rule,&'static str)> {
        std::iter::once((&self.gap,SPACING,"Layout gap"))
            .chain(self.padding.iter().map(|e|(e,SPACING,"Layout padding")))
            .chain(self.radius.iter().map(|e|(e,RADIUS,"Layout radius")))
            .chain(self.width_px.iter().map(|e|(e,DIMENSION,"Layout width")))
            .chain(self.min_width.iter().map(|e|(e,DIMENSION,"Layout min width")))
            .chain(self.max_width.iter().map(|e|(e,DIMENSION,"Layout max width")))
            .chain(self.height.iter().map(|e|(e,DIMENSION,"Layout height")))
            .chain(self.opacity.iter().map(|e|(e,OPACITY,"Layout opacity")))
            .chain(self.offset.iter().flatten().map(|e|(e,OFFSET,"Layout offset")))
            .chain(self.flex.iter().map(|e|(e,FLEX,"Layout flex")))
            .chain(self.columns.iter().map(|e|(e,TRACKS,"Layout columns")))
            .chain(self.min_column_width.iter().map(|e|(e,MIN_TRACK,"Layout min column width")))
            .chain(self.border.iter().map(|b|(&b.width,BORDER_WIDTH,"Layout border width")))
    }
    pub fn paint_exprs(&self)->impl Iterator<Item=&Expr>{self.background.iter().chain(self.border.iter().map(|b|&b.color))}
    pub fn validate(&self)->Result<(),String>{
        if self.width.is_some()&&self.width_px.is_some()||self.flex.is_some()&&(self.width.is_some()||self.width_px.is_some())||self.columns.is_some()&&self.min_column_width.is_some()||(!matches!(self.direction,Axis::Grid)&&(self.columns.is_some()||self.min_column_width.is_some()))||self.wrap&&!matches!(self.direction,Axis::Row){return Err("Invalid layout style or conflicting sizing properties".into());}
        for (expr,rule,name) in self.numeric_exprs(){rule.validate(expr,name)?;}
        let constant=|e:Option<&Expr>|e.map(|e|DIMENSION.checked_constant(e,"Layout width bound")).transpose().map(Option::flatten);
        if constant(self.min_width.as_ref())?.zip(constant(self.max_width.as_ref())?).is_some_and(|(a,b)|a>b){return Err("Layout min width must not exceed max width".into());}
        for expr in self.paint_exprs(){expr.validate_arity()?;if let Expr::Lit(value)=expr{paint(value)?;}}
        if let Some(spec)=&self.transition{spec.validate()?;}
        Ok(())
    }
    pub fn expression_cost(&self)->usize {
        self.numeric_exprs().map(|(e,_,_)|e).chain(self.paint_exprs()).filter(|e|!matches!(e,Expr::Lit(_))).map(Expr::cost).sum()
    }
    pub fn resolve(&self,vars:&dyn VarRead)->Result<ResolvedBox<'_>,String>{
        let num=|expr:&Expr,rule:Rule,name:&str|rule.resolve(expr,vars,name).map(|n|n as f32);
        let optional=|expr:Option<&Expr>,rule:Rule,name:&str|expr.map(|e|num(e,rule,name)).transpose();
        let dim=|expr:Option<&Expr>,name:&str|optional(expr,DIMENSION,name);
        let min_width=dim(self.min_width.as_ref(),"Layout min width")?;
        let max_width=dim(self.max_width.as_ref(),"Layout max width")?;
        if min_width.zip(max_width).is_some_and(|(a,b)|a>b){return Err("Layout min width must not exceed max width".into());}
        let border=self.border.as_ref().map(|b|->Result<_,String>{Ok((paint(&b.color.eval(vars)?)?,num(&b.width,BORDER_WIDTH,"Layout border width")?))}).transpose()?;
        let background=self.background.as_ref().map(|e|paint(&e.eval(vars)?)).transpose()?;
        let decorated=background.is_some()||border.as_ref().is_some_and(|(_,w)|*w>0.);
        let height=dim(self.height.as_ref(),"Layout height")?;
        let inset=if decorated{height.map_or(12.,|h|((h-22.)/2.).clamp(0.,12.))}else{0.};
        Ok(ResolvedBox{style:self,
            gap:num(&self.gap,SPACING,"Layout gap")?,padding:optional(self.padding.as_ref(),SPACING,"Layout padding")?.unwrap_or(inset),radius:optional(self.radius.as_ref(),RADIUS,"Layout radius")?.unwrap_or(if decorated{10.}else{0.}),
            justify:self.justify.unwrap_or(if decorated&&height.is_some()&&matches!(self.direction,Axis::Column){Justify::Center}else{Justify::Start}),
            background,border,
            width_px:dim(self.width_px.as_ref(),"Layout width")?,min_width,max_width,height,
            opacity:optional(self.opacity.as_ref(),OPACITY,"Layout opacity")?.unwrap_or(1.),
            offset:match &self.offset{Some([x,y])=>[num(x,OFFSET,"Layout offset")?,num(y,OFFSET,"Layout offset")?],None=>[0.,0.]},
            flex:optional(self.flex.as_ref(),FLEX,"Layout flex")?,columns:optional(self.columns.as_ref(),TRACKS,"Layout columns")?.map(|n|n as usize),
            min_column_width:optional(self.min_column_width.as_ref(),MIN_TRACK,"Layout min column width")?,
        })
    }
}
fn paint(value:&RuntimeValue)->Result<String,String>{
    match value{RuntimeValue::Text(s) if color(s)=>Ok(s.clone()),_=>Err("Invalid layout color".into())}
}

fn size()->f32{14.}fn weight()->f32{400.}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Typography {
    pub text:String,
    #[serde(default="size")]pub size:f32,
    #[serde(default="weight")]pub weight:f32,
    #[serde(default)]pub tone:Option<TextTone>,
    #[serde(default)]pub color:Option<String>,
    #[serde(default)]pub align:Alignment,
    #[serde(default)]pub mono:bool,
    #[serde(default)]pub italic:bool,
    #[serde(default)]pub nowrap:bool,
    #[serde(default)]pub tabular:bool,
}
impl Typography {pub fn validate(&self)->Result<(),String>{if self.text.len()>8192||!range(self.size,9.,48.)||!range(self.weight,100.,900.)||self.color.as_deref().is_some_and(|c|!color(c))||self.color.is_some()&&self.tone.is_some(){Err("Invalid typography style".into())}else{Ok(())}}}
#[derive(Clone,Copy,Debug,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum IconName { Lock, Check, Close, CircleX, ArrowRight, ChevronDown, ChevronRight, Clock, Search, Copy, Plus, Minus, Star, Eye, EyeOff }
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IconSpec {
    pub name:IconName,
    #[serde(default="icon_size")]pub size:f32,
    #[serde(default="icon_color")]pub color:String,
    #[serde(default)]pub label:Option<String>,
}
fn icon_size()->f32{18.}fn icon_color()->String{"muted".into()}
impl IconSpec {pub fn validate(&self)->Result<(),String>{if !range(self.size,10.,64.)||!color(&self.color)||self.label.as_ref().is_some_and(|s|s.len()>160||s.chars().any(char::is_control)){Err("Invalid icon style".into())}else{Ok(())}}}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BarSegment {pub label:String,pub value:Expr,pub color:String}
fn bar_height()->f32{8.}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentBar {pub segments:Vec<BarSegment>,#[serde(default="bar_height")]pub height:f32,#[serde(default)]pub legend:bool}
impl SegmentBar {pub fn validate(&self)->Result<(),String>{if !(1..=12).contains(&self.segments.len())||!range(self.height,4.,32.)||self.segments.iter().any(|s|s.label.len()>256||!color(&s.color)||matches!(&s.value,Expr::Lit(v) if v.num().is_some_and(|x|x<0.))){return Err("Invalid segmented indicator".into());}for s in &self.segments{s.value.validate_arity()?;}Ok(())}
    pub fn fractions(&self,vars:&dyn VarRead)->Result<Vec<f64>,String>{let values=self.segments.iter().map(|s|s.value.eval(vars)?.num().filter(|v|v.is_finite()&&*v>=0.).ok_or_else(||"Segment values must be finite and nonnegative".into())).collect::<Result<Vec<f64>,String>>()?;let max=values.iter().copied().fold(0.,f64::max);if max==0.{return Ok(values);}let total=values.iter().map(|v|v/max).sum::<f64>();Ok(values.iter().map(|v|(v/max)/total).collect())}
}
#[derive(Clone,Copy,Debug,Default,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum TableStyle {#[default] Panel, Plain}

#[cfg(test)]mod tests{
    use super::*;
    use crate::dsl::{parse,Vars,RuntimeValue};
    #[test]
    fn reactive_layout_transition_parity_and_bounds(){
        let jsx=include_str!("../../../tests/fixtures/v51_motion.jsx");
        let json=include_str!("../../../tests/fixtures/v51_motion.json");
        let parsed=parse(jsx).unwrap();
        assert_eq!(format!("{parsed:?}"),format!("{:?}",parse(json).unwrap()));
        let crate::dsl::Node::Document{state,derived,children,..}=parsed else{panic!()};
        let crate::dsl::Node::Card{children,..}=&children[0] else{panic!()};
        let crate::dsl::Node::Box{style,..}=&children[1] else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(&state,&derived).unwrap();
        let (vars,errors)=crate::data_ui::DerivedCache::default().evaluate(state.clone(),&plan);
        assert!(errors.is_empty());
        let target=style.resolve(&vars).unwrap();assert_eq!(target.width_px,Some(100.));assert_eq!(target.opacity,1.);
        let mut bad=vars.clone();bad.insert("span".into(),RuntimeValue::Num(2000.));assert!(style.resolve(&bad).is_err());
        bad=vars.clone();bad.insert("fade".into(),RuntimeValue::Num(-1.));assert!(style.resolve(&bad).is_err());
        for source in [
            "state n=1;<Box widthPx={missing}/>",
            "state n=true;<Box widthPx={n}/>",
            "state n=1;<Box background={n}/>",
            "state n=1;<Box opacity={1.1}/>",
            "state n=1;<Box offset={[257,0]}/>",
            "state n=1;<Box background='not_a_color'/>",
            "state n=1;<Box transition={{durationMs:0}}/>",
            "state n=1;<Box transition={{durationMs:2001}}/>",
            "state n=1;<Box transition={{durationMs:300,easing:'bogus'}}/>",
            "state n=1;<Box transition={{durationMs:300,paintSpringMs:0}}/>",
            "state n=1;<Box style={{}} widthPx={n}/>",
            "state n=1;<Box transition={{durationMs:300,duration_ms:300}}/>",
            "state n=1;<Box width='fit' widthPx={n}/>",
        ] {assert!(parse(source).is_err(),"accepted {source}");}
    }
    #[test]
    fn complete_layout_geometry_uses_checked_reactive_expressions() {
        use crate::dsl::Node;
        let jsx=parse(include_str!("../../../tests/fixtures/v63_layout.jsx")).unwrap();
        let json=parse(include_str!("../../../tests/fixtures/v63_layout.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,derived,children,..}=&jsx else{panic!()};let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Box{style:outer,children:parts}=&children[1]else{panic!()};let Node::Box{style:inner,..}=&parts[0]else{panic!()};let Node::Box{style:adaptive,..}=&children[3]else{panic!()};
        let Node::Grid{columns,..}=&children[2]else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        for (compact,n,spacing,weight,color,track) in [(false,3.,16.,2.,"#78b6fa",100.),(true,1.,4.,1.,"#62d1b3",220.)] {
            let mut vars=state.clone();vars.insert("compact".into(),RuntimeValue::Bool(compact));vars.insert("trackCount".into(),RuntimeValue::Num(n));
            let (mut vars,errors)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(errors.is_empty());
            let out=outer.resolve(&vars).unwrap();assert_eq!((out.gap,out.padding),(spacing,spacing));
            let inset=inner.resolve(&vars).unwrap();assert_eq!(inset.flex,Some(weight));assert_eq!(inset.min_width,Some(30.));assert_eq!(inset.max_width,Some(260.));assert_eq!(inset.border,Some((color.into(),if compact{2.}else{1.})));
            assert_eq!(adaptive.resolve(&vars).unwrap().min_column_width,Some(track));assert_eq!(Rule::Integer(1,4).resolve(columns,&vars,"Grid columns").unwrap(),n);
            vars.insert("low".into(),RuntimeValue::Num(500.));assert!(inner.resolve(&vars).unwrap_err().contains("must not exceed"));
            vars.insert("trackCount".into(),RuntimeValue::Num(2.5));assert!(Rule::Integer(1,4).resolve(columns,&vars,"Grid columns").is_err());
            vars.insert("edge".into(),RuntimeValue::Text("bad".into()));assert!(inner.resolve(&vars).is_err());
        }
        for bad in ["state n=1;<Box gap={true}/>","ui;<Box padding={41}/>","ui;<Box direction='grid' columns={2.5}/>","ui;<Grid columns={5}><Text>Bad</Text></Grid>","ui;<Column gap={25}><Text>Bad</Text></Column>","ui;<Box border={{color:1,width:1}}/>","ui;<Box minWidth={10+10} maxWidth={10}/>","ui;<Box flex={0}/>"]{assert!(parse(bad).is_err(),"Accepted {bad}");}
    }
    #[test]fn native_icons_and_standalone_refs(){
        assert!(parse(r#"{"type":"icon","spec":{"name":"lock","size":22,"color":"muted","label":"Locked"}}"#).is_ok());
        for bad in [r#"{"type":"icon","spec":{"name":"missing"}}"#,r#"{"type":"icon","spec":{"name":"lock","size":500}}"#,r#"{"type":"icon","spec":{"name":"lock","color":"bogus"}}"#]{assert!(parse(bad).is_err());}
        let reference=format!(r#"{{"type":"diff_ref","snapshot_id":"{}"}}"#,"a".repeat(64));assert!(parse(&reference).is_ok());assert!(parse(&format!(r#"{{"type":"box","style":{{}},"children":[{reference}]}}"#)).is_err());
    }
    #[test]fn layout_and_typography_validation(){for s in [r#"{"type":"box","style":{"flex":1,"width":"fit"},"children":[]}"#,r#"{"type":"box","style":{"min_width":90,"max_width":30},"children":[]}"#,r#"{"type":"typography","spec":{"text":"x","size":99}}"#,r#"{"type":"box","style":{},"children":[{"type":"value","label":"X","value":{"var":"unknown"}}]}"#,r#"{"type":"table","columns":["a","b"],"rows":[],"weights":[1]}"#]{assert!(parse(s).is_err(),"{s}");}}
    #[test]fn segment_normalization_and_reactivity(){let s:SegmentBar=serde_json::from_str(r#"{"segments":[{"label":"SAT","value":{"var":"n"},"color":"success"},{"label":"UNSAT","value":34,"color":"danger"}]}"#).unwrap();let mut v=Vars::from([("n".into(),RuntimeValue::Num(386.))]);assert!((s.fractions(&v).unwrap()[0]-386./420.).abs()<1e-12);v.insert("n".into(),RuntimeValue::Num(34.));assert_eq!(s.fractions(&v).unwrap(),vec![0.5,0.5]);v.insert("n".into(),RuntimeValue::Num(-1.));assert!(s.fractions(&v).is_err());}
    #[test]fn validates_scoped_graphics_labels(){let bad=r#"{"type":"graphics","spec":{"width":300,"height":200,"labels":[{"text":"a","at":[{"var":"unknown"},0],"size":[30,30]}]}}"#;assert!(parse(bad).is_err());let good=bad.replace("{\"var\":\"unknown\"}","0");assert!(parse(&good).is_ok());}
}

#[cfg(test)]
#[test]
fn decorated_box_insets_and_auto_alignment(){
    let decode=|s:&str|serde_json::from_str::<BoxStyle>(s).unwrap();
    for (json,padding,radius,center) in [
        (r#"{}"#,0.,0.,false),
        (r#"{"background":"panel"}"#,12.,10.,false),
        (r#"{"background":"panel","height":34}"#,6.,10.,true),
        (r#"{"background":"panel","height":70}"#,12.,10.,true),
        (r#"{"background":"panel","padding":0,"radius":0,"justify":"start","height":70}"#,0.,0.,false),
    ]{let style=decode(json);let r=style.resolve(&Vars::new()).unwrap();assert_eq!((r.padding,r.radius,matches!(r.justify,Justify::Center)),(padding,radius,center));}
}
