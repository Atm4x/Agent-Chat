//! Shared checked numeric expression properties for visual nodes.
use crate::environment::VarRead;
use crate::dsl::{Expr, RuntimeValue, Vars};

#[derive(Clone, Copy, Debug)]
pub enum Rule { Inclusive(f64, f64), Integer(i64, i64), Positive }
impl Rule {
    pub fn check(self, value: &RuntimeValue, name: &str) -> Result<f64, String> {
        value.num().filter(|n| n.is_finite() && match self {
            Self::Inclusive(min,max) => (min..=max).contains(n),
            Self::Integer(min,max) => n.fract()==0. && (min as f64..=max as f64).contains(n),
            Self::Positive => *n > 0.,
        }).ok_or_else(|| match self {
            Self::Inclusive(min,max) => format!("{name} must be a number in [{min}, {max}]"),
            Self::Positive => format!("{name} must be a positive number"),
            Self::Integer(min,max) => format!("{name} must be an integer in [{min}, {max}]"),
        })
    }
    pub fn resolve(self, expr: &Expr, vars:&dyn VarRead, name: &str) -> Result<f64,String> {
        self.check(&expr.eval(vars)?, name)
    }
    pub fn checked_constant(self, expr:&Expr, name:&str)->Result<Option<f64>,String>{
        expr.validate_arity()?;
        constant(expr)?.map(|value|self.check(&value,name)).transpose()
    }
    pub fn validate(self, expr: &Expr, name: &str) -> Result<(),String> {
        self.checked_constant(expr,name).map(|_|())
    }
}
fn constant(expr: &Expr) -> Result<Option<RuntimeValue>,String> {
    let mut refs=std::collections::BTreeSet::new(); expr.refs(&mut refs);
    if refs.is_empty() { expr.eval(&Vars::new()).map(Some) } else { Ok(None) }
}
pub fn literal(n:f64)->Expr { Expr::Lit(RuntimeValue::Num(n)) }
pub fn domain(expr:&Expr, vars:&dyn VarRead)->Result<[f64;2],String> { checked_domain(&expr.eval(vars)?) }
fn checked_domain(value:&RuntimeValue)->Result<[f64;2],String> {
    let Some([a,b])=value.vector() else { return Err("Plot domain must contain exactly two numbers".into()); };
    if !a.is_finite() || !b.is_finite() || a.abs()>1e8 || b.abs()>1e8 || b-a<1e-8 {
        return Err("Plot domain must be increasing, within ±1e8, with span ≥ 1e-8".into());
    }
    Ok([*a,*b])
}
pub fn validate_domain(expr:&Expr)->Result<(),String> {
    expr.validate_arity()?; if let Some(v)=constant(expr)? { checked_domain(&v)?; } Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderRange { pub min:f64, pub max:f64, pub step:f64 }
impl SliderRange {
    pub const LIMIT:Rule=Rule::Inclusive(-1e8,1e8);
    pub fn resolve(min:&Expr,max:&Expr,step:&Expr,vars:&dyn VarRead)->Result<Self,String> {
        Self::new(Self::LIMIT.resolve(min,vars,"Slider min")?,Self::LIMIT.resolve(max,vars,"Slider max")?,Rule::Positive.resolve(step,vars,"Slider step")?)
    }
    fn new(min:f64,max:f64,step:f64)->Result<Self,String> {
        if min>=max || (min as f32)>=(max as f32) || !(step as f32).is_finite() || (step as f32)<=0. {
            return Err("Slider range/step is not representable by the native control".into());
        }
        Ok(Self{min,max,step})
    }
    pub fn constant(min:&Expr,max:&Expr,step:&Expr)->Result<Option<Self>,String> {
        match (constant(min)?,constant(max)?,constant(step)?) {
            (Some(min),Some(max),Some(step))=>Self::new(Self::LIMIT.check(&min,"Slider min")?,Self::LIMIT.check(&max,"Slider max")?,Rule::Positive.check(&step,"Slider step")?).map(Some),
            _=>Ok(None),
        }
    }
    pub fn contains(self,v:f64)->bool { (self.min..=self.max).contains(&v) }
    #[cfg(any(feature="desktop",test))]
    pub fn native_value(self,v:f64)->f32 { v.clamp(self.min,self.max) as f32 }
    #[cfg(any(feature="desktop",test))]
    pub fn from_native(self,v:f32)->Result<f64,String> {
        if !v.is_finite() || v<self.min as f32 || v>self.max as f32 {return Err("Invalid native slider value".into());}
        if v==self.min as f32 {return Ok(self.min);}
        if v==self.max as f32 {return Ok(self.max);}
        let n=((f64::from(v)-f64::from(self.min as f32))/f64::from(self.step as f32)).round();
        let value=self.min+n*self.step;
        let decimals=|n:f64|n.to_string().split_once('.').map_or(0,|(_,s)|s.len());
        let precision=decimals(self.min).max(decimals(self.step));
        let value=if precision<=12 {format!("{value:.precision$}").parse::<f64>().unwrap_or(value)}else{value};
        Ok(value.clamp(self.min,self.max))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reactive_numeric_properties_share_frontends_and_checked_projection() {
        use crate::dsl::{Node,parse};
        let jsx=parse(include_str!("../../../tests/fixtures/v62_numeric.jsx")).unwrap();
        let json=parse(include_str!("../../../tests/fixtures/v62_numeric.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,derived,children,..}=&jsx else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Slider{min,max,step,..}=&children[3]else{panic!()};
        let Node::Progress{max:progress,..}=&children[4]else{panic!()};
        let Node::Plot{domain:plot,height,..}=&children[5]else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        let mut cache=crate::data_ui::DerivedCache::default();
        for (limit,expected_step,expected_height) in [(10.,1.,245.),(4.,0.5,150.),(0.,0.5,150.),(10.,1.,245.)] {
            let mut vars=state.clone();vars.insert("limit".into(),RuntimeValue::Num(limit));
            let (vars,err)=cache.evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");
            assert_eq!(vars["sample"],RuntimeValue::Num(8.));
            let range=SliderRange::resolve(min,max,step,&vars);
            let d=domain(plot,&vars);
            let capacity=Rule::Positive.resolve(progress,&vars,"Progress max");
            if limit==0. { assert!(range.is_err()&&d.is_err()&&capacity.is_err()); }
            else {assert_eq!(range.unwrap(),SliderRange{min:0.,max:limit,step:expected_step});assert_eq!(d.unwrap(),[-limit,limit]);assert_eq!(capacity.unwrap(),limit);}
            assert_eq!(Rule::Inclusive(120.,360.).resolve(height,&vars,"Plot height").unwrap(),expected_height);
        }
    }
    #[test]
    fn typed_bounds_and_domains_reject_invalid_constants_and_dynamic_values() {
        use crate::dsl::{Node,parse};
        for src in [
            "state n=1;state b=true;<Slider bind={n} label='n' min={0} max={b}/>",
            "state n=1;<Slider bind={n} label='n' min={2} max={1}/>",
            "state n=1;<Slider bind={n} label='n' min={0} max={4} step={0}/>",
            "state n=5;<Slider bind={n} label='n' min={0} max={4}/>",
            "ui;<Progress label='p' value={1} max={0}/>",
            "ui;<Plot title='p' domain={[0,0]} series={[{name:'a',value:x}]}/>",
            "ui;<Plot title='p' domain={[0,1,2]} series={[{name:'a',value:x}]}/>",
            "state h='bad';<Plot title='p' domain={[0,1]} height={h} series={[{name:'a',value:x}]}/>",
            "state d=['a','b'];<Heatmap title='h' xDomain={d} yDomain={[0,1]} value={x+y}/>",
        ] {assert!(parse(src).is_err(),"Accepted {src}");}
        let source="state n=1;state lo=0;state hi=4;state step=1;state d=[0,1];state h=200;<Column><Slider bind={n} label='n' min={lo} max={hi} step={step}/><LineChart title='l' labels={['a']} series={[{name:'a',values:[1]}]} height={h}/><Heatmap title='h' xDomain={d} yDomain={[lo,hi]} height={h} value={x+y}/><Parametric title='p' domain={d} height={h} series={[{name:'p',x:t,y:t*t}]}/></Column>";
        let root=parse(source).unwrap();let Node::Document{state,children,..}=root else{panic!()};let Node::Column{children,..}=&children[0]else{panic!()};
        let Node::Slider{min,max,step,..}=&children[0]else{panic!()};let Node::LineChart{height,..}=&children[1]else{panic!()};let Node::Heatmap{x_domain,y_domain,..}=&children[2]else{panic!()};let Node::Parametric{domain:pd,..}=&children[3]else{panic!()};
        assert_eq!(domain(x_domain,&state).unwrap(),[0.,1.]);assert_eq!(domain(y_domain,&state).unwrap(),[0.,4.]);assert_eq!(domain(pd,&state).unwrap(),[0.,1.]);
        let mut vars=state.clone();vars.insert("lo".into(),RuntimeValue::Num(5.));vars.insert("h".into(),RuntimeValue::Num(500.));vars.insert("d".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(2.)]).unwrap());
        assert!(SliderRange::resolve(min,max,step,&vars).is_err());assert!(Rule::Inclusive(80.,360.).resolve(height,&vars,"LineChart height").is_err());assert!(domain(x_domain,&vars).is_err());assert!(domain(y_domain,&vars).is_err());assert!(domain(pd,&vars).is_err());
    }
    #[test]
    fn native_range_roundtrip_and_exact_endpoints() {
        let r=SliderRange::new(0.5,3.05,0.1).unwrap();
        assert_eq!(r.from_native(2.79999995).unwrap(),2.8);
        assert_eq!(r.from_native(3.05_f32).unwrap(),3.05);
        assert_eq!(r.native_value(9.),3.05_f32);
        assert!(!r.contains(9.));
        assert!(r.from_native(f32::NAN).is_err());
        assert!(SliderRange::new(99999999.,1e8,1.).is_err());
        assert!(SliderRange::new(0.,1.,1e-50).is_err());
    }
}
