#[cfg(test)] use crate::dsl::Vars;
use crate::environment::{VarRead,InlineBindings,Overlay};
use crate::{dsl::RuntimeValue,presentation::{ACCENT,EDGE,INK,MUTED,SURFACE,Scope,c,label},ui::State};
use rune::{El,Shape,LineCap,canvas,col,row};
use crate::spatial_model::*;
pub fn render_flow(spec:&FlowSpec,scope:Scope,vars:&dyn VarRead,key:&str,selection_binding:Option<String>)->Result<El,String>{
    let (layers,ids)=layout(spec)?;let selected=spec.selection.as_ref().and_then(|v|vars.get(v)).map(RuntimeValue::display).unwrap_or_default();
    let nw=132.;let nh=58.;let stride=168.;let width=(layers.len() as f32*stride-20.).max(320.);let height=(layers.iter().map(Vec::len).max().unwrap_or(1) as f32*82.+20.).max(120.);let mut pos=vec![[0.,0.];spec.nodes.len()];
    for (x,layer) in layers.iter().enumerate(){for (y,&i) in layer.iter().enumerate(){pos[i]=[8.+x as f32*stride,(height-(layer.len() as f32*82.-24.))/2.+y as f32*82.];}}
    let mut shape=Shape::new();for edge in &spec.edges {let a=pos[ids[edge.from.as_str()]];let b=pos[ids[edge.to.as_str()]];let start=[a[0]+nw,a[1]+nh/2.];let end=[b[0],b[1]+nh/2.];let mid=(start[0]+end[0])/2.;let ink=c(if edge.from==selected||edge.to==selected{ACCENT}else{"#45566b"});shape=shape.stroke(vec![start,[mid,start[1]],[mid,end[1]],end],1.7,ink).fill(vec![end,[end[0]-7.,end[1]-4.],[end[0]-7.,end[1]+4.]],ink);}
    let mut diagram=col().w(width).h(height).child(canvas(shape.view_box(width,height)).absolute(0.,0.).size(width,height));
    for (i,node) in spec.nodes.iter().enumerate(){let active=node.id==selected;let p=pos[i];let mut el=col().key(format!("{key}-{}",node.id)).absolute(p[0],p[1]).size(nw,nh).padding(8.).radius(10.).items_center().justify_center().fill(c(if active{"#172b41"}else{"#11161d"})).border(1.,c(if active{ACCENT}else{EDGE})).child(label(&node.label,12.,600.,if active{ACCENT}else{INK}));if let Some(var)=&selection_binding{let v=var.clone();let id=node.id.clone();el=el.role("button").focusable(true).focus_selected(active).on_press(move|s:&mut State|crate::presentation::apply_visual_value(s,scope,v.clone(),RuntimeValue::Text(id.clone())));}diagram=diagram.child(el);}
    let mut root=col().w_full().gap(9.).child(label(&spec.title,15.,650.,INK)).child(col().w_full().min_w(0.).scroll_x().child(diagram));
    if let Some(node)=spec.nodes.iter().find(|n|n.id==selected){root=root.child(col().w_full().gap(4.).padding(10.).radius(9.).fill(c(SURFACE)).child(label(&node.label,13.,600.,ACCENT)).child(label(&node.detail,12.,400.,INK)));}else if spec.selection.is_some(){root=root.child(label("Select a step to inspect its details",11.,400.,MUTED));}Ok(root)
}
fn sample(spec:&SurfaceSpec,vars:&dyn VarRead)->Result<(Vec<Option<f64>>,f64,f64),String>{
    let n=spec.resolution;let mut data=Vec::with_capacity(n*n);let mut lo=f64::INFINITY;let mut hi=f64::NEG_INFINITY;
    for j in 0..n{let y=spec.y_domain[0]+(spec.y_domain[1]-spec.y_domain[0])*j as f64/(n-1) as f64;for i in 0..n{let x=spec.x_domain[0]+(spec.x_domain[1]-spec.x_domain[0])*i as f64/(n-1) as f64;let local=InlineBindings([("x",RuntimeValue::Num(x)),("y",RuntimeValue::Num(y))]);let z=spec.value.eval(&Overlay{parent:vars,local:&local}).ok().and_then(|s|s.num()).filter(|z|z.is_finite());if let Some(z)=z{lo=lo.min(z);hi=hi.max(z);}data.push(z);}}
    if !lo.is_finite()||!hi.is_finite(){return Err("No finite surface samples".into());}Ok((data,lo,hi))
}
fn heat(t:f32)->rune::Color{let colors=[c("#214473"),c("#357da6"),c("#65b6b8"),c("#c8d58a"),c("#f4cb85")];let t=t.clamp(0.,1.)*4.;let i=(t.floor() as usize).min(3);colors[i].mix(colors[i+1],t-i as f32)}
pub fn render_surface(spec:&SurfaceSpec,vars:&dyn VarRead)->Result<El,String>{
    let (values,lo,hi)=sample(spec,vars)?;let n=spec.resolution;let angle=spec.azimuth.eval(vars)?.num().ok_or("Azimuth must be numeric")?.to_radians();let elevation=spec.elevation.eval(vars)?.num().ok_or("Elevation must be numeric")?.clamp(10.,85.).to_radians();let (sa,ca)=angle.sin_cos();let(se,ce)=elevation.sin_cos();
    let project=|x:f64,y:f64,z:f64|->([f32;2],f64){let u=ca*x-sa*y;let v=sa*x+ca*y;([300.+u as f32*166.,165.+(v*se-z*ce) as f32*105.],v*ce+z*se)};
    let norm=|z:f64|if hi>lo{((z-lo)/(hi-lo)).clamp(0.,1.)}else{0.5};
    let points:Vec<_>=values.iter().enumerate().map(|(i,z)|z.map(|z|{let x=2.*(i%n) as f64/(n-1) as f64-1.;let y=2.*(i/n) as f64/(n-1) as f64-1.;let t=norm(z);let(p,d)=project(x,y,1.15*t-0.55);(p,d,t)})).collect();
    let mut shape=Shape::new();for i in 0..=10{let t=-1.+i as f64*0.2;let a=project(-1.,t,-0.65).0;let b=project(1.,t,-0.65).0;let d=project(t,-1.,-0.65).0;let e=project(t,1.,-0.65).0;shape=shape.line(a,b,0.7,LineCap::Butt,c("#25313d")).line(d,e,0.7,LineCap::Butt,c("#25313d"));}
    let mut faces=Vec::new();for j in 0..n-1{for i in 0..n-1{let k=j*n+i;if let [Some(a),Some(b),Some(c),Some(d)]=[points[k],points[k+1],points[k+n+1],points[k+n]]{faces.push(([a.0,b.0,c.0,d.0],(a.1+b.1+c.1+d.1)/4.,(a.2+b.2+c.2+d.2)/4.));}}}faces.sort_by(|a,b|a.1.total_cmp(&b.1));
    for (p,_,t) in faces {let ink=heat(t as f32);shape=shape.fill(p.to_vec(),ink).stroke(vec![p[0],p[1],p[2],p[3],p[0]],0.55,c("#0c1826").alpha(0.5));}
    let mut legend=row().w_full().gap(2.);for i in 0..30{legend=legend.child(col().w(0.).grow(1.).h(7.).fill(heat(i as f32/29.)));}
    Ok(col().w_full().gap(8.).padding(12.).radius(12.).border(1.,c(EDGE)).fill(c(SURFACE)).child(label(&spec.title,15.,650.,INK)).child(canvas(shape.view_box(600.,330.)).w_full().h(spec.height).role("image").label("Projected mathematical surface")).child(legend).child(row().w_full().justify_between().child(label(format!("z min {lo:.3}"),11.,400.,MUTED)).child(label(format!("z max {hi:.3}"),11.,400.,MUTED))).child(label(format!("x ∈ [{:.2}, {:.2}] · y ∈ [{:.2}, {:.2}] · {} × {} samples",spec.x_domain[0],spec.x_domain[1],spec.y_domain[0],spec.y_domain[1],n,n),11.,400.,MUTED)))
}
#[cfg(test)]mod tests{use super::*;#[test]fn surface_sampling_and_flow_validation(){let spec:SurfaceSpec=serde_json::from_str(r#"{"title":"plane","x_domain":[-1,1],"y_domain":[-1,1],"value":{"op":"add","args":[{"var":"x"},{"var":"y"}]},"azimuth":30,"elevation":40,"resolution":8}"#).unwrap();spec.validate().unwrap();let(v,a,b)=sample(&spec,&Vars::new()).unwrap();assert_eq!((v.len(),a,b),(64,-2.,2.));let flow:FlowSpec=serde_json::from_str(r#"{"title":"cycle","nodes":[{"id":"a","label":"A"},{"id":"b","label":"B"}],"edges":[{"from":"a","to":"b"},{"from":"b","to":"a"}]}"#).unwrap();assert!(flow.validate().is_err());}}
