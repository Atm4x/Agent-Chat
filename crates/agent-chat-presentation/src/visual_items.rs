//! Checked item projections, independent of the UI backend.
use crate::environment::VarRead;
use crate::dsl::{Bar, ChoiceItem, ChoiceList, ItemList, Metric, RuntimeValue, Series, TextList, TextTone, Vars};
use crate::runtime_value::ValueType;
#[cfg(any(feature="desktop",test))]
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy)]
pub enum ProjectionKind { Metric, Bar, Series, Choice }
impl ProjectionKind {
    pub fn validate_type(self, ty: &ValueType) -> Result<(), String> {
        let Some(ValueType::Record(fields)) = ty.element() else {
            return Err("Visual item expression requires an array of records".into());
        };
        let require = |name: &str, ty: ValueType| {
            if fields.get(name) == Some(&ty) { Ok(()) }
            else { Err(format!("Visual item field {name} requires {ty:?}")) }
        };
        match self {
            Self::Metric => {
                require("label", ValueType::Text)?;
                if !fields.contains_key("value") { return Err("Metric requires a value field".into()); }
                for name in ["unit", "tone"] {
                    if fields.contains_key(name) { require(name, ValueType::Text)?; }
                }
            }
            Self::Bar => { require("label", ValueType::Text)?; require("value", ValueType::Number)?; }
            Self::Series => { require("name", ValueType::Text)?; require("values", ValueType::NumberVector)?; }
            Self::Choice => {
                require("value", ValueType::Text)?;
                require("label", ValueType::Text)?;
                if fields.contains_key("description") { require("description", ValueType::Text)?; }
            }
        }
        if matches!(self, Self::Bar | Self::Series) {
            for name in ["id", "color"] {
                if fields.contains_key(name) { require(name, ValueType::Text)?; }
            }
        }
        Ok(())
    }
}

fn project<T, R>(items: &ItemList<T>, vars:&dyn VarRead, max: usize, kind: ProjectionKind,
    literal: impl Fn(&T) -> Result<R, String>, record: impl Fn(&Vars) -> Result<R, String>,
) -> Result<Vec<R>, String> {
    match items {
        ItemList::Items(items) => items.iter().map(literal).collect(),
        ItemList::Expression(expr) => {
            let value = expr.eval(vars)?;
            kind.validate_type(&ValueType::of(&value))?;
            let count = value.array_len().ok_or("Expected visual item array")?;
            if count > max { return Err(format!("Visual item limit ({max}) exceeded")); }
            (0..count).map(|i| {
                let item = value.array_at(i).ok_or("Missing visual item")?;
                record(item.fields().ok_or("Expected visual item record")?)
            }).collect()
        }
    }
}

fn text(fields: &Vars, name: &str) -> Result<String, String> {
    match fields.get(name) {
        Some(RuntimeValue::Text(s)) if s.len() <= 16384 => Ok(s.clone()),
        _ => Err(format!("Expected bounded text field {name}")),
    }
}
fn field<'a>(fields: &'a Vars, name: &str) -> Result<&'a RuntimeValue, String> {
    fields.get(name).ok_or_else(|| format!("Missing visual item field {name}"))
}
fn number(value: &RuntimeValue) -> Result<f64, String> {
    value.num().filter(|n| n.is_finite()).ok_or("Expected finite numeric item".into())
}
fn text_budget<'a>(strings: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    if strings.into_iter().map(str::len).sum::<usize>() > 16384 {
        Err("Visual item text budget exceeded".into())
    } else { Ok(()) }
}

#[derive(Debug)]
pub struct MetricData { pub label: String, pub value: String, pub unit: String, pub tone: Option<TextTone> }
pub fn metrics(items: &ItemList<Metric>, vars:&dyn VarRead) -> Result<Vec<MetricData>, String> {
    let rows = project(items, vars, 12, ProjectionKind::Metric,
        |m| Ok(MetricData { label: m.label.resolve(vars)?, value: m.value.eval(vars)?.display(), unit: m.unit.clone(), tone: m.tone }),
        |r| Ok(MetricData {
            label: text(r, "label")?, value: field(r, "value")?.display(),
            unit: if r.contains_key("unit") { text(r, "unit")? } else { String::new() },
            tone: if r.contains_key("tone") {
                Some(serde_json::from_value(serde_json::Value::String(text(r, "tone")?))
                    .map_err(|_| "Unknown metric tone")?)
            } else { None },
        }))?;
    if items.expression().is_some() { text_budget(rows.iter().flat_map(|r| [r.label.as_str(), r.value.as_str(), r.unit.as_str()]))?; }
    Ok(rows)
}

const KEYED_PALETTE: [&str; 12] = [
    "#78b6fa", "#62d1b3", "#f4b76f", "#ec8590", "#b3a5e8", "#b3c9d9",
    "#77c5e1", "#b0c479", "#e4a0cf", "#e4ce71", "#96aaf0", "#d7a38b",
];
fn keyed_color(id: &str) -> &'static str {
    let hash = id.bytes().fold(0xcbf29ce484222325u64, |h,b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    KEYED_PALETTE[(hash % KEYED_PALETTE.len() as u64) as usize]
}
pub fn validate_chart_metadata<'a>(items: impl IntoIterator<Item=(Option<&'a str>,Option<&'a str>)>) -> Result<(),String> {
    let mut ids = std::collections::BTreeSet::new();
    for (id,color) in items {
        if let Some(id) = id {
            if id.trim().is_empty() || id.len()>1024 || !ids.insert(id) {
                return Err("Chart IDs must be unique, nonempty, and at most 1024 bytes".into());
            }
        }
        if let Some(color)=color {
            if !color.strip_prefix('#').is_some_and(|s| matches!(s.len(),3|6) && s.bytes().all(|b|b.is_ascii_hexdigit())) {
                return Err("Chart color must be an opaque #RGB or #RRGGBB color".into());
            }
        }
    }
    Ok(())
}
fn optional_text(fields: &Vars, name: &str) -> Result<Option<String>,String> {
    fields.contains_key(name).then(||text(fields,name)).transpose()
}
#[derive(Clone, Debug, PartialEq)]
pub struct ChartItem<T> {
    pub name: String,
    pub value: T,
    pub id: Option<String>,
    pub color: Option<String>,
}
impl<T> ChartItem<T> {
    fn new(name: String, value:T, id:Option<String>, color:Option<String>) -> Self {
        Self{name,value,id,color}
    }
    #[cfg(feature="desktop")]
    pub fn ink(&self, fallback: rune::Color) -> rune::Color {
        self.color.as_deref().map(crate::c).unwrap_or(fallback)
    }
}
fn finish_chart_items<T>(mut rows: Vec<ChartItem<T>>, dynamic: bool) -> Result<Vec<ChartItem<T>>,String> {
    validate_chart_metadata(rows.iter().map(|r|(r.id.as_deref(),r.color.as_deref())))?;
    if dynamic {
        text_budget(rows.iter().flat_map(|r| [r.name.as_str(),r.id.as_deref().unwrap_or(""),r.color.as_deref().unwrap_or("")]))?;
    }
    for row in &mut rows {
        if row.color.is_none() {
            if let Some(identity)=row.id.as_deref().or(dynamic.then_some(row.name.as_str())) {
                row.color=Some(keyed_color(identity).into());
            }
        }
    }
    Ok(rows)
}
pub fn bars(items: &ItemList<Bar>, vars:&dyn VarRead, max: usize) -> Result<Vec<ChartItem<f64>>, String> {
    let rows = project(items, vars, max, ProjectionKind::Bar,
        |b| Ok(ChartItem::new(b.label.resolve(vars)?, number(&b.value.eval(vars)?)?, b.id.clone(), b.color.clone())),
        |r| Ok(ChartItem::new(text(r, "label")?, number(field(r, "value")?)?, optional_text(r,"id")?, optional_text(r,"color")?)))?;
    finish_chart_items(rows, items.expression().is_some())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceData { pub value: String, pub label: String, pub description: String }
#[derive(Debug, PartialEq, Eq)]
pub struct ChoiceProjection {
    pub items: Vec<ChoiceData>,
    pub selected: Option<usize>,
}
impl ChoiceProjection {
    pub fn resolve(options: &ChoiceList, vars:&dyn VarRead, max: usize, selected: &str) -> Result<Self, String> {
        let items = project(options, vars, max, ProjectionKind::Choice,
            |c| match c {
                ChoiceItem::Text(s) => Ok(ChoiceData { value: s.clone(), label: s.clone(), description: String::new() }),
                ChoiceItem::Record(c) => Ok(ChoiceData { value: c.value.clone(), label: c.label.resolve(vars)?, description: c.description.resolve(vars)? }),
            },
            |r| Ok(ChoiceData { value: text(r, "value")?, label: text(r, "label")?,
                description: if r.contains_key("description") { text(r, "description")? } else { String::new() },
            }))?;
        let mut ids = std::collections::BTreeSet::new();
        for item in &items {
            if item.value.is_empty() || item.value.len() > 1024 || !ids.insert(item.value.as_str()) || item.label.trim().is_empty() {
                return Err("Choice values must be unique, nonempty, and at most 1024 bytes; labels must be nonempty".into());
            }
        }
        if options.expression().is_some() {
            text_budget(items.iter().flat_map(|r| [r.value.as_str(), r.label.as_str(), r.description.as_str()]))?;
        }
        let selected = items.iter().position(|o| o.value == selected);
        Ok(Self { items, selected })
    }
    pub fn require_available(&self, value: &str) -> Result<(), String> {
        if self.items.iter().any(|o| o.value == value) { Ok(()) }
        else { Err("Choice is no longer available".into()) }
    }
}

#[derive(Debug, PartialEq)]
pub struct LineData {
    pub labels: Vec<String>,
    pub series: Vec<ChartItem<Vec<f32>>>,
}
impl LineData {
    pub fn resolve(labels: &TextList, series: &ItemList<Series>, vars:&dyn VarRead) -> Result<Self, String> {
        let labels = labels.resolve(vars)?;
        let checked = |name: String, values: &RuntimeValue, id, color| {
            let values = values.vector().ok_or("Line chart requires a numeric vector")?;
            if values.len() != labels.len() {
                return Err("Line chart labels and values must have equal lengths".into());
            }
            Ok(ChartItem::new(name, values.iter().map(|n| *n as f32).collect::<Vec<_>>(), id, color))
        };
        let dynamic = series.expression().is_some();
        let series = project(series, vars, 6, ProjectionKind::Series,
            |s| checked(s.name.resolve(vars)?, &s.values.eval(vars)?, s.id.clone(), s.color.clone()),
            |r| checked(text(r, "name")?, field(r, "values")?, optional_text(r,"id")?, optional_text(r,"color")?))?;
        let series=finish_chart_items(series,dynamic)?;
        Ok(Self { labels, series })
    }
}

/// Transient chart inspection is valid only for the projection that emitted it.
#[cfg(any(feature="desktop",test))]
#[derive(Clone, Copy, Debug)]
pub struct HoverSample { pub projection: Option<u64>, pub index: usize }
#[cfg(any(feature="desktop",test))]
impl HoverSample {
    pub fn index_for(self, projection: Option<u64>) -> Option<usize> {
        (self.projection == projection).then_some(self.index)
    }
}
#[cfg(any(feature="desktop",test))]
pub fn bar_revision(rows: &[ChartItem<f64>]) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    rows.len().hash(&mut hash);
    for row in rows { row.name.hash(&mut hash); row.id.hash(&mut hash); row.color.hash(&mut hash); row.value.to_bits().hash(&mut hash); }
    hash.finish()
}
#[cfg(any(feature="desktop",test))]
impl LineData {
    pub fn revision(&self) -> u64 {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.labels.hash(&mut hash);
        self.series.len().hash(&mut hash);
        for row in &self.series {
            row.name.hash(&mut hash); row.id.hash(&mut hash); row.color.hash(&mut hash); row.value.len().hash(&mut hash);
            for v in &row.value { v.to_bits().hash(&mut hash); }
        }
        hash.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsl::{Node, RuntimeValue, parse};
    fn project(root: &Node, vars:&dyn VarRead) -> Result<LineData, String> {
        let Node::Document { children, .. } = root else { panic!("expected document") };
        let Node::LineChart { labels, series, .. } = &children[0] else { panic!("expected line chart") };
        LineData::resolve(labels, series, vars)
    }
    #[test]
    fn filtered_chart_parity_and_empty_projection() {
        let json = r#"{"type":"document","state":{"threshold":20,"runs":[{"record":{"name":"Baseline","ms":12}},{"record":{"name":"Candidate","ms":8}}],"caption":"Latency"},"derived":{"visible":{"each":"sort_by","input":{"each":"filter","input":{"var":"runs"},"params":["r"],"body":{"op":"le","args":[{"op":"field","args":[{"bound":"r"},"ms"]},{"var":"threshold"}]}},"params":["r"],"body":{"op":"field","args":[{"bound":"r"},"ms"]}}},"children":[{"type":"line_chart","title":"Comparison","labels":{"each":"map","input":{"var":"visible"},"params":["r"],"body":{"op":"field","args":[{"bound":"r"},"name"]}},"series":[{"name":{"var":"caption"},"values":{"each":"map","input":{"var":"visible"},"params":["r"],"body":{"op":"field","args":[{"bound":"r"},"ms"]}}}]}]}"#;
        let jsx = r#"state threshold=20; state runs=[record({name:'Baseline',ms:12}),record({name:'Candidate',ms:8})]; state caption='Latency'; derive visible=sort_by(filter(runs,r=>r.ms<=threshold),r=>r.ms); <LineChart title='Comparison' labels={map(visible,r=>r.name)} series={[{name:caption,values:map(visible,r=>r.ms)}]}/>"#;
        let root=parse(jsx).unwrap();
        let Node::Document { state, derived, .. }=&root else {panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        for (threshold, expected) in [(20.,vec!["Candidate","Baseline"]),(10.,vec!["Candidate"]),(0.,vec![])] {
            let mut vars=state.clone();vars.insert("threshold".into(),RuntimeValue::Num(threshold));
            let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");
            let result=project(&root,&vars).unwrap();assert_eq!(result.labels,expected);
            assert_eq!(result.series[0].name,"Latency");assert_eq!(result.series[0].value.len(),expected.len());
            assert_eq!(result,project(&parse(json).unwrap(),&vars).unwrap());
        }
        assert_eq!(format!("{root:?}"),format!("{:?}",parse(json).unwrap()));
    }
    #[test]
    fn chart_type_and_shape_checks() {
        for src in [
            "state a=[1,2]; <LineChart title='Bad' labels={a} series={[{name:'Series',values:a}]}/>",
            "state a=[1,2]; <LineChart title='Bad' labels={['A','B']} series={[{name:1,values:a}]}/>",
            "<LineChart title='Bad' labels={['A','B']} series={[{name:'Series',values:[1]}]}/>",
            "<Metrics items={[{label:123,value:1}]}/>",
            "<LineChart title='Bad' labels={['A',1]} series={[{name:'Series',values:[1,2]}]}/>",
        ] {assert!(parse(src).is_err(),"{src}");}
        let root=parse("state labels=['A']; state values=[1,2]; <LineChart title='Bad length' labels={labels} series={[{name:'Series',values:values}]}/>").unwrap();
        let Node::Document{state,..}=&root else{panic!()};
        assert!(project(&root,state).unwrap_err().contains("equal lengths"));
        let root=parse("state caption='A'; <LineChart title='Mixed' labels={[caption,'B']} series={[{name:'Series',values:[1,2]}]}/>").unwrap();
        let Node::Document{state,..}=&root else{panic!()};
        assert_eq!(project(&root,state).unwrap().labels,["A","B"]);
    }
    #[test]
    fn dynamic_item_lists_share_frontends_and_projection() {
        let jsx=parse(include_str!("../../../tests/fixtures/v60_items.jsx")).unwrap();
        let json=parse(include_str!("../../../tests/fixtures/v60_items.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,derived,children,..}=&jsx else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Metrics{items:metric_items}=&children[2]else{panic!()};
        let Node::Bars{items:bar_items,..}=&children[3]else{panic!()};
        let Node::Donut{items:slices,..}=&children[4]else{panic!()};
        let Node::LineChart{labels,series,..}=&children[5]else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        for (limit, expected) in [(20.,vec!["Optimized","Candidate","Baseline"]),(6.,vec!["Optimized"]),(0.,vec![]),(20.,vec!["Optimized","Candidate","Baseline"])] {
            let mut vars=state.clone();vars.insert("threshold".into(),RuntimeValue::Num(limit));
            let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");
            let projected=metrics(metric_items,&vars).unwrap();
            assert_eq!(projected.iter().map(|m|m.label.as_str()).collect::<Vec<_>>(),expected);
            assert!(projected.iter().all(|m|m.unit=="ms"));
            let bars=bars(bar_items,&vars,32).unwrap();
            assert_eq!(bars.iter().map(|r|r.name.as_str()).collect::<Vec<_>>(),expected);
            assert_eq!(bars,super::bars(slices,&vars,8).unwrap());
            let line=LineData::resolve(labels,series,&vars).unwrap();
            assert_eq!(line.series.iter().map(|r|r.name.as_str()).collect::<Vec<_>>(),expected);
            assert!(line.series.iter().all(|r|r.value.len()==3));
        }
    }
    #[test]
    fn dynamic_item_schema_and_runtime_bounds() {
        for src in [
            "state rows=[1];<Metrics items={rows}/>",
            "state rows=[record({label:'A',value:'text'})];<Bars title='Bad' items={rows}/>",
            "state rows=[record({label:1,value:2})];<Donut title='Bad' items={rows}/>",
            "state rows=[record({name:'A',values:['bad']})];<LineChart title='Bad' labels={['A']} series={rows}/>",
            "state rows=[record({label:'A',value:2,unit:3})];<Metrics items={rows}/>",
        ] {assert!(parse(src).is_err(),"{src}");}
        let root=parse("state rows=[record({label:'{{literal}}',value:1,tone:'success'})];<Metrics items={rows}/>").unwrap();
        let Node::Document{state,children,..}=root else{panic!()};
        let Node::Metrics{items}=&children[0]else{panic!()};
        let data=metrics(items,&state).unwrap();assert_eq!(data[0].label,"{{literal}}");assert!(matches!(data[0].tone,Some(TextTone::Success)));
        let row=state["rows"].array_at(0).unwrap();let ty=ValueType::of(&row);
        let mut vars=state.clone();
        vars.insert("rows".into(),RuntimeValue::array(Some(ty.clone()),vec![row;13]).unwrap());
        assert!(metrics(items,&vars).unwrap_err().contains("limit (12)"));
        vars.insert("rows".into(),RuntimeValue::array(Some(ty),vec![]).unwrap());assert!(metrics(items,&vars).unwrap().is_empty());
        let root=parse("state rows=[record({name:'A',values:[1]})];<LineChart title='Bad' labels={['A','B']} series={rows}/>").unwrap();
        let Node::Document{state,..}=&root else{panic!()};assert!(project(&root,state).unwrap_err().contains("equal lengths"));
    }

    #[test]
    fn dynamic_choices_share_frontends_and_preserve_identity() {
        let jsx=parse(include_str!("../../../tests/fixtures/v61_choices.jsx")).unwrap();
        let json=parse(include_str!("../../../tests/fixtures/v61_choices.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,derived,children,..}=&jsx else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Radio{options:radio,..}=&children[1]else{panic!()};
        let Node::Select{options:select,..}=&children[2]else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        for (limit,reverse,ids,selected) in [
            (20.,false,vec!["c","b","a"],Some(2)),
            (20.,true,vec!["a","b","c"],Some(0)),
            (8.,true,vec!["b","c"],None),
            (0.,true,vec![],None),
            (20.,false,vec!["c","b","a"],Some(2)),
        ] {
            let mut vars=state.clone();vars.insert("threshold".into(),RuntimeValue::Num(limit));vars.insert("reverse".into(),RuntimeValue::Bool(reverse));
            let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");
            let projection=ChoiceProjection::resolve(radio,&vars,8,"a").unwrap();
            assert_eq!(projection.items.iter().map(|o|o.value.as_str()).collect::<Vec<_>>(),ids);
            assert_eq!(projection.selected,selected);
            assert_eq!(projection.require_available("a").is_ok(),selected.is_some());
            assert_eq!(projection,ChoiceProjection::resolve(select,&vars,6,"a").unwrap());
            assert_eq!(vars["selected"],RuntimeValue::Text("a".into()));
        }
    }
    #[test]
    fn dynamic_choice_schema_limits_and_legacy_options() {
        for src in [
            "state picked='';state rows=[1];<Radio bind={picked} label='Pick' options={rows}/>",
            "state picked='';state rows=[record({label:'A',value:1})];<Select bind={picked} label='Pick' options={rows}/>",
            "state picked='';state rows=[record({label:1,value:'a'})];<Radio bind={picked} label='Pick' options={rows}/>",
            "state picked='';state rows=[record({label:'A',value:'a',description:1})];<Select bind={picked} label='Pick' options={rows}/>",
            "state picked='a';<Select bind={picked} label='Pick' options={['a','a']}/>",
        ]{assert!(parse(src).is_err(),"{src}");}
        let root=parse("state picked='a';state rows=[record({label:'{{literal}}',value:'a'})];<Select bind={picked} label='Pick' options={rows}/>").unwrap();
        let Node::Document{state,children,..}=root else{panic!()};let Node::Select{options,..}=&children[0]else{panic!()};
        let projection=ChoiceProjection::resolve(options,&state,6,"a").unwrap();assert_eq!(projection.items[0].label,"{{literal}}");
        let row=state["rows"].array_at(0).unwrap();let ty=ValueType::of(&row);let mut vars=state.clone();
        vars.insert("rows".into(),RuntimeValue::array(Some(ty.clone()),vec![row.clone();7]).unwrap());assert!(ChoiceProjection::resolve(options,&vars,6,"a").unwrap_err().contains("limit (6)"));
        vars.insert("rows".into(),RuntimeValue::array(Some(ty.clone()),vec![row;2]).unwrap());assert!(ChoiceProjection::resolve(options,&vars,6,"a").unwrap_err().contains("unique"));
        vars.insert("rows".into(),RuntimeValue::array(Some(ty),vec![]).unwrap());assert!(ChoiceProjection::resolve(options,&vars,6,"a").unwrap().items.is_empty());
        for src in [
            "state picked='a';<Select bind={picked} label='Pick' options={['a','b']}/>",
            "state picked='a';<Radio bind={picked} label='Pick' options={[{label:'A',value:'a',description:'First'},{label:'B',value:'b'}]}/>",
            "state picked='a';<Select bind={picked} label='Pick' options={[{label:'A',value:'a'},{label:'B',value:'b'}]}/>",
        ]{assert!(parse(src).is_ok(),"{src}");}
    }

    #[test]
    fn chart_colors_follow_identity_across_frontends_and_filters() {
        let jsx=parse(include_str!("../../../tests/fixtures/v63_colors.jsx")).unwrap();
        let json=parse(include_str!("../../../tests/fixtures/v63_colors.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let Node::Document{state,derived,children,..}=&jsx else{panic!()};
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Bars{items,..}=&children[2]else{panic!()};
        let Node::Donut{items:slices,..}=&children[3]else{panic!()};
        let Node::LineChart{labels,series,..}=&children[4]else{panic!()};
        let plan=crate::data_ui::DerivedPlan::compile(state,derived).unwrap();
        let mut baseline=std::collections::BTreeMap::new();
        for (limit,reverse,expected) in [(20.,false,vec!["optimized","candidate","baseline"]),(20.,true,vec!["baseline","candidate","optimized"]),(6.,true,vec!["optimized"]),(0.,false,vec![]),(20.,false,vec!["optimized","candidate","baseline"])] {
            let mut vars=state.clone();vars.insert("threshold".into(),RuntimeValue::Num(limit));vars.insert("reverse".into(),RuntimeValue::Bool(reverse));
            let (vars,err)=crate::data_ui::DerivedCache::default().evaluate(vars,&plan);assert!(err.is_empty(),"{err:?}");
            let data=bars(items,&vars,32).unwrap();
            assert_eq!(data.iter().map(|r|r.id.as_deref().unwrap()).collect::<Vec<_>>(),expected);
            assert_eq!(data,bars(slices,&vars,8).unwrap());
            let line=LineData::resolve(labels,series,&vars).unwrap();
            for (row,line) in data.iter().zip(&line.series){
                assert_eq!(row.id,line.id);assert_eq!(row.color,line.color);
                let c=baseline.entry(row.id.clone()).or_insert_with(||row.color.clone());assert_eq!(c,&row.color);
            }
        }
        let a=finish_chart_items(vec![ChartItem::new("Before".into(),1.,Some("a".into()),None)],true).unwrap();
        let b=finish_chart_items(vec![ChartItem::new("After".into(),2.,Some("a".into()),None)],true).unwrap();
        assert_eq!(a[0].color,b[0].color);assert_ne!(bar_revision(&a),bar_revision(&b));
        let explicit=finish_chart_items(vec![ChartItem::new("A".into(),1.,Some("a".into()),Some("#aabbcc".into()))],true).unwrap();
        assert_eq!(explicit[0].color.as_deref(),Some("#aabbcc"));
    }
    #[test]
    fn chart_metadata_checks_types_duplicates_and_legacy_behavior() {
        for src in [
            "ui;<Bars title='Bad' items={[{label:'A',value:1,id:'a'},{label:'B',value:2,id:'a'}]}/>",
            "ui;<Donut title='Bad' items={[{label:'A',value:1,color:'red'}]}/>",
            "ui;<LineChart title='Bad' labels={['T']} series={[{name:'A',values:[1],id:''}]}/>",
            "state r=[record({label:'A',value:1,id:2})];<Bars title='Bad' items={r}/>",
            "state r=[record({name:'A',values:[1],color:true})];<LineChart title='Bad' labels={['T']} series={r}/>",
        ] {assert!(parse(src).is_err(),"Accepted {src}");}
        let root=parse("state r=[record({label:'A',value:1,id:'a'}),record({label:'B',value:2,id:'a'})];<Bars title='Bad' items={r}/>").unwrap();
        let Node::Document{state,children,..}=&root else{panic!()};let Node::Bars{items,..}=&children[0]else{panic!()};assert!(bars(items,state,32).unwrap_err().contains("unique"));
        let root=parse("ui;<Bars title='Legacy' items={[{label:'A',value:1},{label:'A',value:2}]}/>").unwrap();
        let Node::Bars{items,..}=&root else{panic!()};assert!(bars(items,&Vars::new(),32).unwrap().iter().all(|r|r.color.is_none()));
        let root=parse("ui;<Bars title='Keyed' items={[{label:'A',value:1,id:'a',color:'#abcdef'}]}/>").unwrap();
        let Node::Bars{items,..}=&root else{panic!()};assert_eq!(bars(items,&Vars::new(),32).unwrap()[0].color.as_deref(),Some("#abcdef"));
        let root=parse("state r=[record({label:'A',value:1,color:'invalid'})];<Donut title='Bad' items={r}/>").unwrap();
        let Node::Document{state,children,..}=&root else{panic!()};let Node::Donut{items,..}=&children[0]else{panic!()};assert!(bars(items,state,8).unwrap_err().contains("opaque"));
    }

    #[test]
    fn hover_samples_do_not_cross_changed_projections() {
        let mut rows=vec![ChartItem::new("A".into(),1.,None,None),ChartItem::new("B".into(),2.,None,None)];
        let stamp=bar_revision(&rows);
        let old=HoverSample{projection:Some(stamp),index:0};
        assert_eq!(old.index_for(Some(stamp)),Some(0));
        rows.swap(0,1);assert_eq!(old.index_for(Some(bar_revision(&rows))),None);
        rows.swap(0,1);rows[0].value=3.;assert_eq!(old.index_for(Some(bar_revision(&rows))),None);
        let mut line=LineData{labels:vec!["T".into()],series:vec![ChartItem::new("A".into(),vec![1.],None,None)]};
        let old=HoverSample{projection:Some(line.revision()),index:0};
        line.series.push(ChartItem::new("B".into(),vec![2.],None,None));assert_eq!(old.index_for(Some(line.revision())),None);
    }

}
