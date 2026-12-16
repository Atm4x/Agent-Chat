#[cfg(test)] use crate::dsl::Vars;
use crate::environment::{VarRead,InlineBindings,Overlay};
use crate::{
    dsl::{Expr, PlotSeries, RuntimeValue},
    presentation::{BG, INK, Scope, VisualState, c, label},
    visual_style::{EDGE, MUTED},
    ui::State,
};
use rune::{Color, El, LineCap, Shape, canvas, col, row};
const N: usize = 121;
const W: f32 = 600.;
const H: f32 = 260.;
const COLORS: [&str; 5] = ["#78b6fa", "#62d1b3", "#f4b76f", "#ec8590", "#b3c9d9"];
fn number(e: &Expr, vars:&dyn VarRead) -> Option<f64> {
    e.eval(vars).ok()?.num()
}
fn fmt(v: f64) -> String {
    if v.abs() >= 1e5 || (v != 0. && v.abs() < 0.001) {
        format!("{v:.1e}")
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}
fn frac(v: f64, d: [f64; 2]) -> f32 {
    ((v - d[0]) / (d[1] - d[0])) as f32
}
fn mix(d: [f64; 2], t: f64) -> f64 {
    d[0] + (d[1] - d[0]) * t
}
fn extent(values: impl Iterator<Item = f64>) -> Result<[f64; 2], String> {
    let (a, b) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
        (a.min(v), b.max(v))
    });
    if !a.is_finite() || !b.is_finite() {
        return Err("No finite plot samples".into());
    }
    let pad = ((b - a) * 0.07).max(if a == b { a.abs() * 0.1 + 0.1 } else { 1e-12 });
    Ok([a - pad, b + pad])
}
fn shell(title: &str) -> El {
    crate::visual_style::card().children((!title.is_empty()).then(|| label(title, 15., 600., INK)))
}
fn frame(
    shape: Shape,
    height: f32,
    xd: [f64; 2],
    yd: [f64; 2],
    xl: &str,
    yl: &str,
    key: &str,
    hover: Option<(Scope, String, u64)>,
) -> El {
    let mut axis = col()
        .w(55.)
        .h(height + 14.)
        .offset(0., -7.)
        .items_end()
        .justify_between()
        .pr(8.);
    for i in 0..=4 {
        axis = axis.child(label(fmt(mix(yd, 1. - i as f64 / 4.)), 10.5, 400., MUTED).h(14.));
    }
    let mut plot = col().key(key.to_owned()).w_full().h(height).child(
        canvas(shape.view_box(W, H))
            .absolute(0., 0.)
            .w_full()
            .h_full(),
    );
    if let Some((sc, p, revision)) = hover {
        let p2 = p.clone();
        let camera=(sc,p.clone());
        let wheel=camera.clone();
        let magnify=camera.clone();
        let drag=camera.clone();
        plot = plot
            .on_pointer_move_local(move |s: &mut State, e, _| {
                if e.w > 0. {
                    let i = ((e.x / e.w).clamp(0., 1.) * (N - 1) as f32).round() as usize;
                    s.visual.hover.insert((sc, p.clone()), crate::visual_items::HoverSample{projection:Some(revision),index:i});
                }
            })
            .on_drag(move |s:&mut State,d,_| {
                let view=s.visual.graphics.plots.entry(drag.clone()).or_default();
                match d.phase {
                    rune::Phase::Down=>d.data=view.center as f32,
                    rune::Phase::Move if d.w>0.=>{view.center=(d.data as f64-d.dx as f64/d.w as f64/view.zoom).clamp(-8.,9.);},
                    rune::Phase::Up if d.cancelled()=>view.center=d.data as f64,
                    _=>{}
                }
            })
            .on_wheel(move |s:&mut State,e,_| {
                if !e.mods.ctrl && !e.mods.cmd {return false;}
                let view=s.visual.graphics.plots.entry(wheel.clone()).or_default();
                *view=view.change((e.dy as f64*0.006).exp().clamp(0.5,2.),0.);true
            })
            .on_magnify(move |s:&mut State,e,_| {
                let view=s.visual.graphics.plots.entry(magnify.clone()).or_default();
                *view=view.change((1.+e.delta as f64).clamp(0.5,2.),0.);true
            })
            .on_hover_change(move |s: &mut State, inside, _| {
                if !inside {
                    s.visual.hover.remove(&(sc, p2.clone()));
                }
            });
    }
    let mut xs = row().w_full().justify_between().pt(5.);
    for i in 0..=4 {
        xs = xs.child(label(fmt(mix(xd, i as f64 / 4.)), 10.5, 400., MUTED));
    }
    col()
        .w_full()
        .gap(5.)
        .child(label(yl, 11., 500., MUTED))
        .child(
            row().w_full().items_start().child(axis).child(
                col().grow(1.).min_w(0.).child(plot).child(xs).child(
                    row()
                        .w_full()
                        .justify_center()
                        .child(label(xl, 11., 500., MUTED)),
                ),
            ),
        )
}
fn grid() -> Shape {
    let mut sh = Shape::new();
    for i in 0..=4 {
        let t = i as f32 / 4.;
        sh = sh.line([0., H * t], [W, H * t], 0.7, LineCap::Butt, c(EDGE));
        sh = sh.line([W * t, 0.], [W * t, H], 0.7, LineCap::Butt, c(EDGE));
    }
    sh
}
struct Sampled {
    name: String,
    ink: Color,
    points: bool,
    values: Vec<Option<f64>>,
    band: Vec<Option<[f64; 2]>>,
}
fn sample(vars:&dyn VarRead, domain: [f64; 2], series: &[PlotSeries]) -> Result<Vec<Sampled>, String> {
    series
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let ink = if let Some(hex) = &s.color {
                rune::color::hex(hex).ok_or("Invalid plot color")?
            } else {
                c(COLORS[i % COLORS.len()])
            };
            let mut values = Vec::with_capacity(N);
            let mut band = Vec::with_capacity(N);
            for j in 0..N {
                let local=InlineBindings([("x",RuntimeValue::Num(mix(domain,j as f64/(N-1) as f64)))]);
                let locals=Overlay{parent:vars,local:&local};
                values.push(number(&s.value, &locals));
                band.push(s.band.as_ref().and_then(|b| {
                    let a = number(&b[0], &locals)?;
                    let b = number(&b[1], &locals)?;
                    (a <= b).then_some([a, b])
                }));
            }
            Ok(Sampled {
                name: s.name.resolve(vars)?,
                ink,
                points: s.points,
                values,
                band,
            })
        })
        .collect()
}
fn domain_revision(domain:[f64;2])->u64 {
    use std::hash::{Hash,Hasher};
    let mut h=std::collections::hash_map::DefaultHasher::new();
    domain.map(f64::to_bits).hash(&mut h);
    h.finish()
}
pub fn render_plot(
    scope: Scope,
    path: &str,
    vars:&dyn VarRead,
    state: &VisualState,
    title: &str,
    xl: &str,
    yl: &str,
    domain: [f64; 2],
    series: &[PlotSeries],
    height: f32,
) -> Result<El, String> {
    let camera=(scope,path.to_owned());
    let viewport=state.graphics.plots.get(&camera).copied().unwrap_or_default();
    let domain=viewport.domain(domain);
    let revision=domain_revision(domain);
    let data = sample(vars, domain, series)?;
    let range = extent(data.iter().flat_map(|s| {
        s.values
            .iter()
            .flatten()
            .copied()
            .chain(s.band.iter().flatten().flat_map(|b| b.iter().copied()))
    }))?;
    let pt = |i: usize, y: f64| [i as f32 / (N - 1) as f32 * W, (1. - frac(y, range)) * H];
    let mut sh = grid();
    for s in &data {
        let mut i = 0;
        while i < N {
            while i < N && s.band[i].is_none() {
                i += 1;
            }
            let start = i;
            while i < N && s.band[i].is_some() {
                i += 1;
            }
            if i - start >= 2 {
                let mut polygon: Vec<_> =
                    (start..i).map(|j| pt(j, s.band[j].unwrap()[0])).collect();
                polygon.extend((start..i).rev().map(|j| pt(j, s.band[j].unwrap()[1])));
                sh = sh.fill(polygon, s.ink.alpha(0.17));
            }
        }
        let mut i = 0;
        while i < N {
            while i < N && s.values[i].is_none() {
                i += 1;
            }
            let start = i;
            while i < N && s.values[i].is_some() {
                i += 1;
            }
            let points: Vec<_> = (start..i).map(|j| pt(j, s.values[j].unwrap())).collect();
            if s.points {
                for p in points.iter().step_by(5) {
                    sh = sh.line(*p, [p[0] + 0.01, p[1]], 4., LineCap::Round, s.ink);
                }
            } else if points.len() > 1 {
                sh = sh.stroke(points, 2.1, s.ink);
            }
        }
    }
    let hovered = state
        .hover
        .get(&(scope, path.to_owned()))
        .and_then(|sample|sample.index_for(Some(revision)))
        .filter(|i| *i < N);
    if let Some(i) = hovered {
        let x = pt(i, range[0])[0];
        sh = sh.line([x, 0.], [x, H], 1., LineCap::Butt, c(MUTED));
        for s in &data {
            if let Some(v) = s.values[i] {
                let p = pt(i, v);
                sh = sh.line(p, [p[0] + 0.01, p[1]], 7., LineCap::Round, s.ink);
            }
        }
    }
    let mut legend = col().gap(4.);
    for chunk in data.chunks(3) {
        let mut r = row().gap(14.).w_full().flex_wrap();
        for s in chunk {
            let name = if let Some(i) = hovered {
                format!(
                    "{} · {}",
                    s.name,
                    s.values[i].map(fmt).unwrap_or("—".into())
                )
            } else {
                s.name.clone()
            };
            r = r.child(
                row()
                    .gap(6.)
                    .items_center()
                    .child(col().size(9., 9.).radius(4.5).fill(s.ink))
                    .child(label(name, 11.5, 500., INK)),
            );
        }
        legend = legend.child(r);
    }
    let mut controls=row().gap(6.).items_center().flex_wrap();
    for (caption,factor,shift) in [("−",0.8,0.),("+",1.25,0.),("←",1.,-0.25),("→",1.,0.25),("Reset",0.,0.)] {
        let k=camera.clone();controls=controls.child(row().padding(6.).radius(6.).border(1.,c(EDGE)).hover(c("#182432")).child(label(caption,12.,550.,INK)).on_press(move|s:&mut State|{let v=s.visual.graphics.plots.entry(k.clone()).or_default();*v=if factor==0.{Default::default()}else{v.change(factor,shift)};}));
    }
    controls=controls.child(label(format!("{:.2}× · drag to pan",viewport.zoom),11.,400.,MUTED));
    Ok(shell(title)
        .child(controls)
        .child(legend)
        .child(frame(
            sh,
            height,
            domain,
            range,
            xl,
            yl,
            &format!("plot-{}-{}-{path}", scope.message, scope.block),
            Some((scope, path.to_owned(),revision)),
        ))
        .child(label(
            hovered
                .map(|i| format!("x = {}", fmt(mix(domain, i as f64 / (N - 1) as f64))))
                .unwrap_or("Hover to inspect values".into()),
            11.,
            400.,
            MUTED,
        )))
}
fn heat_color(t: f32) -> Color {
    let colors = [
        c("#0b172b"),
        c("#14568e"),
        c("#24a2b2"),
        c("#a8d779"),
        c("#ffe7a0"),
    ];
    let p = t.clamp(0., 1.) * 4.;
    let i = (p.floor() as usize).min(3);
    colors[i].mix(colors[i + 1], p - i as f32)
}
pub fn render_heatmap(
    vars:&dyn VarRead,
    title: &str,
    xl: &str,
    yl: &str,
    xd: [f64; 2],
    yd: [f64; 2],
    value: &Expr,
    n: usize,
    height: f32,
) -> Result<El, String> {
    let mut values = Vec::with_capacity(n * n);
    for j in 0..n {
        let y=RuntimeValue::Num(mix(yd,1.-(j as f64+0.5)/n as f64));
        for i in 0..n {
            let local=InlineBindings([("x",RuntimeValue::Num(mix(xd,(i as f64+0.5)/n as f64))), ("y",y.clone())]);
            values.push(number(value,&Overlay{parent:vars,local:&local}));
        }
    }
    let (lo, hi) = values
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
            (a.min(v), b.max(v))
        });
    if !lo.is_finite() || !hi.is_finite() {
        return Err("No finite heatmap samples".into());
    }
    let range = if lo < hi {
        [lo, hi]
    } else {
        extent(std::iter::once(lo))?
    };
    let mut sh = Shape::new();
    let (dx, dy) = (W / n as f32, H / n as f32);
    for (i, v) in values.iter().enumerate() {
        let color = v.map(|v| heat_color(frac(v, range))).unwrap_or(c(BG));
        sh = sh.rect(
            [
                (i % n) as f32 * dx,
                (i / n) as f32 * dy,
                (dx + 0.5).min(W - (i % n) as f32 * dx),
                (dy + 0.5).min(H - (i / n) as f32 * dy),
            ],
            color,
        );
    }
    let mut ramp = row().w_full().h(9.).radius(4.);
    for i in 0..64 {
        ramp = ramp.child(col().grow(1.).h_full().fill(heat_color(i as f32 / 63.)));
    }
    Ok(shell(title)
        .child(frame(sh, height, xd, yd, xl, yl, "heatmap", None))
        .child(
            row()
                .gap(10.)
                .items_center()
                .child(label(fmt(range[0]), 11., 400., MUTED))
                .child(col().grow(1.).child(ramp))
                .child(label(fmt(range[1]), 11., 400., MUTED)),
        ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn function_samples_and_gaps() {
        let s: PlotSeries =
            serde_json::from_str(r#"{"name":"f","value":{"op":"div","args":[1,{"var":"x"}]}}"#)
                .unwrap();
        let v = sample(&Vars::new(), [-1., 1.], &[s]).unwrap();
        assert_eq!(v[0].values[0], Some(-1.));
        assert!(v[0].values[60].is_none());
        assert_eq!(v[0].values[120], Some(1.));
    }
}

pub fn render_parametric(vars:&dyn VarRead, title: &str, xl: &str, yl: &str, domain: [f64;2], series: &[crate::dsl::ParametricSeries], height: f32) -> Result<El,String> {
    let mut data=Vec::new();
    for (i,s) in series.iter().enumerate() {
        let ink=match &s.color {Some(h)=>rune::color::hex(h).ok_or("Invalid plot color")?, None=>c(COLORS[i%COLORS.len()])};
        let points=(0..241).map(|j| {
            let local=InlineBindings([("t",RuntimeValue::Num(mix(domain,j as f64/240.)))]);
            let locals=Overlay{parent:vars,local:&local};
            number(&s.x,&locals).zip(number(&s.y,&locals))
        }).collect::<Vec<_>>();
        data.push((s.name.resolve(vars)?,ink,points));
    }
    let xd=extent(data.iter().flat_map(|(_,_,p)|p.iter().flatten().map(|p|p.0)))?;
    let yd=extent(data.iter().flat_map(|(_,_,p)|p.iter().flatten().map(|p|p.1)))?;
    let pt=|(x,y):(f64,f64)| [frac(x,xd)*W,(1.-frac(y,yd))*H];
    let mut sh=grid();
    let mut legend=row().w_full().flex_wrap().gap(12.);
    for (name,ink,p) in data {
        for chunk in p.split(|x|x.is_none()) {
            if chunk.len()>1 { sh=sh.stroke(chunk.iter().flatten().copied().map(pt).collect::<Vec<_>>(),2.,ink); }
        }
        legend=legend.child(row().gap(6.).items_center().child(col().size(9.,9.).radius(4.5).fill(ink)).child(label(name,11.5,500.,MUTED)));
    }
    Ok(shell(title).child(frame(sh,height,xd,yd,xl,yl,"parametric",None)).child(legend))
}

pub fn render_donut(title: &str, values: &[crate::visual_items::ChartItem<f64>]) -> Result<El,String> {
    if values.iter().any(|r| !r.value.is_finite() || r.value<0.) {return Err("Donut requires nonnegative slices".into());}
    let total: f64=values.iter().map(|r|r.value).sum();
    if total<=0. {return Err("Donut requires a positive total".into());}
    let mut triangles=Vec::new();
    let mut inks=Vec::new();
    let mut legend=col().w_full().min_w(0.).gap(10.);
    let mut start=-std::f64::consts::FRAC_PI_2;
    let colors=["#78b6fa","#62d1b3","#f4b76f","#ec8590","#b3c9d9","#aa9dd4","#6984a8","#b0c479"];
    for (i,item) in values.iter().enumerate() {
        let (name,v)=(&item.name,&item.value);
        let ink=item.ink(c(colors[i])); let share=v/total;
        let end=start+std::f64::consts::TAU*share;
        if share>0. {
            let steps=((share*180.).ceil() as usize).max(2);
            let point=|a:f64,r:f64|[100.+(r*a.cos()) as f32,100.+(r*a.sin()) as f32];
            let mut last=(point(start,90.),point(start,63.));
            for j in 1..=steps {
                let a=if j==steps {end} else {start+(end-start)*j as f64/steps as f64};
                let next=(point(a,90.),point(a,63.));
                triangles.extend([last.0,next.0,next.1,last.0,next.1,last.1]);
                inks.extend([ink,ink]);
                last=next;
            }
        }
        start=end;
        legend=legend.child(row().w_full().items_center().gap(8.).child(col().size(9.,9.).radius(4.5).fill(ink)).child(label(name,13.,500.,INK).grow(1.)).child(label(format!("{} · {:.1}%",fmt(*v),share*100.),12.,500.,MUTED)));
    }
    let shape=Shape::new().triangles(triangles,inks);
    let ring=col().size(184.,184.).items_center().justify_center().child(canvas(shape.view_box(200.,200.)).absolute(0.,0.).w_full().h_full()).child(label(fmt(total),24.,650.,INK)).child(label("Total",11.,400.,MUTED));
    Ok(shell(title).child(col().w_full().auto_fit_columns(200.).gap(16.).child(col().w_full().items_center().child(ring)).child(legend)))
}

pub fn render_waterfall(title:&str,items:&[(String,f64)],unit:&str)->Result<El,String>{
    let mut total=0.;let mut segments=Vec::new();
    for (name,delta) in items {let next=total+delta;if !next.is_finite()||next.abs()>1e16{return Err("Waterfall sum exceeds range".into());}segments.push((name.clone(),total,next,*delta));total=next;}
    segments.push(("Total".into(),0.,total,total));
    let yd=extent(segments.iter().flat_map(|(_,a,b,_)|[*a,*b]).chain(std::iter::once(0.)))?;
    let mut shape=Shape::new();let span=W/segments.len() as f32;let bw=span*0.57;
    let yp=|y|H*(1.-frac(y,yd));
    for i in 0..=4 {let t=H*i as f32/4.;shape=shape.line([0.,t],[W,t],0.7,LineCap::Butt,c(EDGE));}
    shape=shape.line([0.,yp(0.)],[W,yp(0.)],1.,LineCap::Butt,c(MUTED));
    for (i,(_,a,b,delta)) in segments.iter().enumerate(){
        let x=span*(i as f32+0.5);let y=yp(*a).min(yp(*b));let h=(yp(*a)-yp(*b)).abs().max(1.);
        let color=if i+1==segments.len(){"#87b6ee"}else if *delta>=0.{"#62d1b3"}else{"#ec8590"};
        shape=shape.rect([x-bw/2.,y,bw,h],c(color));
        if i+2<segments.len(){shape=shape.line([x+bw/2.,yp(*b)],[x+span-bw/2.,yp(*b)],1.,LineCap::Butt,c(MUTED));}
    }
    let mut axis=col().w(50.).h(220.).items_end().justify_between().pr(8.);
    for i in 0..=4 {axis=axis.child(label(fmt(mix(yd,1.-i as f64/4.)),10.5,400.,MUTED));}
    let mut names=row().w_full().gap(2.);
    for (i,(name,_,_,delta)) in segments.iter().enumerate(){names=names.child(col().w(0.).grow(1.).min_w(0.).items_center().gap(3.)
        .child(label(name,11.,500.,MUTED)).child(label(format!("{}{unit}",if i+1<segments.len() && *delta>0.{format!("+{}",fmt(*delta))}else{fmt(*delta)}),11.,600.,INK)));}
    Ok(shell(title).child(row().w_full().items_start().child(axis).child(col().grow(1.).min_w(0.).gap(7.).child(canvas(shape.view_box(W,H)).w_full().h(220.)).child(names))))
}

#[cfg(test)]
#[test]
fn hover_sample_is_invalidated_by_changed_plot_domain() {
    let original=domain_revision([-10.,10.]);
    let sample=crate::visual_items::HoverSample{projection:Some(original),index:30};
    assert_eq!(sample.index_for(Some(original)),Some(30));
    assert_eq!(sample.index_for(Some(domain_revision([-4.,4.]))),None);
}
