//! Bounded spatial authoring pass; compiles into the existing scene AST.
use crate::ui_source::{Record, Source};
use crate::environment::{VarRead,InlineBindings,Overlay};
use std::collections::BTreeMap;
type Result<T> = std::result::Result<T, String>;
const MARGIN: f64 = 12.;
#[derive(Clone, Copy, Debug)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    stride: f64,
    count: usize,
    corner: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
    Center,
}
fn kind(n: &Source) -> Option<&str> {
    n.get("type").and_then(Source::as_str)
}
fn number(v: Option<&Source>, default: f64, min: f64, max: f64, name: &str) -> Result<f64> {
    let n = match v {
        Some(v) => v
            .as_f64()
            .ok_or_else(|| format!("{name} requires a literal number"))?,
        None => default,
    };
    if !(min..=max).contains(&n) {
        return Err(format!("{name} outside {min}–{max}"));
    }
    Ok(n)
}
fn count(m: &Record) -> Result<usize> {
    let n = number(m.get("repeat"), 1., 1., 128., "Layer repeat")?;
    if n.fract() != 0. {
        return Err("Layer repeat requires an integer".into());
    }
    Ok(n as usize)
}
fn pair(v: Option<&Source>) -> Option<[f64; 2]> {
    let Source::Array(a) = v? else { return None };
    if a.len() != 2 {
        return None;
    }
    let p = [a[0].as_f64()?, a[1].as_f64()?];
    p.iter().all(|n| n.is_finite()).then_some(p)
}
fn point(x: Source, y: f64) -> Source {
    Source::Array(vec![x, y.into()])
}
fn op(name: &str, args: Vec<Source>) -> Source {
    Source::record([("op", name.into()), ("args", Source::Array(args))])
}
fn index() -> Source {
    Source::record([("var", "shape_index".into())])
}
fn indexed_x(x: f64, stride: f64, i: Source) -> Source {
    if stride == 0. {
        x.into()
    } else {
        op("add", vec![x.into(), op("mul", vec![stride.into(), i])])
    }
}
fn supported(m: &Record) -> bool {
    !["visible", "translate", "rotation", "scale"]
        .iter()
        .any(|k| m.contains_key(*k))
}
fn corner(m: &Record, w: f64, h: f64) -> f64 {
    let max = w.min(h) / 2.;
    m.get("radius")
        .map_or_else(
            || {
                if m.get("type").and_then(Source::as_str) == Some("block") {
                    10.
                } else {
                    0.
                }
            },
            |v| v.as_f64().unwrap_or(max),
        )
        .clamp(0., max)
}
fn register(anchors: &mut BTreeMap<String, Frame>, m: &Record, f: Frame) -> Result<()> {
    if !supported(m) || m.get("id").and_then(Source::as_str).is_none() {
        return Ok(());
    }
    if ![
        f.x,
        f.y,
        f.x + f.w,
        f.y + f.h,
        f.x + f.stride * (f.count - 1) as f64 + f.w,
    ]
    .iter()
    .all(|n| n.is_finite() && n.abs() <= 10000.)
    {
        return Err("Scene anchor outside graphics coordinate range".into());
    }
    if supported(m) {
        if let Some(id) = m.get("id").and_then(Source::as_str) {
            if anchors.insert(id.into(), f).is_some() {
                return Err(format!("Duplicate scene anchor {id}"));
            }
        }
    }
    Ok(())
}
fn explicit_anchor(node: &Source, anchors: &mut BTreeMap<String, Frame>) -> Result<()> {
    let Some(m) = node.as_object() else {
        return Ok(());
    };
    if m.contains_key("repeat") || !supported(m) {
        return Ok(());
    }
    let f = match kind(node) {
        Some("block" | "rect") => match (pair(m.get("at")), pair(m.get("size"))) {
            (Some([x, y]), Some([w, h])) if w > 0. && h > 0. => Frame {
                x,
                y,
                w,
                h,
                stride: 0.,
                count: 1,
                corner: corner(m, w, h),
            },
            _ => return Ok(()),
        },
        Some("circle") => match (
            pair(m.get("center")),
            m.get("radius").and_then(Source::as_f64),
        ) {
            (Some([x, y]), Some(r)) if r.is_finite() && r > 0. => Frame {
                x: x - r,
                y: y - r,
                w: 2. * r,
                h: 2. * r,
                stride: 0.,
                count: 1,
                corner: r,
            },
            _ => return Ok(()),
        },
        _ => return Ok(()),
    };
    register(anchors, m, f)
}
struct Layer {
    height: f64,
    gap: f64,
    children: Vec<Source>,
}
impl Layer {
    fn parse(node: Source) -> Result<Self> {
        let Source::Object(mut m) = node else {
            return Err("Invalid SceneLayer".into());
        };
        m.remove("type");
        let height = number(m.get("height"), 48., 24., 300., "Layer height")?;
        let gap = number(m.get("gap"), 12., 0., 64., "Layer gap")?;
        m.remove("height");
        m.remove("gap");
        let Some(Source::Array(children)) = m.remove("nodes") else {
            return Err("SceneLayer requires children".into());
        };
        if !m.is_empty() || children.is_empty() {
            return Err(
                "SceneLayer accepts only height, gap and nonempty block/rect children".into(),
            );
        }
        Ok(Self {
            height,
            gap,
            children,
        })
    }
    fn expand(
        self,
        width: f64,
        y: f64,
        anchors: &mut BTreeMap<String, Frame>,
    ) -> Result<Vec<Source>> {
        let total = self.children.iter().try_fold(0usize, |n, child| {
            if !matches!(kind(child), Some("block" | "rect")) {
                return Err("SceneLayer accepts SceneBlock and SceneRect".to_owned());
            }
            Ok(n + count(child.as_object().unwrap())?)
        })?;
        if !(1..=48).contains(&total) {
            return Err("Layer item count outside 1–48".into());
        }
        let slot = (width - 2. * MARGIN - self.gap * (total - 1) as f64) / total as f64;
        if slot < 12. {
            return Err("SceneLayer does not fit canvas; reduce gap or items".into());
        }
        let w = slot.min(300.);
        let stride = slot + self.gap;
        let mut x = MARGIN + (slot - w) / 2.;
        let mut out = Vec::new();
        for child in self.children {
            let Source::Object(mut m) = child else {
                unreachable!()
            };
            if ["at", "size", "translate", "rotation", "scale"]
                .iter()
                .any(|k| m.contains_key(*k))
            {
                return Err("SceneLayer owns its children's position and size".into());
            }
            let n = count(&m)?;
            let f = Frame {
                x,
                y,
                w,
                h: self.height,
                stride: if n > 1 { stride } else { 0. },
                count: n,
                corner: corner(&m, w, self.height),
            };
            register(anchors, &m, f)?;
            m.insert("at".into(), point(indexed_x(x, f.stride, index()), y));
            m.insert("size".into(), point(w.into(), self.height));
            out.push(Source::Object(m));
            x += n as f64 * stride;
        }
        Ok(out)
    }
}
fn anchor_name<'a>(s: &'a str, contains: impl Fn(&str) -> bool) -> Result<(&'a str, Option<Side>)> {
    if contains(s) {
        return Ok((s, None));
    }
    if let Some((id, side)) = s.rsplit_once('.') {
        let side = match side {
            "top" => Side::Top,
            "bottom" => Side::Bottom,
            "left" => Side::Left,
            "right" => Side::Right,
            "center" => Side::Center,
            _ => return Err(format!("Unknown anchor side {side}")),
        };
        if contains(id) {
            return Ok((id, Some(side)));
        }
    }
    Err(format!(
        "Unknown or unsupported scene anchor {s}; use a named static block/rect/circle or layer family in this scope"
    ))
}
fn endpoint<'a>(
    s: &'a str,
    anchors: &BTreeMap<String, Frame>,
) -> Result<(Frame, Option<Side>, &'a str)> {
    let (id, side) = anchor_name(s, |id| anchors.contains_key(id))?;
    Ok((anchors[id], side, id))
}
fn rank_scene(nodes: Vec<Source>) -> Result<Vec<Source>> {
    let mut shapes = Vec::new();
    let mut links = Vec::new();
    let mut ids = BTreeMap::new();
    for node in nodes {
        match kind(&node){
        Some("block"|"rect")=>{
            let id=node.get("id").and_then(Source::as_str).ok_or("DAG blocks require explicit id")?;
            if id.is_empty()||id.len()>80||id.contains('#')||ids.insert(id.to_owned(),shapes.len()).is_some(){return Err("Invalid or duplicate DAG block id".into());}
            shapes.push(Some(node));
        },
        Some("connect")=>links.push(node),
        _=>return Err("DAG layout accepts only SceneBlock, SceneRect and SceneConnect; use explicit layers for other geometry".into()),
    }
    }
    if shapes.len() > 48 || links.len() > 64 {
        return Err("DAG layout family budget exceeded".into());
    }
    let edges = links
        .iter()
        .map(|n| {
            let from = n
                .get("from")
                .and_then(Source::as_str)
                .ok_or("SceneConnect requires literal from anchor")?;
            let to = n
                .get("to")
                .and_then(Source::as_str)
                .ok_or("SceneConnect requires literal to anchor")?;
            let (a, _) = anchor_name(from, |id| ids.contains_key(id))?;
            let (b, _) = anchor_name(to, |id| ids.contains_key(id))?;
            Ok((ids[a], ids[b]))
        })
        .collect::<Result<Vec<_>>>()?;
    let layers = crate::spatial_model::rank_layers(shapes.len(), &edges)?;
    let mut result = links;
    for layer in layers {
        let children = layer
            .into_iter()
            .map(|i| shapes[i].take().expect("unique ranked family"))
            .collect();
        result.push(Source::record([
            ("type", "layer".into()),
            ("nodes", Source::Array(children)),
        ]));
    }
    Ok(result)
}
impl Frame {
    fn center_x(self) -> f64 {
        self.x + self.w / 2. + self.stride * (self.count - 1) as f64 / 2.
    }
    fn center(self, member: usize) -> [f64; 2] {
        [
            self.x + self.stride * member as f64 + self.w / 2.,
            self.y + self.h / 2.,
        ]
    }
    fn member(self, line: usize, lines: usize) -> usize {
        line * self.count / lines
    }
    fn port(self, member: usize, side: Side, slot: usize, slots: usize) -> [f64; 2] {
        let fraction = (slot + 1) as f64 / (slots + 1) as f64;
        let horizontal = self.corner + (self.w - 2. * self.corner) * fraction;
        let vertical = self.corner + (self.h - 2. * self.corner) * fraction;
        let (dx, dy) = match side {
            Side::Top => (horizontal, 0.),
            Side::Bottom => (horizontal, self.h),
            Side::Left => (0., vertical),
            Side::Right => (self.w, vertical),
            Side::Center => (self.w / 2., self.h / 2.),
        };
        [self.x + self.stride * member as f64 + dx, self.y + dy]
    }
}
#[derive(Clone, Debug)]
struct Endpoint {
    id: String,
    frame: Frame,
    side: Side,
}
struct Connection {
    fields: Record,
    ends: [Endpoint; 2],
    points: Vec<[[f64; 2]; 2]>,
}
impl Connection {
    fn parse(node: Source, anchors: &BTreeMap<String, Frame>) -> Result<Self> {
        let Source::Object(mut m) = node else {
            return Err("Invalid SceneConnect".into());
        };
        let from = m
            .remove("from")
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or("SceneConnect requires literal from anchor")?;
        let to = m
            .remove("to")
            .and_then(|v| v.as_str().map(str::to_owned))
            .ok_or("SceneConnect requires literal to anchor")?;
        let (a, sa, aid) = endpoint(&from, anchors)?;
        let (b, sb, bid) = endpoint(&to, anchors)?;
        if aid == bid {
            return Err("SceneConnect requires distinct anchors".into());
        }
        if m.keys().any(|k| {
            !matches!(
                k.as_str(),
                "type" | "tone" | "stroke" | "stroke_width" | "dash" | "arrow_end" | "id"
            )
        }) {
            return Err(
                "SceneConnect accepts from, to, tone/stroke, strokeWidth, dash, arrowEnd and id"
                    .into(),
            );
        }
        let (a_side, b_side) = if a.y + a.h <= b.y {
            (Side::Bottom, Side::Top)
        } else if b.y + b.h <= a.y {
            (Side::Top, Side::Bottom)
        } else if a.center_x() <= b.center_x() {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        let n = a.count.max(b.count);
        Ok(Self {
            fields: m,
            ends: [
                Endpoint {
                    id: aid.into(),
                    frame: a,
                    side: sa.unwrap_or(a_side),
                },
                Endpoint {
                    id: bid.into(),
                    frame: b,
                    side: sb.unwrap_or(b_side),
                },
            ],
            points: vec![[[0.; 2]; 2]; n],
        })
    }
    fn lower(mut self) -> Source {
        let n = self.points.len();
        self.fields.insert("type".into(), "line".into());
        for (end, name) in ["from", "to"].into_iter().enumerate() {
            let coord = |axis| coordinate(self.points.iter().map(|p| p[end][axis]).collect());
            self.fields
                .insert(name.into(), Source::Array(vec![coord(0), coord(1)]));
        }
        if n > 1 {
            self.fields.insert("repeat".into(), (n as f64).into());
        }
        self.fields.entry("arrow_end".into()).or_insert(true.into());
        Source::Object(self.fields)
    }
}
/// A linear sequence needs only an affine expression. Irregular ports use a
/// bounded indexed vector. Source lowering and fitted typed geometry share
/// the same classification; the runtime never reparses authored markup.
enum Coordinate {
    Affine { first: f64, stride: f64 },
    Indexed(Vec<f64>),
}
impl Coordinate {
    fn from_values(values: Vec<f64>) -> Self {
        let first = values[0];
        let stride = values.get(1).map_or(0., |v| v-first);
        if values.iter().enumerate().all(|(i,x)|(x-(first+stride*i as f64)).abs()<1e-9) {
            Self::Affine{first,stride}
        }else{Self::Indexed(values)}
    }
    fn source(self)->Source {
        match self {
            Self::Affine{first,stride}=>indexed_x(first,stride,index()),
            Self::Indexed(values)=>op("at",vec![Source::Array(values.into_iter().map(Source::Float).collect()),index()]),
        }
    }
    fn expression(self)->Result<crate::dsl::Expr> {
        use crate::dsl::{Expr,RuntimeValue,Reference,Call,Op};
        let number=|x|Expr::Lit(RuntimeValue::Num(x));
        let index=||Expr::Ref(Reference{var:"shape_index".into(),dataset_read:Default::default()});
        let op=|op,args|Expr::Call(Call{op,args});
        Ok(match self {
            Self::Affine{first,stride} if stride==0.=>number(first),
            Self::Affine{first,stride}=>op(Op::Add,vec![number(first),op(Op::Mul,vec![number(stride),index()])]),
            Self::Indexed(values)=>op(Op::At,vec![Expr::Lit(RuntimeValue::Vector(crate::number_vector::NumberVector::new(values)?)),index()]),
        })
    }
}
fn coordinate(values: Vec<f64>) -> Source {Coordinate::from_values(values).source()}
#[derive(Clone, Copy)]
struct PortRequest {
    link: usize,
    line: usize,
    end: usize,
    opposite: f64,
}
fn route_sources(links: Vec<Source>, anchors: &BTreeMap<String, Frame>) -> Result<Vec<Connection>> {
    if links.len() > 64 {
        return Err("Connector family budget exceeded".into());
    }
    let connections = links
        .into_iter()
        .map(|n| Connection::parse(n, anchors))
        .collect::<Result<Vec<_>>>()?;
    route_connections(connections, anchors, None)
}
fn route_connections(mut connections: Vec<Connection>, anchors: &BTreeMap<String, Frame>, guide:Option<&dyn Fn(usize,usize,usize)->Option<f64>>) -> Result<Vec<Connection>> {
    if connections.iter().map(|c| c.points.len()).sum::<usize>() > 128 {
        return Err("Expanded connector budget exceeded".into());
    }
    let mut ports: BTreeMap<(String, usize, Side), Vec<PortRequest>> = BTreeMap::new();
    for (link, c) in connections.iter().enumerate() {
        let n = c.points.len();
        for line in 0..n {
            for end in 0..2 {
                let here = &c.ends[end];
                let there = &c.ends[1 - end];
                let member = here.frame.member(line, n);
                let other = there.frame.center(there.frame.member(line, n));
                let opposite = guide.and_then(|guide|guide(link,line,end)).unwrap_or_else(|| if matches!(here.side, Side::Left | Side::Right) { other[1] } else { other[0] });
                ports
                    .entry((here.id.clone(), member, here.side))
                    .or_default()
                    .push(PortRequest {
                        link,
                        line,
                        end,
                        opposite,
                    });
            }
        }
    }
    for ((id, member, side), mut requests) in ports {
        // Ports on the same side follow the opposite endpoint order. This
        // avoids coincident arrowheads and local crossings without routing paths.
        requests.sort_by(|a, b| {
            a.opposite
                .total_cmp(&b.opposite)
                .then(a.link.cmp(&b.link))
                .then(a.line.cmp(&b.line))
                .then(a.end.cmp(&b.end))
        });
        let count = requests.len();
        let frame = anchors[&id];
        for (slot, r) in requests.into_iter().enumerate() {
            connections[r.link].points[r.line][r.end] = frame.port(member, side, slot, count);
        }
    }
    Ok(connections)
}
/// Internal compiler-derived spatial intent, never accepted as a wire field.
#[derive(Clone, Debug)]
pub struct DagPlan {
    layers: Vec<Vec<(String, Frame)>>,
    edges: Vec<[Endpoint; 2]>,
}

/// Vertical DAG links use rank gaps as channels. Long links have bounded
/// exterior tracks; their intervals can share a track only when disjoint.
#[derive(Clone, Copy, Debug)]
struct Detour {
    side: usize,
    lane: usize,
    exit_slot: usize,
    entry_slot: usize,
}
struct RankRouting<'a> {
    ranks: BTreeMap<&'a str, usize>,
    detours: Vec<Vec<Option<Detour>>>,
    margins: [f64; 2],
    gaps: Vec<f64>,
}
impl<'a> RankRouting<'a> {
    fn new(plan: &'a DagPlan, original_width: f64) -> Self {
        let ranks: BTreeMap<_, _> = plan.layers.iter().enumerate().flat_map(|(i, layer)| layer.iter().map(move |(id, _)| (id.as_str(), i))).collect();
        let mut detours = Vec::new();
        let mut requests = Vec::new();
        for (link, ends) in plan.edges.iter().enumerate() {
            let count = ends[0].frame.count.max(ends[1].frame.count);
            detours.push(vec![None; count]);
            let start = ranks[ends[0].id.as_str()];
            let end = ranks[ends[1].id.as_str()];
            if end > start + 1 && ends[0].side == Side::Bottom && ends[1].side == Side::Top {
                for line in 0..count {
                    let midpoint = ends.iter().map(|e| e.frame.center(e.frame.member(line,count))[0]).sum::<f64>() / 2.;
                    requests.push((start,end,link,line,usize::from(midpoint > original_width / 2.)));
                }
            }
        }
        requests.sort_unstable();
        let mut lanes: [Vec<usize>;2] = [Vec::new(),Vec::new()];
        let mut exits = vec![0usize;plan.layers.len().saturating_sub(1)];
        let mut entries = exits.clone();
        for (start,end,link,line,preferred) in requests {
            let candidate = |side:usize| lanes[side].iter().position(|&previous_end| previous_end <= start).unwrap_or(lanes[side].len());
            let side = if candidate(preferred) <= candidate(1-preferred) { preferred } else { 1-preferred };
            let lane = candidate(side);
            if lane == lanes[side].len() { lanes[side].push(end); } else { lanes[side][lane] = end; }
            detours[link][line] = Some(Detour { side, lane, exit_slot:exits[start], entry_slot:entries[end-1] });
            exits[start] += 1;
            entries[end-1] += 1;
        }
        let margins=lanes.each_ref().map(|lanes| if lanes.is_empty(){MARGIN}else{24.+8.*lanes.len() as f64});
        let gaps=exits.into_iter().zip(entries).map(|(a,b)|40_f64.max(20.+5.*(a+b) as f64)).collect();
        Self{ranks,detours,margins,gaps}
    }
    fn lane_x(route:Detour,width:f64)->f64{let offset=12.+8.*route.lane as f64;if route.side==0{offset}else{width-offset}}
    fn guide(&self,link:usize,line:usize,width:f64)->Option<f64>{self.detours[link][line].map(|route|Self::lane_x(route,width))}
    fn paths(&self,link:usize,connection:&Connection,bounds:&[[f64;2]],width:f64)->Vec<Vec<[f64;2]>> {
        let start=self.ranks[connection.ends[0].id.as_str()];
        let end=self.ranks[connection.ends[1].id.as_str()];
        connection.points.iter().enumerate().map(|(i,&[a,b])|{
            if connection.ends[0].side != Side::Bottom || connection.ends[1].side != Side::Top {
                // Explicit cardinal/center anchors remain author-controlled.
                return vec![a,b];
            }
            if let Some(route)=self.detours[link][i] {
                let x=Self::lane_x(route,width);
                let exit=bounds[start][1]+10.+5.*route.exit_slot as f64;
                let entry=bounds[end][0]-10.-5.*route.entry_slot as f64;
                vec![a,[a[0],exit],[x,exit],[x,entry],[b[0],entry],b]
            }else{
                // Leave the entire source rank before moving sideways, and
                // enter the destination rank vertically. Unequal block heights
                // cannot put an ordinary vertical connector through a sibling.
                vec![a,[a[0],bounds[start][1]+8.],[b[0],bounds[end][0]-8.],b]
            }
        }).collect()
    }
}

impl DagPlan {
    pub fn fit(
        &self,
        spec: &crate::graphics_model::GraphicsSpec,
        vars: &dyn VarRead,
        available: f32,
        measure: &dyn Fn(&crate::graphics_model::SceneLabel, &str, Option<f32>) -> (f32, f32),
    ) -> Result<crate::graphics_model::GraphicsSpec> {
        use crate::dsl::{Expr, RuntimeValue};
        use crate::graphics_model::{Geometry, SceneNode};
        if !available.is_finite() { return Err("Invalid DAG viewport width".into()); }
        let mut label_indices = BTreeMap::new();
        let shape_indices: BTreeMap<_, _> = spec.nodes.iter().filter_map(|node| match node { SceneNode::Shape(p) => Some((p.id.as_str(), p)), _ => None }).collect();
        for (i, pair) in spec.nodes.windows(2).enumerate() {
            if let [SceneNode::Shape(p), SceneNode::Label(_)] = pair {
                label_indices.insert(p.id.as_str(), i + 1);
            }
        }
        let routing=RankRouting::new(self,f64::from(spec.width));
        let margins=routing.margins[0]+routing.margins[1];
        let mut prepared = Vec::new();
        let mut natural_width = 64_f64;
        let mut minimum_width = 64_f64;
        for layer in &self.layers {
            let count = layer.iter().map(|(_, f)| f.count).sum::<usize>();
            // Dense ranks keep at least their old slot width when that was
            // already smaller than the minimum readable tile preference.
            let min_track = 64_f64.min(layer[0].1.w);
            let base = margins + 12. * (count - 1) as f64;
            let mut natural = base;
            let mut families = Vec::new();
            for (id, frame) in layer {
                let mut texts = Vec::new();
                let mut preferred = min_track.max(88_f64.min(frame.w));
                let label = label_indices.get(id.as_str()).map(|&i| {
                    let SceneNode::Label(label) = &spec.nodes[i] else { unreachable!() };
                    label
                });
                if let Some(label) = label {
                    for i in 0..frame.count {
                        let local=InlineBindings([("shape_index",RuntimeValue::Num(i as f64))]);
                        let env=Overlay{parent:vars,local:&local};
                        let text=label.resolved_text(if label.repeat.is_some(){&env}else{vars})?;
                        let (mw, mh) = measure(label, &text, None);
                        if !mw.is_finite() || !mh.is_finite() || mw < 0. || mh < 0. {
                            return Err("Invalid intrinsic DAG text measurement".into());
                        }
                        preferred = preferred.max(f64::from(mw.ceil()) + 2. * f64::from(label.inset) + 2.);
                        texts.push(text);
                    }
                }
                preferred = preferred.min(300.);
                natural += frame.count as f64 * preferred;
                families.push((id, frame, label, texts, preferred));
            }
            natural_width = natural_width.max(natural);
            minimum_width = minimum_width.max(base + count as f64 * min_track);
            prepared.push((count, min_track, base, natural, families));
        }
        // Fit to content when sparse, but preserve a minimum track width in
        // dense ranks; the native viewport scrolls when minimum width overflows.
        if minimum_width>1024. {return Err("DAG routing and minimum node widths exceed canvas bounds".into());}
        let width = natural_width.min(f64::from(available)).max(minimum_width).min(f64::from(spec.width).max(minimum_width));
        let mut y = MARGIN;
        let mut frames = BTreeMap::new();
        let mut bounds=Vec::new();
        for (rank,(count, min_track, base, natural, families)) in prepared.into_iter().enumerate() {
            let minimum = base + count as f64 * min_track;
            let fraction = if natural > minimum { ((width - minimum) / (natural - minimum)).clamp(0., 1.) } else { 0. };
            let mut sizes = Vec::new();
            let mut rank_height = 48_f64;
            for (_, _, label, texts, preferred) in &families {
                let mut height=48_f64;
                let w = min_track + (preferred - min_track) * fraction;
                if let Some(label) = label {
                    let inset = f64::from(label.inset).min(w / 4.);
                    let inner = (w - 2. * inset).max(1.) as f32;
                    for text in texts {
                        let (mw, mh) = measure(label, text, Some(inner));
                        if !mw.is_finite() || !mh.is_finite() || mw < 0. || mh < 0. || mw > inner + 1. {
                            return Err("A DAG label cannot fit the available width".into());
                        }
                        height = height.max(f64::from(mh.ceil()) + 2. * inset + 2.);
                    }
                }
                sizes.push((w,height));
                rank_height=rank_height.max(height);
            }
            let extent = families.iter().zip(&sizes).map(|((_, frame, _, _, _), (w,_))| frame.count as f64 * w).sum::<f64>() + 12. * (count - 1) as f64;
            let mut x = routing.margins[0]+(width-margins-extent)/2.;
            for ((id, frame, _, _, _), (w,height)) in families.into_iter().zip(sizes) {
                let stride = w + 12.;
                let mut corner = 0_f64;
                if let Geometry::RoundedRect { radius, .. } = &shape_indices[id.as_str()].geometry {
                    for i in 0..frame.count {
                        let local=InlineBindings([("shape_index",RuntimeValue::Num(i as f64))]);
                        let env=Overlay{parent:vars,local:&local};
                        let r = radius.eval(if shape_indices[id.as_str()].repeat.is_some(){&env}else{vars})?.num().filter(|r| r.is_finite() && *r >= 0. && *r <= 10000.).ok_or("Invalid DAG corner radius")?;
                        corner = corner.max(r.min(w / 2.).min(height / 2.));
                    }
                }
                frames.insert(id.clone(), Frame { x, y:y+(rank_height-height)/2., w, h: height, stride: if frame.count > 1 { stride } else { 0. }, count: frame.count, corner });
                x += frame.count as f64 * stride;
            }
            bounds.push([y,y+rank_height]);
            y += rank_height + routing.gaps.get(rank).copied().unwrap_or(0.);
        }
        let height = (y + MARGIN).max(64.);
        if height > 600. { return Err("Content-aware DAG exceeds canvas height; shorten labels or use explicit dimensions".into()); }
        let mut result = spec.clone();
        result.width = width as f32; result.height = height as f32;
        let connections = self.edges.iter().map(|ends| {
            let ends = ends.clone().map(|mut e| { e.frame = frames[&e.id]; e });
            let count = ends[0].frame.count.max(ends[1].frame.count);
            Connection { fields: Record::new(), ends, points: vec![[[0.; 2]; 2]; count] }
        }).collect();
        let connections = route_connections(connections, &frames,Some(&|link,line,_|routing.guide(link,line,width)))?;
        for (i, connection) in connections.into_iter().enumerate() {
            let SceneNode::Shape(p) = &mut result.nodes[i] else { return Err("Invalid DAG connector projection".into()); };
            let paths=routing.paths(i,&connection,&bounds,width);
            let points = (0..paths[0].len()).map(|end| {
                let coord = |axis: usize| Coordinate::from_values(paths.iter().map(|p| p[end][axis]).collect()).expression();
                Ok([coord(0)?, coord(1)?])
            }).collect::<Result<Vec<_>>>()?;
            p.geometry = Geometry::Polyline { points };
        }
        for node in &mut result.nodes {
            if let SceneNode::Shape(p) = node {
                let Some(f) = frames.get(&p.id) else { continue; };
                let at = [Coordinate::Affine{first:f.x,stride:f.stride}.expression()?, Expr::Lit(RuntimeValue::Num(f.y))];
                let size = [Expr::Lit(RuntimeValue::Num(f.w)), Expr::Lit(RuntimeValue::Num(f.h))];
                match &mut p.geometry {
                    Geometry::Rect { at: a, size: s } | Geometry::RoundedRect { at: a, size: s, .. } => { *a = at; *s = size; }
                    _ => return Err("Invalid DAG block projection".into()),
                }
            }
        }
        for (id, i) in label_indices {
            let Some(f) = frames.get(id) else { continue; };
            let SceneNode::Label(label) = &mut result.nodes[i] else { unreachable!() };
            label.at = [Coordinate::Affine{first:f.x,stride:f.stride}.expression()?, Expr::Lit(RuntimeValue::Num(f.y))];
            label.size = [Expr::Lit(RuntimeValue::Num(f.w)), Expr::Lit(RuntimeValue::Num(f.h))];
        }
        Ok(result)
    }
}

pub fn compose(container: &mut Record, root: bool) -> Result<Option<DagPlan>> {
    let dag = match container.remove("layout") {
        None => false,
        Some(v) if root && v.as_str() == Some("dag") => true,
        Some(_) => {
            return Err(
                "Graphics layout must be dag; layout is only available on the root canvas".into(),
            );
        }
    };
    let intrinsic = dag && !["width", "height", "timeline", "simulation", "shapes", "labels", "groups"].iter().any(|k| container.contains_key(*k));
    let Some(value) = container.remove("nodes") else {
        if dag {
            return Err("DAG layout requires nodes".into());
        }
        return Ok(None);
    };
    let Source::Array(nodes) = value else {
        return Err("Scene nodes must be an array".into());
    };
    let nodes = if dag { rank_scene(nodes)? } else { nodes };
    if !nodes
        .iter()
        .any(|n| matches!(kind(n), Some("layer" | "connect")))
    {
        container.insert("nodes".into(), Source::Array(nodes));
        return Ok(None);
    }
    let mut anchors = BTreeMap::new();
    let mut layers = Vec::new();
    let mut authored = Vec::new();
    let mut links = Vec::new();
    for node in nodes {
        match kind(&node) {
            Some("layer") => {
                authored.push(None);
                layers.push(Layer::parse(node)?);
            }
            Some("connect") => links.push(node),
            _ => {
                explicit_anchor(&node, &mut anchors)?;
                authored.push(Some(node));
            }
        }
    }
    let (width, mut y, gap) = if layers.is_empty() {
        (0., 0., 0.)
    } else {
        if !root {
            return Err("SceneLayer requires the root Graphics canvas".into());
        }
        let sum: f64 = layers.iter().map(|l| l.height).sum();
        let intervals = layers.len() - 1;
        let default_height = (sum + 2. * MARGIN + 40. * intervals as f64).clamp(64., 600.);
        let w = number(container.get("width"), 620., 64., 1024., "Scene width")?;
        let h = number(
            container.get("height"),
            default_height,
            64.,
            600.,
            "Scene height",
        )?;
        container.entry("width".into()).or_insert(w.into());
        container.entry("height".into()).or_insert(h.into());
        let spare = h - 2. * MARGIN - sum;
        if spare < 24. * intervals as f64 {
            return Err(
                "Scene layers do not fit canvas height; increase height or reduce layer heights"
                    .into(),
            );
        }
        let gap = if intervals == 0 {
            0.
        } else {
            (spare / intervals as f64).min(56.)
        };
        (w, (h - sum - gap * intervals as f64) / 2., gap)
    };
    let ranked = if intrinsic { layers.iter().map(|l| l.children.iter().map(|child| child.get("id").and_then(Source::as_str).expect("ranked family id").to_owned()).collect::<Vec<_>>()).collect::<Vec<_>>() } else { Vec::new() };
    let mut layers = layers.into_iter();
    let mut shapes = Vec::new();
    for node in authored {
        if let Some(n) = node {
            shapes.push(n);
        } else {
            let l = layers.next().unwrap();
            let h = l.height;
            shapes.extend(l.expand(width, y, &mut anchors)?);
            y += h + gap;
        }
    }
    // Connectors are always an underlay in their scope; other nodes keep authored order.
    let connections = route_sources(links, &anchors)?;
    let plan = (intrinsic && ranked.iter().flatten().all(|id| anchors.contains_key(id))).then(|| DagPlan { layers: ranked.into_iter().map(|layer| layer.into_iter().map(|id| { let frame = anchors[&id]; (id, frame) }).collect()).collect(), edges: connections.iter().map(|c| c.ends.clone()).collect() });
    let mut result: Vec<_> = connections.into_iter().map(Connection::lower).collect();
    result.extend(shapes);
    container.insert("nodes".into(), Source::Array(result));
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dsl::{Node, RuntimeValue, Vars, parse},
        graphics_model::{Geometry, GraphicsSpec},
    };
    fn graphics(n: Node) -> GraphicsSpec {
        match n {
            Node::Graphics { spec } => spec,
            Node::Document { mut children, .. } if children.len() == 1 => {
                graphics(children.remove(0))
            }
            _ => panic!("Expected one graphics scene"),
        }
    }
    fn eval_point(p: &[crate::dsl::Expr; 2], i: usize) -> [f64; 2] {
        let vars = Vars::from([("shape_index".into(), RuntimeValue::Num(i as f64))]);
        [
            p[0].eval(&vars).unwrap().num().unwrap(),
            p[1].eval(&vars).unwrap().num().unwrap(),
        ]
    }
    fn rect(g: &Geometry, i: usize) -> ([f64; 2], [f64; 2]) {
        match g {
            Geometry::Rect { at, size } | Geometry::RoundedRect { at, size, .. } => {
                (eval_point(at, i), eval_point(size, i))
            }
            _ => panic!("Expected block"),
        }
    }
    fn near(a: [f64; 2], b: [f64; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 1e-8 && (a[1] - b[1]).abs() < 1e-8,
            "{a:?} != {b:?}"
        );
    }
    #[test]
    fn layered_families_land_on_exact_edges() {
        let spec = graphics(
            parse(include_str!(
                "../../../tests/fixtures/v65_layout/05_merge_tree.jsx"
            ))
            .unwrap(),
        );
        let shapes = spec.all_shapes().collect::<Vec<_>>();
        assert_eq!(shapes.len(), 7);
        assert_eq!(
            shapes
                .iter()
                .map(|p| p.repeat.as_ref().map_or(1, |r| r.limit))
                .sum::<usize>(),
            29
        );
        for (edge, a, b, count) in [(0, 3, 4, 8), (1, 4, 5, 4), (2, 5, 6, 2)] {
            let Geometry::Polyline { points } = &shapes[edge].geometry else {
                panic!()
            };
            assert_eq!(points.len(), 2);
            for i in 0..count {
                let (at, sz) = rect(&shapes[a].geometry, i);
                let (bt, bz) = rect(&shapes[b].geometry, i / 2);
                near(
                    eval_point(&points[0], i),
                    [at[0] + sz[0] / 2., at[1] + sz[1]],
                );
                let corner = if b == 4 { 8. } else { 10. };
                near(
                    eval_point(&points[1], i),
                    [
                        bt[0] + corner + (bz[0] - 2. * corner) * (i % 2 + 1) as f64 / 3.,
                        bt[1],
                    ],
                );
            }
        }
        assert_eq!(
            spec.all_labels()
                .map(|p| p.repeat.as_ref().map_or(1, |r| r.limit))
                .sum::<usize>(),
            11
        );
    }
    #[test]
    fn independent_frontends_share_spatial_ast() {
        let jsx = r#"<Graphics width={360} height={180}><SceneConnect from="a" to="b" tone="info"/><SceneLayer><SceneBlock id="a" repeat={3}>A</SceneBlock></SceneLayer><SceneLayer><SceneBlock id="b">B</SceneBlock></SceneLayer></Graphics>"#;
        let json = r#"{"type":"graphics","spec":{"width":360,"height":180,"nodes":[{"type":"connect","from":"a","to":"b","tone":"info"},{"type":"layer","nodes":[{"type":"block","id":"a","repeat":3,"text":"A"}]},{"type":"layer","nodes":[{"type":"block","id":"b","text":"B"}]}]}}"#;
        assert_eq!(
            format!("{:?}", parse(jsx).unwrap()),
            format!("{:?}", parse(json).unwrap())
        );
        let spec=graphics(parse(r#"<Graphics width={360} height={180}><SceneBlock id="a" at={[10,20]} size={[100,40]}>A</SceneBlock><SceneCircle id="b" center={[240,40]} radius={10}/><SceneConnect from="a.right" to="b.left"/></Graphics>"#).unwrap());
        let p = spec.all_shapes().next().unwrap();
        let Geometry::Polyline { points } = &p.geometry else {
            panic!()
        };
        near(eval_point(&points[0], 0), [110., 40.]);
        near(eval_point(&points[1], 0), [230., 40.]);
        assert!(p.arrow_end);
    }
    #[test]
    fn multiple_connectors_share_ordered_distinct_ports() {
        let spec=graphics(parse(r#"<Graphics layout="dag"><SceneBlock id="a">A</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneBlock id="target">Target</SceneBlock><SceneConnect from="b" to="target"/><SceneConnect from="a" to="target"/></Graphics>"#).unwrap());
        let shapes = spec.all_shapes().collect::<Vec<_>>();
        let (at, size) = rect(&shapes[4].geometry, 0);
        let port = |i: usize| match &shapes[i].geometry {
            Geometry::Polyline { points } => eval_point(&points[1], 0),
            _ => panic!(),
        };
        // B is declared as the first edge, but the left-hand source A has the left port.
        near(port(1), [at[0] + 10. + (size[0] - 20.) / 3., at[1]]);
        near(port(0), [at[0] + 10. + 2. * (size[0] - 20.) / 3., at[1]]);
    }
    #[test]
    fn malformed_layout_fails_closed() {
        for bad in [
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a">A</SceneBlock></SceneLayer><SceneConnect from="a" to="missing"/></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a" at={[0,0]}>A</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer height={160}><SceneBlock>A</SceneBlock></SceneLayer><SceneLayer><SceneBlock>B</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a" repeat={48}>A</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a">A</SceneBlock><SceneBlock id="a">B</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneGroup><SceneLayer><SceneBlock>A</SceneBlock></SceneLayer></SceneGroup></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a" visible={false}>A</SceneBlock></SceneLayer><SceneLayer><SceneBlock id="b">B</SceneBlock></SceneLayer><SceneConnect from="a" to="b"/></Graphics>"#,
            r#"<Graphics width={360} height={180}><SceneLayer><SceneBlock id="a">A</SceneBlock></SceneLayer><SceneLayer><SceneBlock id="b">B</SceneBlock></SceneLayer><SceneConnect from="a" to="b" repeat={4}/></Graphics>"#,
        ] {
            assert!(parse(bad).is_err(), "Accepted {bad}");
        }
    }
    #[test]
    fn dag_auto_ranks_and_defaults_share_frontends() {
        let jsx = r#"<Graphics layout="dag"><SceneBlock id="c">C</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneBlock id="a">A</SceneBlock><SceneConnect from="a" to="b"/><SceneConnect from="b" to="c"/></Graphics>"#;
        let json = r#"{"type":"graphics","spec":{"layout":"dag","nodes":[{"type":"block","id":"c","text":"C"},{"type":"block","id":"b","text":"B"},{"type":"block","id":"a","text":"A"},{"type":"connect","from":"a","to":"b"},{"type":"connect","from":"b","to":"c"}]}}"#;
        assert_eq!(
            format!("{:?}", parse(jsx).unwrap()),
            format!("{:?}", parse(json).unwrap())
        );
        let spec = graphics(parse(jsx).unwrap());
        assert_eq!((spec.width, spec.height), (620., 248.));
        let shape = spec.all_shapes().collect::<Vec<_>>();
        assert_eq!(
            shape[2..].iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let ys = shape[2..]
            .iter()
            .map(|s| rect(&s.geometry, 0).0[1])
            .collect::<Vec<_>>();
        assert!(ys[0] < ys[1] && ys[1] < ys[2]);
        for bad in [
            r#"<Graphics layout="dag"><SceneBlock id="a">A</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneConnect from="a" to="b"/><SceneConnect from="b" to="a"/></Graphics>"#,
            r#"<Graphics layout="dag"><SceneBlock id="a">A</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneConnect from="a" to="b"/><SceneConnect from="a" to="b"/></Graphics>"#,
            r#"<Graphics layout="dag"><SceneBlock>A</SceneBlock></Graphics>"#,
            r#"<Graphics layout="dag"><SceneLayer><SceneBlock>A</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics layout="dag"><SceneBlock id="a" at={[1,1]}>A</SceneBlock></Graphics>"#,
            r#"<Graphics layout="dag"><SceneBlock id="a">A</SceneBlock><SceneConnect from="a" to="unknown"/></Graphics>"#,
        ] {
            assert!(parse(bad).is_err(), "Accepted {bad}");
        }
        for fixture in [
            include_str!("../../../tests/fixtures/v65_layout/19_auto_merge.jsx"),
            include_str!("../../../tests/fixtures/v65_layout/20_auto_fork.jsx"),
            include_str!("../../../tests/fixtures/v65_layout/21_auto_derivative.jsx"),
        ] {
            parse(fixture).unwrap();
        }
    }
    #[test]
    fn intrinsic_dag_packs_content_and_reprojects_ports() {
        use crate::graphics_model::SceneLabel;
        let source = r#"state detailed=true;<Graphics layout="dag"><SceneBlock id="a" repeat={2}>{detailed ? 'Long description of the input that wraps at a narrow width' : 'A'}</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneBlock id="out">Result</SceneBlock><SceneConnect from="a" to="out"/><SceneConnect from="b" to="out"/></Graphics>"#;
        let spec = graphics(parse(source).unwrap());
        let plan = spec.dag.as_ref().unwrap();
        let mut vars = Vars::from([("detailed".into(), RuntimeValue::Bool(true))]);
        let measure = |_: &SceneLabel, text: &str, width: Option<f32>| {
            let natural = text.chars().count() as f32 * 8.;
            width.map_or((natural,20.), |w| (natural.min(w), (natural/w).ceil().max(1.)*20.))
        };
        let wide = plan.fit(&spec, &vars, 620., &measure).unwrap();
        let narrow = plan.fit(&spec, &vars, 270., &measure).unwrap();
        assert!(narrow.width < wide.width && narrow.height > wide.height);
        for fitted in [&wide, &narrow] {
            let shapes = fitted.all_shapes().collect::<Vec<_>>();
            let (a, asize) = rect(&shapes[2].geometry, 0);
            let (a2, _) = rect(&shapes[2].geometry, 1);
            let (b, bsize) = rect(&shapes[3].geometry, 0);
            let (out, osize) = rect(&shapes[4].geometry, 0);
            assert!(asize[0] > bsize[0] && asize[1] > 48. && asize[1] > bsize[1]);
            assert!(a[0] + asize[0] < a2[0] && a2[0] + asize[0] < b[0]);
            assert!(out[1] >= a[1] + asize[1] + 39.9 && osize[1] == 48.);
            let Geometry::Polyline { points } = &shapes[0].geometry else { panic!() };
            near(eval_point(&points[0],0), [a[0]+asize[0]/2.,a[1]+asize[1]]);
            near(eval_point(&points[0],1), [a2[0]+asize[0]/2.,a2[1]+asize[1]]);
            assert_eq!(eval_point(points.last().unwrap(),0)[1],out[1]);
            assert_eq!(eval_point(points.last().unwrap(),1)[1],out[1]);
            assert!(eval_point(points.last().unwrap(),0)[0] < eval_point(points.last().unwrap(),1)[0]);
            let label = fitted.all_labels().next().unwrap();
            near(eval_point(&label.at,1),a2);
            near(eval_point(&label.size,1),asize);
        }
        vars.insert("detailed".into(),RuntimeValue::Bool(false));
        let compact=plan.fit(&spec,&vars,620.,&measure).unwrap();
        assert!(compact.width<wide.width&&compact.height<wide.height);
        assert_eq!(compact.height,160.);
        let oversized=|_:&SceneLabel,_:&str,width:Option<f32>|(width.unwrap_or(200.),650.);
        assert!(plan.fit(&spec,&vars,620.,&oversized).is_err());
    }
    #[test]
    fn intrinsic_dag_routes_long_edges_outside_intermediate_nodes() {
        use crate::graphics_model::SceneLabel;
        let spec=graphics(parse(r#"<Graphics layout="dag"><SceneBlock id="a" repeat={2}>A{shape_index}</SceneBlock><SceneBlock id="middle">Intermediate node</SceneBlock><SceneBlock id="out">Output</SceneBlock><SceneConnect from="a" to="middle"/><SceneConnect from="middle" to="out"/><SceneConnect from="a" to="out" tone="warning"/></Graphics>"#).unwrap());
        let plan=spec.dag.as_ref().unwrap();
        let routing=RankRouting::new(plan,f64::from(spec.width));
        assert_eq!(routing.detours[2].iter().flatten().count(),2);
        let measure=|_:&SceneLabel,text:&str,width:Option<f32>|{
            let n=text.chars().count() as f32 *8.;(width.map_or(n,|w|n.min(w)),20.)
        };
        for available in [440.,220.] {
            let fitted=plan.fit(&spec,&Vars::new(),available,&measure).unwrap();
            let shapes=fitted.all_shapes().collect::<Vec<_>>();
            let (middle,ms)=rect(&shapes[4].geometry,0);
            let (out,_)=rect(&shapes[5].geometry,0);
            let Geometry::Polyline{points}=&shapes[2].geometry else{panic!()};
            assert_eq!(points.len(),6);
            let paths=(0..2).map(|i|points.iter().map(|p|eval_point(p,i)).collect::<Vec<_>>()).collect::<Vec<_>>();
            assert_ne!(paths[0][2][0],paths[1][2][0]);
            for (i,path) in paths.iter().enumerate() {
                let (a,sz)=rect(&shapes[3].geometry,i);
                assert_eq!(path[0][1],a[1]+sz[1]);
                assert!(path[1][1]>a[1]+sz[1]&&path[1][1]<middle[1]);
                assert_eq!(path[1][1],path[2][1]);
                let lane=path[2][0];
                assert!(lane<middle[0]||lane>middle[0]+ms[0]);
                let Geometry::Polyline{points:direct}=&shapes[0].geometry else{panic!()};
                let direct_port=eval_point(&direct[0],i)[0];
                if lane<middle[0]{assert!(path[0][0]<direct_port);}else{assert!(path[0][0]>direct_port);}
                assert_eq!(path[3][0],lane);
                assert!(path[3][1]>middle[1]+ms[1]&&path[3][1]<out[1]);
                assert_eq!(path[3][1],path[4][1]);
                assert_eq!(path[4][0],path[5][0]);
                assert_eq!(path[5][1],out[1]);
                assert!(path.iter().all(|p|p[0]>=0.&&p[0]<=f64::from(fitted.width)+0.01&&p[1]>=0.&&p[1]<=f64::from(fitted.height)+0.01));
            }
        }
        let explicit=graphics(parse(r#"<Graphics layout="dag"><SceneBlock id="a">A</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneConnect from="a.right" to="b.left"/></Graphics>"#).unwrap());
        let f=explicit.dag.as_ref().unwrap().fit(&explicit,&Vars::new(),400.,&measure).unwrap();
        assert!(matches!(&f.all_shapes().next().unwrap().geometry,Geometry::Polyline{points} if points.len()==2));
    }
    #[test]
    fn intrinsic_dag_is_compiler_derived_and_preserves_fixed_geometry() {
        for source in [
            r#"<Graphics layout="dag" width={300} height={180}><SceneBlock id="a">A</SceneBlock><SceneBlock id="b">B</SceneBlock><SceneConnect from="a" to="b"/></Graphics>"#,
            r#"<Graphics width={300} height={180}><SceneLayer><SceneBlock>A</SceneBlock></SceneLayer><SceneLayer><SceneBlock>B</SceneBlock></SceneLayer></Graphics>"#,
            r#"<Graphics layout="dag"><SceneBlock id="a" tex="x"/></Graphics>"#,
        ] { assert!(graphics(parse(source).unwrap()).dag.is_none(),"{source}"); }
        assert!(parse(r#"{"type":"graphics","spec":{"width":300,"height":180,"dag":{},"nodes":[{"type":"block","at":[0,0],"size":[80,40],"text":"X"}]}}"#).is_err());
        parse(include_str!("../../../tests/fixtures/v71_dag/pipeline.jsx")).unwrap();
    }
    #[test]
    fn new_spatial_fixtures_compile() {
        for f in [
            include_str!("../../../tests/fixtures/v65_layout/01_derivative.jsx"),
            include_str!("../../../tests/fixtures/v65_layout/05_merge_tree.jsx"),
            include_str!("../../../tests/fixtures/v65_layout/18_new_pipeline.jsx"),
        ] {
            parse(f).unwrap();
        }
    }
}
