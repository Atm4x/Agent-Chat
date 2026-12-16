use crate::environment::VarRead;
use crate::dsl::{Action, ChangeHandler, Datasets, Expr, Mark, Node, Op, RuntimeValue, Vars};
use std::collections::BTreeMap;
use crate::collection::{CollectionEdit, ValueType};

#[derive(Clone, PartialEq, Eq, Debug)]
enum Kind { Exact(ValueType), ScalarUnion(u8), Dataset(ValueType, std::rc::Rc<std::cell::Cell<bool>>) }
const NUM:Kind=Kind::Exact(ValueType::Number);const BOOL:Kind=Kind::Exact(ValueType::Boolean);const TEXT:Kind=Kind::Exact(ValueType::Text);const VECTOR:Kind=Kind::Exact(ValueType::NumberVector);
type Types=BTreeMap<String,Kind>;
fn kind(s:&RuntimeValue)->Kind{Kind::Exact(ValueType::of(s))}
fn schema_kind(kind:ValueType)->Kind{Kind::Exact(kind)}
fn types(v:&Vars)->Types{v.iter().map(|(k,v)|(k.clone(),kind(v))).collect()}
fn require(actual:Kind,expected:Kind)->Result<(),String>{if actual==expected{Ok(())}else{Err(format!("Expected {}, got {}",describe(&expected),describe(&actual)))}}
fn describe(k:&Kind)->String{match k{Kind::Exact(t)|Kind::Dataset(t,_)=>format!("{t:?}"),Kind::ScalarUnion(mask)=>[(1,"number"),(2,"boolean"),(4,"text"),(8,"numeric vector")].into_iter().filter(|(bit,_)|mask&bit!=0).map(|(_,n)|n).collect::<Vec<_>>().join(" or ")}}
fn lookup(t:&Types,n:&str)->Result<Kind,String>{match t.get(n){Some(Kind::Dataset(ty,read))=>{if !ty.valid(){return Err(format!("Dataset {n} cannot fit the structural expression type budget"));}read.set(true);Ok(Kind::Exact(ty.clone()))},Some(kind)=>Ok(kind.clone()),None=>Err(format!("Unknown variable: {n}"))}}
fn template(text:&str,t:&Types)->Result<(),String>{
    let mut refs=std::collections::BTreeSet::new();crate::dsl::template_refs(text,&mut refs);
    for name in refs{if matches!(t.get(&name),Some(Kind::Dataset(..))){lookup(t,&name)?;}}
    Ok(())
}
fn exact(k:Kind)->Result<ValueType,String>{match k{Kind::Exact(t)=>Ok(t),_=>Err("Expected a single structural type".into())}}
fn element(k:&Kind)->Result<ValueType,String>{exact(k.clone())?.element().ok_or("Expected array".into())}
fn checked_type(t:ValueType)->Result<Kind,String>{if t.valid(){Ok(Kind::Exact(t))}else{Err("Compound type budget exceeded".into())}}
fn join(a:&Kind,b:&Kind)->Result<Kind,String>{
    if a==b{return Ok(a.clone());}
    let mask=|k:&Kind|match k{Kind::Exact(ValueType::Number)=>Some(1),Kind::Exact(ValueType::Boolean)=>Some(2),Kind::Exact(ValueType::Text)=>Some(4),Kind::Exact(ValueType::NumberVector)=>Some(8),Kind::ScalarUnion(v)=>Some(*v),_=>None};
    match (mask(a),mask(b)){(Some(a),Some(b))=>Ok(Kind::ScalarUnion(a|b)),_=>Err("Conditional compound branches must have one type".into())}
}
fn infer(e:&Expr,t:&Types)->Result<Kind,String>{infer_scoped(e,t,&[])}
fn infer_scoped(e:&Expr,t:&Types,scope:&[(String,Kind)])->Result<Kind,String>{
    match e{
        Expr::Lit(s)=>{e.validate_arity()?;Ok(kind(s))},Expr::Ref(r)=>{
            if let Some(Kind::Dataset(..))=t.get(&r.var){
                let _=r.dataset_read.set(());
            }
            lookup(t,&r.var)
        },
        Expr::Bound(name)=>scope.iter().rev().find(|(k,_)|k==name).map(|(_,k)|k.clone()).ok_or_else(||format!("Unbound lexical argument: {name}")),
        Expr::Higher(h)=>{e.validate_arity()?;Ok(Kind::Exact(infer_combinator(h,t,scope)?))},
        Expr::Array(values)|Expr::TypedArray{items:values,..}=>{
            e.validate_arity()?;
            let element=match e{Expr::TypedArray{element,..}=>element.clone(),_=>values.first().map(|v|infer_scoped(v,t,scope).and_then(exact)).transpose()?.unwrap_or(ValueType::Number)};
            for value in values{require(infer_scoped(value,t,scope)?,Kind::Exact(element.clone()))?;}
            checked_type(ValueType::array(element))
        },
        Expr::Record(fields)=>{
            e.validate_arity()?;
            checked_type(ValueType::record(fields.iter().map(|(k,e)|Ok((k.clone(),exact(infer_scoped(e,t,scope)?)?))).collect::<Result<_,String>>()?))
        },
        Expr::Call(c)=>{
            e.validate_arity()?;
            let args=c.args.iter().map(|a|infer_scoped(a,t,scope)).collect::<Result<Vec<_>,_>>()?;
            let arg=|i:usize|args[i].clone();
            let field=||->Result<ValueType,String>{
                let Kind::Exact(ValueType::Record(fields))=&args[0]else{return Err("Expected record".into());};
                let Expr::Lit(RuntimeValue::Text(key))=&c.args[1]else{return Err("Record field name must be literal text".into());};
                fields.get(key).cloned().ok_or_else(||format!("Unknown record field: {key}"))
            };
            use Op::*;
            match c.op{
                If=>{require(arg(0),BOOL)?;join(&args[1],&args[2])},
                Eq=>Ok(BOOL),Concat=>Ok(TEXT),
                Length=>{element(&args[0])?;Ok(NUM)},
                Sum|Mean=>{require(arg(0),VECTOR)?;Ok(NUM)},
                At=>{let ty=element(&args[0])?;require(arg(1),NUM)?;Ok(Kind::Exact(ty))},
                Dot=>{require(arg(0),VECTOR)?;require(arg(1),VECTOR)?;Ok(NUM)},
                Append=>{require(arg(1),Kind::Exact(element(&args[0])?))?;Ok(arg(0))},
                RemoveAt=>{element(&args[0])?;require(arg(1),NUM)?;Ok(arg(0))},
                ReplaceAt=>{require(arg(1),NUM)?;require(arg(2),Kind::Exact(element(&args[0])?))?;Ok(arg(0))},
                Slice=>{element(&args[0])?;require(arg(1),NUM)?;require(arg(2),NUM)?;Ok(arg(0))},
                Field=>Ok(Kind::Exact(field()?)),
                WithField=>{require(arg(2),Kind::Exact(field()?))?;Ok(arg(0))},
                And|Or|Not=>{for a in args{require(a,BOOL)?;}Ok(BOOL)},
                Lt|Le|Gt|Ge=>{for a in args{require(a,NUM)?;}Ok(BOOL)},
                _=>{for a in args{require(a,NUM)?;}Ok(NUM)},
            }
        }
    }
}
fn infer_combinator(h:&crate::higher_order::HigherOrder,t:&Types,scope:&[(String,Kind)])->Result<ValueType,String>{
    use crate::higher_order::Combinator::*;
    h.validate()?;
    let input=exact(infer_scoped(&h.input,t,scope)?)?;
    let item=input.element().ok_or("Combinator requires array input")?;
    let mut local=scope.to_vec();
    let seed=h.seed.as_ref().map(|seed|infer_scoped(seed,t,scope).and_then(exact)).transpose()?;
    if let Some(seed)=&seed{local.push((h.params[0].clone(),Kind::Exact(seed.clone())));}
    local.push((h.params.last().ok_or("Missing lambda argument")?.clone(),Kind::Exact(item)));
    let body=exact(infer_scoped(&h.body,t,&local)?)?;
    let ty=match h.kind{
        Map=>ValueType::array(body),
        Filter=>{require(Kind::Exact(body),BOOL)?;input},
        Reduce=>{let seed=seed.ok_or("Missing reduction seed")?;require(Kind::Exact(body),Kind::Exact(seed.clone()))?;seed},
        SortBy=>{if !matches!(body,ValueType::Number|ValueType::Text|ValueType::Boolean){return Err("Sort key must have a scalar type".into());}input},
    };
    h.set_type(ty)
}
pub(crate) fn infer_runtime_combinator(h:&crate::higher_order::HigherOrder,v:&dyn VarRead,scope:&crate::higher_order::LexicalScope<'_>)->Result<ValueType,String>{
    if h.cost()>crate::dsl::MAX_EXPRESSION_WORK{return Err("Expression computation budget exceeded".into());}
    let mut lexical=Vec::new();
    scope.visit(&mut |n,v|lexical.push((n.to_owned(),kind(v))));
    let mut types=Types::new();
    v.visit(&mut |name,value|{types.insert(name.to_owned(),kind(value));});
    infer_combinator(h,&types,&lexical)
}
fn expect(e:&Expr,t:&Types,k:Kind)->Result<(),String>{require(infer(e,t)?,k)}
fn numeric_scope(t:&Types,names:&[&str])->Types{let mut t=t.clone();for n in names{t.insert((*n).into(),NUM);}t}
fn points(p:&[Expr;2],t:&Types)->Result<(),String>{expect(&p[0],t,NUM)?;expect(&p[1],t,NUM)}
fn updates<'a>(values:impl IntoIterator<Item=(&'a String,&'a Expr)>,env:&Types,writable:&Types)->Result<(),String>{for(k,e)in values{expect(e,env,lookup(writable,k)?).map_err(|e|format!("Assignment to {k}: {e}"))?;}Ok(())}
fn change_event(var:&str,handler:&ChangeHandler,t:&Types,state:&Vars,kind:Kind,data:&Datasets)->Result<(),String>{
    handler.validate_binding(var)?;
    if handler.is_empty(){return Ok(());}
    let mut env=t.clone();env.insert("event_value".into(),kind.clone());env.insert("event_previous".into(),kind);
    updates(&handler.values,&env,&types(state))?;
    for step in &handler.edits { collection_edit(data,&step.dataset,&step.edit,&env)?; }
    Ok(())
}
fn graphics(spec:&crate::graphics_model::GraphicsSpec,env:&Types,writable:&Types,data:&Datasets)->Result<(),String>{
    if env.contains_key(crate::graphics_model::CELL_WIDTH)||env.contains_key(crate::graphics_model::CELL_HEIGHT){return Err("Graphics cell geometry names are reserved".into());}
    let mut scoped=env.clone();let mut targets=writable.clone();
    if spec.timeline.is_some(){scoped=numeric_scope(&scoped,&["scene_time","scene_progress"]);}
    if let Some(sim)=&spec.simulation{
        if sim.initial.keys().any(|name|data.contains_key(name)){return Err("Simulation local cannot shadow a dataset".into());}
        let local=types(&sim.initial);let mut sim_env=numeric_scope(&local,&["sim_tick","sim_dt"]);
        for b in &sim.keyboard{sim_env.insert(b.key.variable().into(),BOOL);}
        updates(&sim.step,&sim_env,&local)?;
        for r in &sim.rules{expect(&r.when,&sim_env,BOOL)?;updates(&r.set,&sim_env,&local)?;}
        if let Some(e)=&sim.stop_when{expect(e,&sim_env,BOOL)?;}
        for b in &sim.keyboard{updates(&b.press,&sim_env,&local)?;}
        for c in &sim.controls{updates(&c.set,&sim_env,&local)?;}
        scoped.extend(sim_env);targets=local;
        for hud in &sim.hud{template(hud,&scoped)?;}
    }
    graphics_nodes(&spec.nodes,&scoped,&targets,data)
}
fn graphics_nodes(nodes:&[crate::graphics_model::SceneNode],scoped:&Types,targets:&Types,data:&Datasets)->Result<(),String>{
    use crate::graphics_model::SceneNode;
    for node in nodes{
        match node{
            SceneNode::Group(g)=>{
                let mut local=scoped.clone();
                if let Some(r)=&g.repeat{
                    let item=element(&infer(&r.each,scoped)?)?;
                    if local.contains_key(&r.alias)||local.contains_key(&r.index_alias){return Err("Scene group local names must be distinct from enclosing variables".into());}
                    local.insert(r.alias.clone(),Kind::Exact(item));local.insert(r.index_alias.clone(),NUM);
                    if let Some(key)=&r.key{if !matches!(infer(key,&local)?,TEXT|NUM){return Err("Scene group key must have text or number type".into());}}
                }
                if g.grid.is_some(){local.insert(crate::graphics_model::CELL_WIDTH.into(),NUM);local.insert(crate::graphics_model::CELL_HEIGHT.into(),NUM);}
                if let Some(e)=&g.translate{points(e,&local)?;}
                for e in g.rotation.iter().chain(g.scale.iter()){expect(e,&local,NUM)?;}
                if let Some(e)=&g.visible{expect(e,&local,BOOL)?;}
                graphics_nodes(&g.nodes,&local,targets,data)?;
            }
            SceneNode::Label(l)=>{
                if let Some(r)=&l.repeat{expect(&r.count,scoped,NUM)?;}
                let t=if l.repeat.is_some(){numeric_scope(scoped,&["shape_index"])}else{scoped.clone()};
                points(&l.at,&t)?;points(&l.size,&t)?;expect(&l.color,&t,TEXT)?;
                if let Some(e)=&l.visible{expect(e,&t,BOOL)?;}
                if let Some(e)=&l.value{infer(e,&t)?;}else if let Some(text)=&l.text{template(text,&t)?;}
            }
            SceneNode::Shape(p)=>{
                if let Some(r)=&p.repeat{expect(&r.count,scoped,NUM)?;}
                let t=if p.repeat.is_some(){numeric_scope(scoped,&["shape_index"])}else{scoped.clone()};
                if let Some(e)=&p.visible{expect(e,&t,BOOL)?;}
                for e in [&p.fill,&p.stroke].into_iter().flatten(){expect(e,&t,TEXT)?;}
                if let Some(e)=&p.rotation{expect(e,&t,NUM)?;}if let Some(e)=&p.scale{expect(e,&t,NUM)?;}
                if let Some(e)=&p.translate{points(e,&t)?;}
                p.geometry.try_for_each_expr(|e|expect(e,&t,NUM))?;
                updates(&p.on_click.values,&t,targets)?;
                for step in &p.on_click.edits{collection_edit(data,&step.dataset,&step.edit,&t)?;}
            }
        }
    }
    Ok(())
}

fn collection_edit(data:&Datasets,name:&str,edit:&CollectionEdit,t:&Types)->Result<(),String>{
    let spec=data.get(name).and_then(|d|d.reactive()).ok_or("Collection action requires a reactive dataset")?;
    let fields=|values:&BTreeMap<String,Expr>,full:bool|->Result<(),String>{
        if values.is_empty()||full&&values.len()!=spec.schema.len(){return Err("Collection action fields do not match schema".into());}
        for (name,value) in values {expect(value,t,schema_kind(spec.schema.get(name).ok_or_else(||format!("Unknown collection field: {name}"))?.clone()))?;}
        Ok(())
    };
    match edit {
        CollectionEdit::Insert{id,values}=>{expect(id,t,TEXT)?;fields(values,true)?;},
        CollectionEdit::Update{id,values}=>{expect(id,t,TEXT)?;fields(values,false)?;},
        CollectionEdit::Remove{id}=>expect(id,t,TEXT)?,
        CollectionEdit::Move{id,before}=>{expect(id,t,TEXT)?;if let Some(before)=before{expect(before,t,TEXT)?;}},
        CollectionEdit::Clear=>{},
    }
    Ok(())
}
fn layout_style(style:&crate::layout_model::BoxStyle,t:&Types)->Result<(),String>{
    for (expr,_,_) in style.numeric_exprs(){expect(expr,t,NUM)?;}
    for expr in style.paint_exprs(){expect(expr,t,TEXT)?;}
    Ok(())
}
fn row_schema(source:&crate::collection::RowSource,t:&Types,data:&Datasets)->Result<crate::collection::Schema,String>{
    match source {
        crate::collection::RowSource::Dataset(name)=>Ok(data.get(name).ok_or("Unknown dataset")?.schema()),
        crate::collection::RowSource::Expression(source)=>source.schema(exact(infer(source.items(),t)?)?),
    }
}
fn walk(n:&Node,t:&Types,state:&Vars,data:&Datasets,path:&str,form:Option<&[crate::dsl::Field]>)->Result<(),String>{
    let inner=||->Result<(),String>{
        use Node::*;
        let child=|ns:&[Node],t:&Types,base:&str|->Result<(),String>{for(i,n)in ns.iter().enumerate(){walk(n,t,state,data,&format!("{base}/{i}"),form)?;}Ok(())};
        let binding=|v:&str,k:Kind|require(lookup(&types(state),v)?,k).map_err(|e|format!("State {v}: {e}"));
        for prop in n.text_props(){match prop{crate::dsl::TextProp::Expression(e)=>expect(e,t,TEXT)?,crate::dsl::TextProp::Template(text)=>template(text,t)?,}}
        match n{
            Text{text,..}|Badge{text,..}|Markdown{text}|Tooltip{text,..}=>template(text,t)?,
            Typography{spec}=>template(&spec.text,t)?,
            RichText{runs}=>for run in runs{template(&run.text,t)?;},
            SegmentBar{spec}=>for segment in &spec.segments{template(&segment.label,t)?;},
            ChoiceCards{spec}=>{template(&spec.title,t)?;template(&spec.description,t)?;if let Some(label)=&spec.submit_label{template(label,t)?;}for opt in &spec.options{template(&opt.title,t)?;template(&opt.description,t)?;}},
            Quiz{spec}=>{template(&spec.title,t)?;for q in &spec.questions{template(&q.prompt,t)?;template(&q.explanation,t)?;for opt in &q.options{template(&opt.title,t)?;template(&opt.description,t)?;}}},
            Button{action:Action::Send{message},..}=>template(message,t)?,
            _=>{}
        }
        for (expr,_,_) in n.numeric_props(){expect(expr,t,NUM)?;}
        for expr in n.domain_props(){expect(expr,t,VECTOR)?;}
        match n{
            Document{children,..}|Column{children,..}|Row{children,..}|Grid{children,..}|Card{children,..}|Section{children,..}|Callout{children,..}|Popover{children,..}|Tooltip{children,..}=>child(children,t,path)?,
            Box{style,children}=>{layout_style(style,t)?;child(children,t,path)?;},
            Form{fields,children,..}=>{for f in fields{if let Some(when)=&f.when{expect(when,t,BOOL).map_err(|e|format!("Form field {} inclusion: {e}",f.name))?;}let k=infer(&f.source,t).map_err(|e|format!("Form field {}: {e}",f.name))?;if f.min.is_some()||f.max.is_some(){require(k.clone(),NUM)?;}for check in &f.checks{expect(&check.valid,t,BOOL).map_err(|e|format!("Form field {} validation: {e}",f.name))?;}
                if !f.row_checks.is_empty(){
                    let item=element(&k)?;let ValueType::Record(schema)=&item else{return Err("Form row checks require a record array".into());};
                    if schema.get("id")!=Some(&ValueType::Text){return Err("Form row checks require a text id field".into());}
                    if t.contains_key("form_row"){return Err("Form row checks cannot shadow form_row".into());}
                    let mut local=t.clone();local.insert("form_row".into(),Kind::Exact(item));
                    for check in &f.row_checks{
                        expect(&check.valid,&local,BOOL)?;
                        match &check.message {crate::dsl::TextProp::Expression(e)=>expect(e,&local,TEXT)?,crate::dsl::TextProp::Template(text)=>template(text,&local)?,}
                    }
                }}for(i,n)in children.iter().enumerate(){walk(n,t,state,data,&format!("{path}/{i}"),Some(fields))?;}},
            FieldFeedback{field,row_id,children}=>{
                let f=form.and_then(|fields|fields.iter().find(|f|&f.name==field)).ok_or_else(||format!("FieldFeedback refers to unknown field in nearest Form: {field}"))?;
                if let Some(id)=row_id {if f.row_checks.is_empty(){return Err("FieldFeedback rowId requires row_checks on the field".into());}expect(id,t,TEXT)?;}
                child(children,t,path)?;
            },
            Tabs{var,tabs,on_change}|Carousel{var,slides:tabs,on_change}=>{binding(var,TEXT)?;change_event(var,on_change,t,state,TEXT,data)?;if let Some(RuntimeValue::Text(v))=state.get(var){if !tabs.iter().any(|a|a.value==*v){return Err(format!("Initial tab not found: {v}"));}}for(i,tab)in tabs.iter().enumerate(){child(&tab.children,t,&format!("{path}/tab{i}"))?;}},
            Disclosure{var,children,on_change,..}=>{binding(var,BOOL)?;change_event(var,on_change,t,state,BOOL,data)?;child(children,t,path)?;},
            LocalScope{state:locals,derived,children}=>{
                if locals.keys().any(|key|t.contains_key(key)){return Err("Local scope cannot shadow an existing variable".into());}
                let mut local=t.clone();local.extend(types(locals));
                for name in crate::data_ui::derived_order_in(local.keys().cloned().collect(),derived)? {let k=infer(&derived[&name],&local)?;local.insert(name,k);}
                let mut writable=state.clone();writable.extend(locals.clone());
                for (i,n) in children.iter().enumerate(){walk(n,&local,&writable,data,&format!("{path}/{i}"),form)?;}
            },
            Repeat{source,alias,filter,children,style}=>{
                if let Some(style)=style{layout_style(style,t)?;}
                let schema=row_schema(source,t,data)?;
                let prefix=crate::data_ui::row_prefix(alias.as_deref())?;
                let mut local=t.clone();
                for (key,k) in std::iter::once(("id".to_owned(),TEXT)).chain(schema.into_iter().map(|(k,v)|(k,schema_kind(v)))) {
                    if local.insert(format!("{prefix}{key}"),k).is_some(){return Err("Repeat alias shadows an outer row field; choose a distinct alias".into());}
                }
                if let Some(f)=filter{expect(f,&local,BOOL)?;}child(children,&local,path)?;
            },
            DataTable{source,columns,..}=>{
                let schema=row_schema(source,t,data)?;
                if columns.iter().any(|c|c.field!="id"&&!schema.contains_key(&c.field)){return Err("Invalid table columns".into());}
            },
            If{condition,then,otherwise}=>{expect(condition,t,BOOL)?;child(then,t,&format!("{path}/then"))?;child(otherwise,t,&format!("{path}/else"))?;},
            Slider{var,min,max,step,on_change,..}=>{binding(var,NUM)?;change_event(var,on_change,t,state,NUM,data)?;if let (Some(RuntimeValue::Num(v)),Some(range))=(state.get(var),crate::numeric_prop::SliderRange::constant(min,max,step)?){if !range.contains(*v){return Err(format!("Initial slider {var} outside range"));}}},
            Checkbox{var,on_change,..}|Switch{var,on_change,..}=>{binding(var,BOOL)?;change_event(var,on_change,t,state,BOOL,data)?;},Input{var,on_change,..}=>{binding(var,TEXT)?;change_event(var,on_change,t,state,TEXT,data)?;},
            Select{var,options,on_change,..}|Radio{var,options,on_change,..}=>{
                binding(var,TEXT)?;change_event(var,on_change,t,state,TEXT,data)?;
                if let Some(e)=options.expression(){crate::visual_items::ProjectionKind::Choice.validate_type(&exact(infer(e,t)?)?)?;}
                else if let Some(RuntimeValue::Text(v))=state.get(var){if !options.literal().iter().any(|o|o.value()==v){return Err(format!("Initial choice not found: {v}"));}}
            },
            Button{action,disabled,..}=>{if let Some(e)=disabled{expect(e,t,BOOL)?;}match action{Action::Set{var,value}=>updates([(var,value)],t,&types(state))?,Action::Batch{values}=>updates(values,t,&types(state))?,Action::EditCollection{dataset,edit}=>collection_edit(data,dataset,edit,t)?,Action::Transaction{values,edits}=>{updates(values,t,&types(state))?;for step in edits{collection_edit(data,&step.dataset,&step.edit,t)?;}},_=>{}}},
            Value{value,..}|ComputedText{value,..}=>{infer(value,t)?;},Metrics{items}=>{
                if let Some(e)=items.expression(){crate::visual_items::ProjectionKind::Metric.validate_type(&exact(infer(e,t)?)?)?;}
                for m in items.literal(){infer(&m.value,t)?;}
            },
            Bars{items,..}|Donut{items,..}=>{
                if let Some(e)=items.expression(){crate::visual_items::ProjectionKind::Bar.validate_type(&exact(infer(e,t)?)?)?;}
                for b in items.literal(){expect(&b.value,t,NUM)?;}
            },
            Waterfall{items,..}=>for b in items{expect(&b.value,t,NUM)?;},
            LineChart{labels,series,..}=>{
                if let Some(e)=labels.expression(){expect(e,t,Kind::Exact(ValueType::array(ValueType::Text)))?;}
                if let Some(e)=series.expression(){crate::visual_items::ProjectionKind::Series.validate_type(&exact(infer(e,t)?)?)?;}
                for s in series.literal(){expect(&s.values,t,VECTOR)?;}
            },
            Benchmark{spec}=>for row in &spec.rows{expect(&row.baseline,t,NUM)?;expect(&row.candidate,t,NUM)?;},
            SegmentBar{spec}=>for segment in &spec.segments{expect(&segment.value,t,NUM)?;},
            Table{rows,..}=>for row in rows{for e in row{infer(e,t)?;}},Progress{value,..}=>expect(value,t,NUM)?,
            Plot{series,..}=>{let local=numeric_scope(t,&["x"]);for s in series{expect(&s.value,&local,NUM)?;if let Some([a,b])=&s.band{expect(a,&local,NUM)?;expect(b,&local,NUM)?;}}},
            Parametric{series,..}=>{let local=numeric_scope(t,&["t"]);for s in series{expect(&s.x,&local,NUM)?;expect(&s.y,&local,NUM)?;}},
            Heatmap{value,..}=>expect(value,&numeric_scope(t,&["x","y"]),NUM)?,
            Surface3d{spec}=>{expect(&spec.value,&numeric_scope(t,&["x","y"]),NUM)?;expect(&spec.azimuth,t,NUM)?;expect(&spec.elevation,t,NUM)?;},
            Graphics{spec}=>graphics(spec,t,&types(state),data)?,
            Scene{marks,..}=>for m in marks{match m{Mark::Line{from,to,..}=>{points(from,t)?;points(to,t)?;},Mark::Rect{at,size,..}=>{points(at,t)?;points(size,t)?;},Mark::Circle{center,radius,..}=>{points(center,t)?;expect(radius,t,NUM)?;},Mark::Polyline{points:ps,..}=>for p in ps{points(p,t)?;}}},
            _=>{}
        }
        Ok(())
    };
    inner().map_err(|e|if e.starts_with("root/"){e}else{format!("{path}: {e}")})
}
pub fn validate(root:&Node)->Result<(),String>{
    let empty=Vars::new();let no_data=Datasets::new();
    let (state,data,env)=if let Node::Document{state,derived,datasets,..}=root{
        let mut env=types(state);
        for (name,dataset) in datasets {env.insert(name.clone(),Kind::Dataset(dataset.expression_type(),Default::default()));}
        for name in crate::data_ui::derived_order_in(crate::data_ui::document_names(state,datasets)?,derived)?{let k=infer(&derived[&name],&env).map_err(|e|format!("derived.{name}: {e}"))?;env.insert(name,k);}
        (state,datasets,env)
    }else{(&empty,&no_data,Types::new())};
    walk(root,&env,state,data,"root",None)?;
    if let Node::Document{dataset_reads,..}=root {
        let reads=env.iter().filter_map(|(name,kind)|match kind{Kind::Dataset(_,read) if read.get()=>Some(name.clone()),_=>None}).collect();
        let _=dataset_reads.set(reads);
    }
    Ok(())
}
#[cfg(test)]mod tests{use crate::dsl::parse;
#[test]fn practical_compiler_diagnostics(){for src in [r#"{"type":"value","label":"X","value":{"var":"missing"}}"#,r#"{"type":"document","state":{"n":false},"children":[{"type":"slider","var":"n","label":"N","min":0,"max":5}]}"#,r#"{"type":"plot","title":"X","domain":[0,1],"series":[{"name":"X","value":{"op":"sin","args":["text"]}}]}"#,r#"{"type":"document","state":{"x":1},"children":[{"type":"button","label":"X","action":{"kind":"set","var":"x","value":false}}]}"#]{assert!(parse(src).is_err(),"{src}");}}
#[test]fn valid_scoped_expressions(){assert!(parse(r#"{"type":"plot","title":"X","domain":[0,1],"series":[{"name":"X","value":{"op":"sin","args":[{"var":"x"}]}}]}"#).is_ok());assert!(parse(r#"{"type":"document","datasets":{"rows":[{"id":"a","values":{"x":1}}]},"children":[{"type":"repeat","dataset":"rows","children":[{"type":"value","label":"X","value":{"var":"item_x"}}]}]}"#).is_ok());}
}
