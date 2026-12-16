//! Exact evaluated contours and bounded native Rune area reuse.
use super::{circle_samples,corner_samples,lerp,num,point,Point};
use crate::{environment::VarRead,graphics_model::{Geometry,Segment,SceneTransform}};
use std::{borrow::Cow,collections::HashMap,hash::{DefaultHasher,Hash,Hasher},sync::Arc,mem::size_of};

#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub(super) struct Scalar(u32);
impl Scalar {fn value(self)->f32{f32::from_bits(self.0)}}
impl From<f32> for Scalar {fn from(v:f32)->Self{Self(v.to_bits())}}
type P=[Scalar;2];
fn p(v:Point)->P{v.map(Scalar::from)}
fn xy(v:P)->Point{v.map(Scalar::value)}
#[derive(Clone,Debug,PartialEq,Eq,Hash)]
pub(super) enum Curve {Line(P),Quad(P,P),Cubic(P,P,P)}
#[derive(Clone,Debug,PartialEq,Eq,Hash)]
pub(super) enum Recipe {
    Circle(P,Scalar),Rect(P,P),RoundedRect(P,P,Scalar),
    Lines(Vec<P>,bool),Path(P,Vec<Curve>,bool),
}
impl Recipe {
    pub(super) fn resolve(g:&Geometry,v:&dyn VarRead)->Result<Self,String>{
        let point=|e|point(e,v).map(p);
        let scalar=|e|num(e,v).map(Scalar::from);
        Ok(match g {
            Geometry::Circle{center,radius}=>{let a=point(center)?;let r=scalar(radius)?;if r.value()<=0.||r.value()>1000.{return Err("Invalid radius".into());}Self::Circle(a,r)},
            Geometry::Rect{at,size}=>{let a=point(at)?;let s=point(size)?;let [w,h]=xy(s);if w<=0.||h<=0.{return Err("Invalid rectangle size".into());}Self::Rect(a,s)},
            Geometry::RoundedRect{at,size,radius}=>{let a=point(at)?;let s=point(size)?;let r=scalar(radius)?;let [w,h]=xy(s);if w<=0.||h<=0.||r.value()<0.{return Err("Invalid rounded rectangle".into());}Self::RoundedRect(a,s,r)},
            Geometry::Polyline{points}|Geometry::Polygon{points}=>Self::Lines(points.iter().map(point).collect::<Result<_,_>>()?,matches!(g,Geometry::Polygon{..})),
            Geometry::Path{start,segments,closed}=>{let a=point(start)?;let segments=segments.iter().map(|s|Ok(match s{Segment::Line{to}=>Curve::Line(point(to)?),Segment::Quad{control,to}=>Curve::Quad(point(control)?,point(to)?),Segment::Cubic{control1,control2,to}=>Curve::Cubic(point(control1)?,point(control2)?,point(to)?)})).collect::<Result<_,String>>()?;Self::Path(a,segments,*closed)}
        })
    }
    pub(super) fn contour(&self)->(Vec<Point>,bool){
        let rect=|[x,y]:Point,[w,h]:Point|vec![[x,y],[x+w,y],[x+w,y+h],[x,y+h]];
        match self {
            Self::Circle(a,r)=>{let a=xy(*a);let r=r.value();(circle_samples().iter().map(|t|[a[0]+r*t[0],a[1]+r*t[1]]).collect(),true)},
            Self::Rect(a,s)=>(rect(xy(*a),xy(*s)),true),
            Self::RoundedRect(a,s,r)=>{let [x,y]=xy(*a);let [w,h]=xy(*s);let r=r.value().min(w/2.).min(h/2.);if r==0.{(rect([x,y],[w,h]),true)}else{let centers=[[x+w-r,y+r],[x+w-r,y+h-r],[x+r,y+h-r],[x+r,y+r]];(corner_samples().iter().enumerate().map(|(i,t)|[centers[i/9][0]+r*t[0],centers[i/9][1]+r*t[1]]).collect(),true)}},
            Self::Lines(points,closed)=>(points.iter().copied().map(xy).collect(),*closed),
            Self::Path(start,segments,closed)=>{let mut a=xy(*start);let mut points=Vec::with_capacity(1+segments.iter().map(|s|match s{Curve::Line(..)=>1,Curve::Quad(..)=>16,Curve::Cubic(..)=>24}).sum::<usize>());points.push(a);for segment in segments{match *segment{
                Curve::Line(b)=>{a=xy(b);points.push(a);},
                Curve::Quad(b,d)=>{let b=xy(b);let d=xy(d);for i in 1..=16{let t=i as f32/16.;points.push(lerp(lerp(a,b,t),lerp(b,d,t),t));}a=d;},
                Curve::Cubic(b,c,d)=>{let b=xy(b);let c=xy(c);let d=xy(d);for i in 1..=24{let t=i as f32/24.;points.push(lerp(lerp(lerp(a,b,t),lerp(b,c,t),t),lerp(lerp(b,c,t),lerp(c,d,t),t),t));}a=d;},
            }}(points,*closed)}
        }
    }
    fn heap_charge(&self)->usize{match self{Self::Lines(p,..)=>p.capacity()*size_of::<P>(),Self::Path(_,s,..)=>s.capacity()*size_of::<Curve>(),_=>0}}
}

/// Conservative certificate for the pinned Rune compound classifier's
/// simple-contour branch. Each oriented edge turns strictly by < pi and the
/// edge directions wind once. Along the other boundary chain the signed
/// distance to an edge first increases then decreases (the projected edge
/// directions change sign once). Its smallest positive distance therefore
/// occurs at either adjacent vertex. The margins exclude all sanitizer
/// removals, nonadjacent touches and adjacent foldback. The simple native Fill
/// operation then calls the same ear clipper on exactly the original points.
/// Uncertain contours retain native EvenOdd compound semantics.
pub(super) fn certified_simple_contour(points:&[Point])->bool{
    let n=points.len();if !(3..=128).contains(&n){return false;}
    let mut pts=[[0f64;2];128];let(mut lo,mut hi)=([f64::INFINITY;2],[f64::NEG_INFINITY;2]);
    for (out,p) in pts.iter_mut().zip(points){*out=p.map(f64::from);for i in 0..2{if !out[i].is_finite(){return false;}lo[i]=lo[i].min(out[i]);hi[i]=hi[i].max(out[i]);}}
    let pts=&pts[..n];let eps=(hi[0]-lo[0]).max(hi[1]-lo[1]).max(1.)*1e-6;
    let area=(0..n).map(|i|{let a=pts[i];let b=pts[(i+1)%n];a[0]*b[1]-b[0]*a[1]}).sum::<f64>();
    if area.abs()<=eps*eps{return false;}let sign=area.signum();
    let edge=|i:usize|{let a=pts[i];let b=pts[(i+1)%n];[b[0]-a[0],b[1]-a[1]]};
    let half=|v:[f64;2]|{let y=v[1]*sign;y<0.||y==0.&&v[0]<0.};
    let cross=|a:[f64;2],b:[f64;2]|sign*(a[0]*b[1]-a[1]*b[0]);
    let mut wraps=0;let mut prev=edge(n-1);let mut curr=edge(0);
    for i in 0..n{let next=edge((i+1)%n);let len=curr[0].hypot(curr[1]);let margin=4.*eps*len;
        if len<=4.*eps||cross(prev,curr)<=margin||cross(curr,next)<=margin{return false;}
        if half(curr)&&!half(next){wraps+=1;}prev=curr;curr=next;
    }wraps==1
}

/// Shared contours are used for repeat reads; novel world coordinates keep the
/// owned Vec so the existing Rune operation can take its allocation directly.
#[derive(Clone,Debug)]
pub(super) enum Contour {Owned(Vec<Point>),Shared(Arc<[Point]>)}
impl Default for Contour{fn default()->Self{Self::Owned(Vec::new())}}
impl std::ops::Deref for Contour{type Target=[Point];fn deref(&self)->&[Point]{match self{Self::Owned(p)=>p,Self::Shared(p)=>p}}}
impl PartialEq for Contour{fn eq(&self,other:&Self)->bool{**self==**other}}
impl Contour{pub(super) fn into_vec(self)->Vec<Point>{match self{Self::Owned(p)=>p,Self::Shared(p)=>p.to_vec()}}}

const LOCAL_COUNT:usize=256;
const LOCAL_BYTES:usize=512*1024;
const PROBATION_SETS:usize=128;
const PROBATION_WAYS:usize=4;
const WORLD_COUNT:usize=256;
const WORLD_BYTES:usize=2*1024*1024;
#[derive(Clone)]
struct Local {id:u64,points:Vec<Point>,closed:bool,last:u64,charge:usize}
#[derive(Default)]
struct LocalCache {entries:HashMap<Recipe,Local>,bytes:usize,next_id:u64,#[cfg(test)] misses:usize}
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub(super) struct WorldKey{local:u64,transform:[u64;4]}
#[derive(Clone,Default)]
struct ProbationSet {keys:[Option<WorldKey>;PROBATION_WAYS],next:usize}
struct World {points:Arc<[Point]>,area:Option<rune::Area>,last:u64,charge:usize}
#[derive(Default)]
pub(super) struct GeometryCache {
    locals:LocalCache,
    probation:Vec<ProbationSet>,
    worlds:HashMap<WorldKey,World>,world_bytes:usize,tick:u64,
    #[cfg(test)] pub(super) area_builds:usize,
}
impl LocalCache {
    fn get(&mut self,recipe:Recipe,last:u64)->Cow<'_,Local>{
        if self.entries.contains_key(&recipe){let entry=self.entries.get_mut(&recipe).unwrap();entry.last=last;return Cow::Borrowed(entry);}
        #[cfg(test)]{self.misses+=1;}
        let (points,closed)=recipe.contour();
        self.next_id=self.next_id.checked_add(1).expect("geometry cache identity overflow");let id=self.next_id;
        let charge=192+recipe.heap_charge()+points.capacity()*size_of::<Point>();
        // Validated geometry has at most 385 points and 16 curve segments.
        // Oversized internal recipes may still render without retaining data.
        if charge>LOCAL_BYTES{return Cow::Owned(Local{id:0,points,closed,last,charge});}
        while self.entries.len()>=LOCAL_COUNT||self.bytes+charge>LOCAL_BYTES{
            let Some(old)=self.entries.iter().min_by_key(|(_,e)|e.last).map(|(k,_)|k.clone())else{break;};
            self.bytes-=self.entries.remove(&old).unwrap().charge;
        }
        self.bytes+=charge;Cow::Borrowed(self.entries.entry(recipe).or_insert(Local{id,points,closed,last,charge}))
    }
}
impl GeometryCache {
    fn next_tick(&mut self)->u64{self.tick=self.tick.checked_add(1).expect("geometry cache tick overflow");self.tick}
    fn observe(&mut self,key:WorldKey)->bool{
        // Bounded second-touch admission: a set collision only loses a cache
        // opportunity. All identities are compared exactly, never by hash alone.
        if self.probation.is_empty(){self.probation=vec![ProbationSet::default();PROBATION_SETS];}
        let mut hash=DefaultHasher::new();key.hash(&mut hash);
        let set=&mut self.probation[hash.finish() as usize%PROBATION_SETS];
        if set.keys.contains(&Some(key)){return true;}
        set.keys[set.next]=Some(key);set.next=(set.next+1)%PROBATION_WAYS;false
    }
    fn evict_world(&mut self,except:Option<WorldKey>)->bool{
        let Some(old)=self.worlds.iter().filter(|(k,_)|Some(**k)!=except).min_by_key(|(_,e)|e.last).map(|(k,_)|*k)else{return false;};
        self.world_bytes-=self.worlds.remove(&old).unwrap().charge;true
    }
    pub(super) fn project(&mut self,recipe:Recipe,transform:SceneTransform)->Result<(Contour,bool,Option<WorldKey>),String>{
        let last=self.next_tick();let local=self.locals.get(recipe,last);let closed=local.closed;let key=WorldKey{local:local.id,transform:transform.cache_key()};
        if let Some(world)=self.worlds.get_mut(&key){world.last=last;return Ok((Contour::Shared(world.points.clone()),closed,Some(key)));}
        // Validate every transformed coordinate before admission. No local-space
        // tessellation assumption: the world contour includes all f64->f32 rounding.
        let mut points=Vec::with_capacity(local.points.len());for p in &local.points{points.push(transform.apply(*p)?);}
        drop(local);
        if key.local!=0&&self.observe(key){
            let charge=192+points.len()*size_of::<Point>();
            while self.worlds.len()>=WORLD_COUNT||self.world_bytes+charge>WORLD_BYTES{if !self.evict_world(None){break;}}
            if self.world_bytes+charge<=WORLD_BYTES{
                let points:Arc<[Point]>=points.into();self.world_bytes+=charge;
                self.worlds.insert(key,World{points:points.clone(),area:None,last,charge});return Ok((Contour::Shared(points),closed,Some(key)));
            }
        }
        Ok((Contour::Owned(points),closed,None))
    }
    pub(super) fn area(&mut self,key:WorldKey)->Option<rune::Area>{
        let entry=self.worlds.get(&key)?;
        if let Some(area)=&entry.area{return Some(area.clone());}
        // Exactly the same world-space points and EvenOdd rule as FillCompound.
        let area=rune::Area::new(&rune::Path::new().polygon(entry.points.to_vec()),rune::FillRule::EvenOdd);
        #[cfg(test)]{self.area_builds+=1;}
        let (vertices,triangles)=area.triangles();
        let extra=192+area.contours().iter().map(|c|c.capacity()*size_of::<Point>()+size_of::<Vec<Point>>()).sum::<usize>()+vertices.len()*size_of::<Point>()+triangles.len()*size_of::<([usize;3],u32)>();
        if self.worlds[&key].charge+extra<=WORLD_BYTES{
            while self.world_bytes+extra>WORLD_BYTES{if !self.evict_world(Some(key)){break;}}
            if self.world_bytes+extra<=WORLD_BYTES{let entry=self.worlds.get_mut(&key).unwrap();entry.charge+=extra;entry.area=Some(area.clone());self.world_bytes+=extra;}
        }
        Some(area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::{Expr,Vars};
    fn recipe(s:&str)->Recipe{Recipe::resolve(&serde_json::from_str(s).unwrap(),&Vars::new()).unwrap()}
    fn transform(x:f32,y:f32,rotation:f64,scale:f64)->SceneTransform{
        let t=[Expr::Lit(crate::dsl::RuntimeValue::Num(x as f64)),Expr::Lit(crate::dsl::RuntimeValue::Num(y as f64))];
        let a=Expr::Lit(crate::dsl::RuntimeValue::Num(rotation));let s=Expr::Lit(crate::dsl::RuntimeValue::Num(scale));
        SceneTransform::resolve(Some(&t),Some(&a),Some(&s),&Vars::new()).unwrap()
    }
    fn exact(a:&[Point],b:&[Point])->bool{a.len()==b.len()&&a.iter().zip(b).all(|(a,b)|a.map(f32::to_bits)==b.map(f32::to_bits))}
    #[test]
    fn local_world_and_paint_identities_are_independent_v89(){
        let mut cache=GeometryCache::default();let g=recipe(r#"{"kind":"circle","center":[3,7],"radius":9}"#);let t=transform(30.,25.,0.4,1.3);
        let expected=g.contour().0.into_iter().map(|p|t.apply(p).unwrap()).collect::<Vec<_>>();
        let (cold,closed,key)=cache.project(g.clone(),t).unwrap();assert!(closed&&key.is_none());assert!(exact(&cold,&expected));
        let (second,_,key)=cache.project(g.clone(),t).unwrap();let key=key.unwrap();assert!(exact(&second,&expected));
        let area=cache.area(key).unwrap();let (verts,tris)=rune::shape::triangulate_compound(&[expected.clone()],rune::FillRule::EvenOdd);assert!(exact(area.triangles().0,&verts));assert_eq!(area.triangles().1,&tris);
        for _ in 0..8{let (warm,_,next)=cache.project(g.clone(),t).unwrap();assert_eq!(next,Some(key));assert!(exact(&warm,&expected));assert!(area.shares(&cache.area(next.unwrap()).unwrap()));}
        assert_eq!(cache.locals.misses,1);assert_eq!(cache.area_builds,1);
        let different=transform(30.,25.,0.5,1.3);let (moved,_,key2)=cache.project(g.clone(),different).unwrap();assert!(key2.is_none());assert!(!exact(&moved,&expected));assert_eq!(cache.locals.misses,1);
        let (moved,_,key2)=cache.project(g.clone(),different).unwrap();let moved_area=cache.area(key2.unwrap()).unwrap();assert!(!area.shares(&moved_area));assert!(exact(moved_area.contours()[0].as_slice(),&moved));
        let bad=transform(10000.,10000.,0.,20.);let huge=recipe(r#"{"kind":"circle","center":[9999,9999],"radius":9}"#);
        assert_eq!(cache.project(huge,bad).unwrap_err(),"Transformed coordinate out of range");
        let changed=recipe(r#"{"kind":"circle","center":[3,7],"radius":10}"#);assert!(cache.project(changed,t).unwrap().2.is_none());assert_eq!(cache.locals.misses,3);
        let signed=recipe(r#"{"kind":"rect","at":[-0.0,0],"size":[2,2]}"#);let positive=recipe(r#"{"kind":"rect","at":[0.0,0],"size":[2,2]}"#);assert_ne!(signed,positive);
        assert!(exact(&area.contours()[0],&expected),"old returned area remains immutable");
    }
    #[test]
    fn geometry_cache_bounds_and_eviction_are_exact_v89(){
        let mut cache=GeometryCache::default();let t=SceneTransform::IDENTITY;
        let first=Recipe::Rect(p([0.,0.]),p([10.,10.]));cache.project(first.clone(),t).unwrap();let key=cache.project(first.clone(),t).unwrap().2.unwrap();let old=cache.area(key).unwrap();
        for i in 1..900{let r=Recipe::Rect(p([i as f32,0.]),p([10.,10.]));cache.project(r.clone(),t).unwrap();let key=cache.project(r,t).unwrap().2.unwrap();let _=cache.area(key);assert!(cache.locals.entries.len()<=LOCAL_COUNT&&cache.locals.bytes<=LOCAL_BYTES);assert!(cache.worlds.len()<=WORLD_COUNT&&cache.world_bytes<=WORLD_BYTES);assert_eq!(cache.probation.len(),PROBATION_SETS);}
        assert!(cache.area(key).is_none());let (fresh,_,key2)=cache.project(first.clone(),t).unwrap();assert!(key2.is_none());assert!(exact(&fresh,&old.contours()[0]));let key2=cache.project(first,t).unwrap().2.unwrap();assert_ne!(key,key2);assert!(!old.shares(&cache.area(key2).unwrap()));
    }
    #[test]
    fn simple_contour_certificate_matches_compound_oracle_v89(){
        let mut accepted=0;let mut rejected=0;
        for g in [recipe(r#"{"kind":"circle","center":[3,7],"radius":9}"#),recipe(r#"{"kind":"rect","at":[0,0],"size":[30,12]}"#),recipe(r#"{"kind":"rounded_rect","at":[0,0],"size":[30,12],"radius":5}"#)]{
            let local=g.contour().0;
            for i in 0..200{let scale=if i%3==0{0.01}else if i%3==1{1.}else{20.};let t=transform(if i%2==0{0.}else{9000.},(i%11) as f32*100.,i as f64*0.137,scale);let world=local.iter().map(|p|t.apply(*p).unwrap()).collect::<Vec<_>>();
                if certified_simple_contour(&world){accepted+=1;let(v,tris)=rune::shape::triangulate_compound(&[world.clone()],rune::FillRule::EvenOdd);assert!(exact(&v,&world));assert_eq!(tris,rune::shape::triangulate(&world));}else{rejected+=1;}
            }
        }
        assert!(accepted>400);println!("certificate oracle accepted={accepted} rejected={rejected}");
        let star=(0..5).map(|i|{let a=(i*2) as f32*std::f32::consts::TAU/5.;[a.cos()*100.,a.sin()*100.]}).collect::<Vec<_>>();
        assert!(!certified_simple_contour(&star));assert!(!certified_simple_contour(&[[0.,0.],[10.,10.],[0.,10.],[10.,0.]]));assert!(!certified_simple_contour(&[[0.,0.],[10.,0.],[5.,2.],[10.,10.],[0.,10.]]));assert!(!certified_simple_contour(&[[0.,0.],[1e-7,0.],[1.,1.],[0.,1.]]));
        assert!(certified_simple_contour(&[[0.,0.],[0.,10.],[10.,10.],[10.,0.]]));
    }
    // Exact legacy ear-clipping oracle from Rune 6efcb221, shape/triangulate_tests.rs (MIT).
    fn triangulate_legacy(points: &[[f32; 2]]) -> Vec<([usize; 3], u32)> {
        let n = points.len();
        if n < 3 {
            return Vec::new();
        }
        let area: f32 = (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        let ccw = area > 0.0;
        let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            let v = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if ccw { v } else { -v }
        };
        let boundary = |i: usize, j: usize| (i + 1) % n == j || (j + 1) % n == i;
        let mask = |a: usize, b: usize, c: usize| {
            (boundary(a, b) as u32) | ((boundary(b, c) as u32) << 1) | ((boundary(c, a) as u32) << 2)
        };
        let mut ring: Vec<usize> = (0..n).collect();
        let mut out = Vec::with_capacity(n - 2);
        let mut misses = 0;
        let mut i = 0;
        while ring.len() > 3 {
            let m = ring.len();
            let (ia, ib, ic) = (ring[(i + m - 1) % m], ring[i % m], ring[(i + 1) % m]);
            let (a, b, c) = (points[ia], points[ib], points[ic]);
            let convex = cross(a, b, c) > 0.0;
            let empty = convex
                && ring.iter().all(|&k| {
                    k == ia || k == ib || k == ic || {
                        let p = points[k];
                        !(cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0)
                    }
                });
            if empty || (misses >= m && cross(a, b, c) == 0.0) {
                if empty {
                    out.push(([ia, ib, ic], mask(ia, ib, ic)));
                }
                ring.remove(i % m);
                misses = 0;
                i %= ring.len();
            } else {
                misses += 1;
                if misses > 2 * m {
                    for k in 1..ring.len() - 1 {
                        let (x, y, z) = (ring[0], ring[k], ring[k + 1]);
                        out.push(([x, y, z], mask(x, y, z)));
                    }
                    return out;
                }
                i = (i + 1) % m;
            }
        }
        let (a, b, c) = (ring[0], ring[1], ring[2]);
        out.push(([a, b, c], mask(a, b, c)));
        out
    }
    #[test]
    fn upstream_triangulation_preserves_exact_ear_order_and_masks_v107(){
        let mut checked=0;
        for n in 3..=128 {
            for i in 0..24 {
                let scale=match i%4{0=>0.01,1=>0.1,2=>1.,_=>10.};
                let center=if i%3==0{[8000.,-7000.]}else{[13.,21.]};
                let local=(0..n).map(|j|{let a=j as f64*std::f64::consts::TAU/n as f64;[(a.cos()*10.) as f32,(a.sin()*7.) as f32]}).collect::<Vec<_>>();
                let t=transform(center[0],center[1],i as f64*0.171,scale);
                let mut world=local.iter().map(|p|t.apply(*p).unwrap()).collect::<Vec<_>>();
                if i%2!=0{world.reverse();}
                assert_eq!(rune::shape::triangulate(&world),triangulate_legacy(&world),"n={n} case={i}");checked+=1;
            }
        }
        assert_eq!(checked,3024);
        println!("upstream triangulation oracle checked={checked}");
    }
    #[test]
    #[ignore="manual isolated pinned Rune tessellation profile"]
    fn profile_native_tessellation_v89(){
        let cases=(0..64).map(|i|{let r=Recipe::Circle(p([i as f32%16.*16.,i as f32/16.*55.]),Scalar::from(5.));vec![r.contour().0]}).collect::<Vec<_>>();
        let areas=cases.iter().map(|p|rune::Area::new(&rune::Path::new().polygon(p[0].clone()),rune::FillRule::EvenOdd)).collect::<Vec<_>>();
        for (c,a) in cases.iter().zip(&areas){let (v,t)=rune::shape::triangulate_compound(c,rune::FillRule::EvenOdd);assert!(exact(&v,a.triangles().0));assert_eq!(&t,a.triangles().1);}
        for mode in ["fresh","retained"]{let now=std::time::Instant::now();let s=crate::test_alloc::measure(||{for _ in 0..80{for (c,a) in cases.iter().zip(&areas){if mode=="fresh"{std::hint::black_box(rune::shape::triangulate_compound(c,rune::FillRule::EvenOdd));}else{std::hint::black_box(a.triangles());}}}});println!("native-tessellation {mode}: n=5120 ms={:.4} {s:?}",now.elapsed().as_secs_f64()*1000.);}
    }
}
