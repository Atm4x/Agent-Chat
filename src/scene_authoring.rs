//! Shared source normalization for concise, bounded scientific graphics.
use crate::ui_source::{Record,Source};
type Result<T> = std::result::Result<T,String>;
fn put(m:&mut Record,k:&str,v:Source)->Result<()> {
    if m.insert(k.into(),v).is_some(){return Err(format!("Duplicate scene field {k}"));}Ok(())
}
fn take(m:&mut Record,k:&str)->Result<Source>{m.remove(k).ok_or_else(||format!("Scene requires {k}"))}
fn tone(name:&str)->Result<(&'static str,&'static str)>{crate::design_tokens::diagram_tone(name).ok_or_else(||"Scene tone must be neutral, info, success, warning or danger".into())}
fn normalize_repeat(m:&mut Record)->Result<()> {
    if let Some(value)=m.get_mut("repeat"){
        if let Some(n)=value.as_f64(){
            if n.fract()!=0.||!(1. ..=128.).contains(&n){return Err("Literal scene repeat must be an integer from 1 to 128".into());}
            *value=Source::record([("count",Source::Float(n)),("limit",Source::Unsigned(n as u64))]);
        }
    }Ok(())
}
fn geometry(kind:&str,m:&mut Record)->Result<Source>{
    let mut g=Record::new();
    let shape=match kind {
        "block"|"rect"=>{
            put(&mut g,"at",take(m,"at")?)?;put(&mut g,"size",take(m,"size")?)?;
            if let Some(radius)=m.remove("radius").or_else(||(kind=="block").then(||Source::Float(10.))){put(&mut g,"radius",radius)?;"rounded_rect"}else{"rect"}
        }
        "circle"=>{put(&mut g,"center",take(m,"center")?)?;put(&mut g,"radius",take(m,"radius")?)?;"circle"}
        "line"=>{put(&mut g,"points",Source::Array(vec![take(m,"from")?,take(m,"to")?]))?;"polyline"}
        "polyline"|"polygon"=>{put(&mut g,"points",take(m,"points")?)?;kind}
        "curve"=>{
            let start=take(m,"from")?;let end=take(m,"to")?;
            let segment=if let Some(control)=m.remove("control"){
                Source::record([("kind","quad".into()),("control",control),("to",end)])
            }else{Source::record([("kind","cubic".into()),("control1",take(m,"control1")?),("control2",take(m,"control2")?),("to",end)])};
            put(&mut g,"start",start)?;put(&mut g,"segments",Source::Array(vec![segment]))?;"path"
        }
        _=>return Err("Unknown concise scene shape".into()),
    };
    put(&mut g,"kind",shape.into())?;Ok(Source::Object(g))
}
fn shorthand(mut m:Record,kind:&str,counter:&mut usize,block_labels:&mut std::collections::BTreeSet<String>)->Result<Vec<Source>>{
    m.remove("type");normalize_repeat(&mut m)?;
    let color=m.remove("tone");let (fill,stroke)=tone(color.as_ref().map(|v|v.as_str().ok_or("Scene tone must be literal text")).transpose()?.unwrap_or("neutral"))?;
    let open=matches!(kind,"line"|"polyline"|"curve");
    if kind=="block"{
        m.entry("fill".into()).or_insert_with(||fill.into());m.entry("stroke".into()).or_insert_with(||stroke.into());
        m.entry("stroke_width".into()).or_insert(Source::Float(1.25));
    }else if !m.contains_key("fill")&&!m.contains_key("stroke"){
        m.insert(if open{"stroke"}else{"fill"}.into(),stroke.into());
    }else if color.is_some(){return Err("Use tone or explicit paint for a scene shape, not both".into());}
    let mut label=None;
    if kind=="block"{
        let mut l=Record::from([("type".into(),"label".into()),("at".into(),m.get("at").cloned().ok_or("Scene block requires at")?),("size".into(),m.get("size").cloned().ok_or("Scene block requires size")?)]);
        for k in ["text","tex","value","font_size","weight","align","inset"]{if let Some(v)=m.remove(k){put(&mut l,k,v)?;}}
        for k in ["visible","repeat"]{if let Some(v)=m.get(k){put(&mut l,k,v.clone())?;}}
        if let Some(v)=m.remove("label_color"){put(&mut l,"color",v)?;}
        l.entry("weight".into()).or_insert(Source::Float(500.));
        l.entry("inset".into()).or_insert(Source::Float(6.));
        if ["text","tex","value"].iter().filter(|k|l.contains_key(**k)).count()!=1{return Err("Scene block requires exactly one text, value or tex label".into());}
        if ["translate","rotation","scale"].iter().any(|k|m.contains_key(*k)){return Err("Transform the enclosing SceneGroup, not a labeled block".into());}
        label=Some(Source::Object(l));
    }
    let geom=geometry(kind,&mut m)?;put(&mut m,"geometry",geom)?;
    if !m.contains_key("id"){
        if m.contains_key("on_click")||matches!(m.get("selectable"),Some(Source::Bool(true))){return Err("Interactive scene shapes require an explicit id".into());}
        put(&mut m,"id",format!("__scene_auto_{}",*counter).into())?;
    }
    if label.is_some()&&(m.contains_key("on_click")||matches!(m.get("selectable"),Some(Source::Bool(true)))){if let Some(id)=m.get("id").and_then(Source::as_str){block_labels.insert(id.to_owned());}}
    *counter+=1;put(&mut m,"type","shape".into())?;
    let mut result=vec![Source::Object(m)];result.extend(label);Ok(result)
}
/// For a regular grid, the cell itself is the default frame of a direct block,
/// rectangle or label. Free geometry and explicitly sized leaves are unchanged.
fn grid_child_defaults(m:&mut Record,flexible:bool)->Result<()> {
    let Some(cell)=m.get("grid").and_then(|g|g.get("cell")).cloned() else{return Ok(());};
    let Some(Source::Array(nodes))=m.get_mut("nodes") else{return Ok(());};
    for node in nodes{
        let Some(fields)=node.as_object_mut() else{continue;};
        if matches!(fields.get("type").and_then(Source::as_str),Some("block"|"rect"|"label"))&&!fields.contains_key("at")&&!fields.contains_key("size"){
            put(fields,"at",Source::Array(vec![0.0.into(),0.0.into()]))?;
            let size=if flexible {Source::Array(["scene_cell_width","scene_cell_height"].into_iter().map(|name|Source::record([("var",name.into())])).collect())}else{cell.clone()};
            put(fields,"size",size)?;
        }
        if fields.get("type").and_then(Source::as_str)==Some("circle")&&!fields.contains_key("center"){
            let Source::Array(pair)=&cell else{return Err("Grid cell size must be a literal pair".into());};
            if pair.len()!=2{return Err("Grid cell size must be a literal pair".into());}
            let center=pair.iter().map(|n|n.as_f64().filter(|v|(1. ..=1024.).contains(v)).map(|v|Source::Float(v/2.)).ok_or("Invalid grid cell size")).collect::<std::result::Result<Vec<_>,_>>()?;
            let center=if flexible {["scene_cell_width","scene_cell_height"].into_iter().map(|name|Source::record([("op","div".into()),("args",Source::Array(vec![Source::record([("var",name.into())]),2.0.into()]))])).collect()}else{center};
            put(fields,"center",Source::Array(center))?;
        }
    }
    Ok(())
}
/// A lone implicit labeled block is a tile template, not an absolute scene.
/// Infer this at the shared authoring boundary, before shorthand expansion.
/// Explicit sizing, transforms, mixed geometry and legacy split arrays do not
/// opt into reflow. The author's explicit flow flag always wins.
fn root_tile_defaults(m:&mut Record)->Result<()> {
    if !matches!(m.get("flow"),None|Some(Source::Bool(true))) ||
        ["width","height","layout","timeline","simulation","shapes","labels","groups"].iter().any(|k|m.contains_key(*k)){return Ok(());}
    let Some(Source::Array(nodes))=m.get_mut("nodes")else{return Ok(());};
    let [node]=nodes.as_mut_slice()else{return Ok(());};
    let Some(group)=node.as_object_mut()else{return Ok(());};
    if group.get("type").and_then(Source::as_str)!=Some("group")
        || !(group.contains_key("each")||group.contains_key("repeat"))
        || ["translate","rotation","scale","layout","shapes","labels","groups"].iter().any(|k|group.contains_key(*k)){return Ok(());}
    let Some(Source::Array(children))=group.get("nodes")else{return Ok(());};
    let [child]=children.as_slice()else{return Ok(());};
    let Some(block)=child.as_object()else{return Ok(());};
    if block.get("type").and_then(Source::as_str)!=Some("block")
        || ["at","size","repeat","translate","rotation","scale"].iter().any(|k|block.contains_key(*k)){return Ok(());}
    if !group.contains_key("grid") {
        group.entry("columns".into()).or_insert(Source::Unsigned(6));
        group.entry("cell_size".into()).or_insert(Source::Array(vec![132.0.into(),52.0.into()]));
    }
    m.entry("flow".into()).or_insert(Source::Bool(true));
    Ok(())
}
/// A single root grid can reserve its maximum extent without requiring authored
/// canvas dimensions. This fits cells, not arbitrary geometry outside them.
fn fit_root_grid(m:&mut Record,flow:bool)->Result<()> {
    if m.contains_key("width")||m.contains_key("height"){return Ok(());}
    let Some(Source::Array(nodes))=m.get_mut("nodes")else{return Ok(());};
    if nodes.len()!=1{return Ok(());}
    let Some(group)=nodes[0].as_object_mut()else{return Ok(());};
    if group.get("type").and_then(Source::as_str)!=Some("group"){return Ok(());}
    let Some(grid)=group.get("grid")else{return Ok(());};
    if ["translate","rotation","scale"].iter().any(|k|group.contains_key(*k)){return Err("A transformed root grid requires explicit Graphics width and height".into());}
    let integer=|v:Option<&Source>|v.and_then(Source::as_f64).filter(|n|n.fract()==0.&&(1. ..=64.).contains(n)).map(|n|n as usize).ok_or("Grid capacity and columns must be integers 1–64");
    let n=integer(group.get("capacity"))?;
    let columns=integer(grid.get("columns"))?;
    let Some(Source::Array(cell))=grid.get("cell")else{return Err("Grid cell size must be a literal pair".into());};
    if cell.len()!=2{return Err("Grid cell size must be a literal pair".into());}
    let size=|v:&Source|v.as_f64().filter(|n|(1. ..=1024.).contains(n)).ok_or("Invalid grid cell size");
    let gap=grid.get("gap").map(|v|v.as_f64().filter(|n|(0. ..=128.).contains(n)).ok_or("Invalid grid gap")).transpose()?.unwrap_or(8.);
    let cols=n.min(columns);let rows=n.div_ceil(columns);
    let w=size(&cell[0])?*cols as f64+gap*(cols-1) as f64;
    let h=size(&cell[1])?*rows as f64+gap*(rows-1) as f64;
    // A flow scene is fitted to live rows at render time. Its initial extent
    // is only the first layout hint, not a reservation for declared capacity.
    let (width,height,dx,dy)=if flow {
        ((w+8.).clamp(64.,1024.),(h+8.).clamp(64.,600.),4.,4.)
    }else{
        let width=(w+24.).max(64.);let height=(h+24.).max(64.);
        if width>1024.||height>600.{return Err("Grid does not fit Graphics canvas limits; reduce cell sizes or capacity".into());}
        (width,height,(width-w)/2.,(height-h)/2.)
    };
    put(group,"translate",Source::Array(vec![dx.into(),dy.into()]))?;
    put(m,"width",width.into())?;put(m,"height",height.into())?;
    Ok(())
}
fn normalize_container(value:&mut Source,counter:&mut usize,depth:usize,flexible:bool,dag:&mut Option<crate::scene_layout::DagPlan>,block_labels:&mut std::collections::BTreeSet<String>)->Result<()> {
    if depth>8{return Err("Scene group depth limit".into());}
    let m=value.as_object_mut().ok_or("Invalid graphics container")?;
    if depth==0{root_tile_defaults(m)?;}
    if depth>0 {
        if let Some(value)=m.remove("repeat"){
            let n=value.as_f64().filter(|n|n.fract()==0.&&(1. ..=64.).contains(n)).ok_or("SceneGroup repeat requires literal integer 1–64; use each for reactive arrays")? as usize;
            put(m,"each",Source::Array((0..n).map(|i|Source::Float(i as f64)).collect()))?;
            put(m,"capacity",Source::Unsigned(n as u64))?;
        }
        if m.contains_key("columns")||m.contains_key("cell_size")||m.contains_key("gap"){
            let mut grid=Record::new();
            put(&mut grid,"columns",take(m,"columns")?)?;
            put(&mut grid,"cell",take(m,"cell_size")?)?;
            if let Some(gap)=m.remove("gap"){put(&mut grid,"gap",gap)?;}
            put(m,"grid",Source::Object(grid))?;
        }
    }
    let flow=depth==0&&m.get("flow").is_some_and(|v|matches!(v,Source::Bool(true)));
    if depth>0{grid_child_defaults(m,flexible)?;}
    let plan=crate::scene_layout::compose(m, depth == 0)?;
    if depth==0{*dag=plan;}
    if let Some(nodes)=m.get_mut("nodes"){
        let Source::Array(nodes)=nodes else{return Err("Scene nodes must be an array".into());};
        let mut result=Vec::new();
        for mut node in std::mem::take(nodes){
            let kind=node.get("type").and_then(Source::as_str).ok_or("Scene node requires type")?.to_owned();
            match kind.as_str(){
                "group"=>{normalize_container(&mut node,counter,depth+1,flow,dag,block_labels)?;result.push(node);}
                "shape"|"label"=>{normalize_repeat(node.as_object_mut().unwrap())?;result.push(node);}
                "block"|"rect"|"circle"|"line"|"curve"|"polyline"|"polygon"=>{
                    let Source::Object(fields)=node else{unreachable!()};result.extend(shorthand(fields,&kind,counter,block_labels)?);
                }
                _=>return Err(format!("Unknown scene node {kind}")),
            }
            if result.len()>144{return Err("Scene node count limit".into());}
        }
        *nodes=result;
    }
    if let Some(Source::Array(groups))=m.get_mut("groups"){for group in groups{normalize_container(group,counter,depth+1,false,dag,block_labels)?;}}
    if depth==0{
        if flow&&(m.contains_key("width")||m.contains_key("height")){return Err("Flow graphics derive their canvas dimensions; omit width and height".into());}
        fit_root_grid(m,flow)?;
        if flow{m.entry("transparent".into()).or_insert(Source::Bool(true));}
    }
    Ok(())
}
pub(crate) fn normalize(mut value:Source)->Result<(Source,Option<crate::scene_layout::DagPlan>,std::collections::BTreeSet<String>)>{let mut dag=None;let mut labels=std::collections::BTreeSet::new();normalize_container(&mut value,&mut 0,0,false,&mut dag,&mut labels)?;Ok((value,dag,labels))}

#[cfg(test)]
mod tests{
    use crate::dsl::parse;
    #[test]fn shorthand_frontends_share_canonical_scene(){
        let a=parse(r#"ui;<Graphics width={360} height={180}><SceneLine from={[80,55]} to={[180,95]} arrowEnd={true}/><SceneBlock at={[20,10]} size={[120,44]} tone="info">Inputs</SceneBlock><SceneBlock at={[120,100]} size={[120,44]} tone="success">Result</SceneBlock><SceneCircle repeat={3} center={[260+shape_index*24,32]} radius={6}/></Graphics>"#).unwrap();
        let b=parse(r#"{"type":"graphics","spec":{"width":360,"height":180,"nodes":[{"type":"line","from":[80,55],"to":[180,95],"arrow_end":true},{"type":"block","at":[20,10],"size":[120,44],"tone":"info","text":"Inputs"},{"type":"block","at":[120,100],"size":[120,44],"tone":"success","text":"Result"},{"type":"circle","repeat":3,"center":[{"op":"add","args":[260,{"op":"mul","args":[{"var":"shape_index"},24]}]},32],"radius":6}]}}"#).unwrap();
        assert_eq!(format!("{a:?}"),format!("{b:?}"));
    }
    #[test]fn interactive_block_label_relationship_is_compiler_derived_in_both_frontends(){
        let a=parse("<Graphics width={200} height={100}><SceneBlock id='a' at={[10,10]} size={[80,40]} selectable={true}>Activate A</SceneBlock><SceneBlock at={[100,10]} size={[80,40]}>Static B</SceneBlock></Graphics>").unwrap();
        let b=parse(r#"{"type":"graphics","spec":{"width":200,"height":100,"nodes":[{"type":"block","id":"a","at":[10,10],"size":[80,40],"selectable":true,"text":"Activate A"},{"type":"block","at":[100,10],"size":[80,40],"text":"Static B"}]}}"#).unwrap();
        assert_eq!(format!("{a:?}"),format!("{b:?}"));
        let crate::dsl::Node::Graphics{spec}=&a else{panic!()};let labels=spec.all_labels().collect::<Vec<_>>();assert_eq!(labels[0].block_target.as_deref(),Some("a"));assert_eq!(labels[1].block_target,None);
        assert!(parse(r#"{"type":"graphics","spec":{"width":200,"height":100,"nodes":[{"type":"label","at":[10,10],"size":[80,40],"text":"Forged","block_target":"a"}]}}"#).is_err());
    }
    #[test]fn shorthand_does_not_bypass_existing_budgets(){
        for bad in ["ui;<Graphics width={100} height={100}><SceneCircle repeat={129} center={[10,10]} radius={2}/></Graphics>","ui;<Graphics width={100} height={100}><SceneBlock at={[1,1]} size={[10,10]} repeat={49}>A</SceneBlock></Graphics>","ui;<Graphics width={100} height={100}><SceneCircle center={[10,10]} radius={2} selectable={true}/></Graphics>","ui;<Graphics width={100} height={100}><SceneLine from={[0,0]} to={[10,10]} fill='#fff'/></Graphics>"]{assert!(parse(bad).is_err(),"Accepted {bad}");}
    }
}

#[cfg(test)]
#[test]
fn reference_gallery_compiles(){
    let root=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v64_reference");
    let mut files=std::fs::read_dir(root).unwrap().map(|e|e.unwrap().path()).collect::<Vec<_>>();files.sort();assert_eq!(files.len(),17);
    for file in files{
        let source=std::fs::read_to_string(&file).unwrap();
        crate::dsl::parse(&source).unwrap_or_else(|e|panic!("{}: {e}",file.display()));
        println!("{}: {} lines, {} bytes",file.file_name().unwrap().to_string_lossy(),source.lines().count(),source.len());
    }
}
