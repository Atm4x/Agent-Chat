use crate::environment::VarRead;
use crate::dsl::{DataRow, Expr, RuntimeValue, Vars};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_ROWS: usize = 80;
pub const MAX_TOTAL_ROWS: usize = 160;
pub const MAX_REPEAT_ROWS: usize = 12;
pub const MAX_STATE_BYTES: usize = 16 * 1024;

pub use crate::runtime_value::ValueType;
pub type Schema = BTreeMap<String, ValueType>;
pub type CollectionOverrides = BTreeMap<String, RowSnapshot>;

#[derive(Clone, Deserialize, Serialize)]
#[serde(transparent)]
pub struct RowSnapshot(Arc<RowStorage>);

fn next_snapshot_id() -> u64 {
    static NEXT:AtomicU64=AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed,Ordering::Relaxed,|id|id.checked_add(1)).expect("row snapshot identity exhausted")
}

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
struct RowStorage {
    rows: Vec<DataRow>,
    #[serde(skip,default="next_snapshot_id")] identity:u64,
    #[serde(skip)] inferred_schema: OnceLock<Schema>,
    #[serde(skip)] read: Mutex<Option<CachedRead>>,
    #[cfg(any(test, feature="test-support"))] #[serde(skip)] validations: std::sync::atomic::AtomicUsize,
    #[cfg(any(test, feature="test-support"))] #[serde(skip)] projections: std::sync::atomic::AtomicUsize,
}
struct CachedRead {
    schema: Schema,
    capacity: usize,
    validation: Result<(), String>,
    projection: Option<Result<RuntimeValue, String>>,
}
impl std::fmt::Debug for RowSnapshot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.rows.fmt(f) }
}
impl Default for RowSnapshot {
    fn default() -> Self { Vec::new().into() }
}
impl From<Vec<DataRow>> for RowSnapshot {
    fn from(rows: Vec<DataRow>) -> Self {
        Self(Arc::new(RowStorage {
            rows, identity:next_snapshot_id(), inferred_schema: OnceLock::new(), read: Mutex::new(None),
            #[cfg(any(test, feature="test-support"))] validations: Default::default(),
            #[cfg(any(test, feature="test-support"))] projections: Default::default(),
        }))
    }
}
impl std::ops::Deref for RowSnapshot {
    type Target = [DataRow];
    fn deref(&self) -> &[DataRow] { &self.0.rows }
}
impl PartialEq for RowSnapshot {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || rows_same_bits(self, other)
    }
}
impl RowSnapshot {
    pub fn as_slice(&self) -> &[DataRow] { self }
    #[cfg(any(feature="desktop",test))]
    pub fn identity(&self)->u64{self.0.identity}
    fn inferred_schema(&self) -> &Schema {
        self.0.inferred_schema.get_or_init(|| self.first().map(|row| row.values.iter().map(|(key,value)| (key.clone(),ValueType::of(value))).collect()).unwrap_or_default())
    }
    fn read<R>(&self, schema: &Schema, capacity: usize, f: impl FnOnce(&mut CachedRead) -> R) -> R {
        let mut read = self.0.read.lock().unwrap();
        if !read.as_ref().is_some_and(|r| r.capacity == capacity && &r.schema == schema) {
            #[cfg(any(test, feature="test-support"))] self.0.validations.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            *read = Some(CachedRead { schema: schema.clone(), capacity, validation: validate_rows(self, schema, capacity), projection: None });
        }
        f(read.as_mut().unwrap())
    }
    pub fn accepts(&self, spec: &CollectionSpec) -> bool {
        self.read(&spec.schema, spec.capacity, |r| r.validation.is_ok())
    }
    fn validate_for(&self, schema: &Schema, capacity: usize) -> Result<(), String> {
        self.read(schema, capacity, |r| r.validation.clone())
    }
    fn project(&self, schema: &Schema, capacity: usize) -> Result<RuntimeValue, String> {
        self.read(schema, capacity, |r| {
            r.validation.clone()?;
            r.projection.get_or_insert_with(|| {
                #[cfg(any(test, feature="test-support"))] self.0.projections.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                project_rows(schema, self)
            }).clone()
        })
    }
    #[cfg(any(test, feature="test-support"))] pub fn read_counts(&self) -> (usize,usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.0.validations.load(Relaxed), self.0.projections.load(Relaxed))
    }
    #[cfg(any(test, feature="test-support"))] pub fn shares_storage(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0,&other.0) }
}

fn rows_same_bits(a: &[DataRow], b: &[DataRow]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a,b)| a.id == b.id && a.values.len() == b.values.len() && a.values.iter().zip(&b.values).all(|((ka,va),(kb,vb))| ka == kb && va.same_bits(vb)))
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Dataset { Static(RowSnapshot), Reactive(Arc<CollectionSpec>) }

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CollectionSpec {
    pub schema: Schema,
    pub capacity: usize,
    #[serde(default)] pub rows: RowSnapshot,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum RowSource {
    Dataset(String),
    Expression(Arc<ExpressionRows>),
}

type ProjectedRows=(Arc<Schema>,RowSnapshot);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpressionRows {
    items: crate::expression_memo::ExpressionMemo<ProjectedRows>,
    capacity: usize,
    #[serde(default = "default_key_field")]
    key_field: String,
    #[serde(skip)] raw:OnceLock<crate::expression_memo::ExpressionMemo<RuntimeValue>>,
}
impl std::fmt::Debug for ExpressionRows {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        f.debug_struct("ExpressionRows").field("items",&self.items).field("capacity",&self.capacity).field("key_field",&self.key_field).finish()
    }
}
fn default_key_field() -> String { "id".into() }

impl RowSource {
    pub fn capacity(&self, data: &crate::dsl::Datasets) -> Result<usize, String> {
        match self {
            Self::Dataset(name) => data.get(name).map(Dataset::capacity).ok_or("Unknown dataset".into()),
            Self::Expression(source) => {
                if !(1..=crate::dsl::MAX_VECTOR_LEN).contains(&source.capacity) || !ident(&source.key_field) {
                    return Err("Invalid expression row capacity or key field".into());
                }
                Ok(source.capacity)
            }
        }
    }
    pub fn expression_cost(&self) -> usize {
        match self { Self::Dataset(_) => 0, Self::Expression(source) => source.items.cost() }
    }
}
impl crate::expression_memo::MemoCharge for ProjectedRows {
    fn memo_charge(&self)->usize{
        128+self.0.iter().map(|(k,t)|64+k.capacity()+t.memo_charge()).sum::<usize>()
            +self.1.iter().map(|row|128+row.id.capacity()+row.values.iter().map(|(k,v)|64+k.capacity()+v.memo_charge()).sum::<usize>()).sum::<usize>()
    }
}
impl ExpressionRows {
    pub fn same_contract(&self,other:&Self)->bool{
        self.key_field==other.key_field&&self.capacity==other.capacity&&self.items.expression().same_compiled(other.items.expression())
    }
    pub fn matches_raw(&self,capacity:usize,expr:&Expr)->bool{
        self.capacity==capacity&&self.items.expression().same_compiled(expr)
    }
    pub fn attach_raw(&self,raw:crate::expression_memo::ExpressionMemo<RuntimeValue>){let _=self.raw.set(raw);}
    pub fn attach_budget(&self,budget:Arc<crate::expression_memo::MemoBudget>){self.items.attach_budget(budget);}
    #[cfg(any(test, feature="test-support"))] pub fn raw_computations(&self)->Option<usize>{self.raw.get().map(|m|m.computations())}
    pub fn items(&self)->&Expr{&self.items}
    pub fn schema(&self, ty: ValueType) -> Result<Schema, String> {
        let Some(ValueType::Record(fields)) = ty.element() else {
            return Err("Expression rows require an array of records".into());
        };
        if fields.get(&self.key_field) != Some(&ValueType::Text) {
            let candidates=fields.iter().filter(|(_,ty)|**ty==ValueType::Text).map(|(name,_)|name.as_str()).collect::<Vec<_>>();
            let hint=if candidates.is_empty(){"Add a unique, stable text field to each record.".into()}else{format!("Choose a unique, stable text field with keyField (JSON: key_field): {}.",candidates.join(", "))};
            return Err(format!("Expression row key '{}' must be a text field. {hint}",self.key_field));
        }
        let mut fields = Arc::unwrap_or_clone(fields);
        if self.key_field == "id" { fields.remove("id"); }
        else if fields.contains_key("id") { return Err("Expression row field id is reserved for the selected key".into()); }
        Ok(fields)
    }
    pub fn evaluate(&self,vars:&dyn VarRead)->Result<RowSnapshot,String>{
        self.project(vars).map(|(_,rows)|rows)
    }
    pub fn project(&self,vars:&dyn VarRead)->Result<ProjectedRows,String>{
        self.items.project(vars,|_|self.project_uncached(vars))
    }
    fn project_uncached(&self,vars:&dyn VarRead)->Result<ProjectedRows,String>{
        let value=match self.raw.get(){Some(raw)=>raw.bounded_array(vars,self.capacity)?,None=>self.items.eval(vars)?};
        let schema=self.schema(ValueType::of(&value))?;
        let len=value.array_len().ok_or("Expected array of records")?;
        if len>self.capacity{return Err("Expression row capacity exceeded".into());}
        let mut rows=Vec::with_capacity(len);
        for index in 0..len {
            let item=value.array_at_value(index).ok_or("Missing array row")?;
            let mut fields=item.fields().ok_or("Expected record row")?.clone();
            let key=if self.key_field=="id"{fields.remove("id")}else{fields.get(&self.key_field).cloned()};
            let Some(RuntimeValue::Text(id))=key else{return Err("Expected text row key".into());};
            rows.push(DataRow{id,values:fields});
        }
        validate_rows(&rows,&schema,self.capacity)?;
        Ok((Arc::new(schema),RowSnapshot::from(rows)))
    }
    #[cfg(any(test, feature="test-support"))] pub fn projection_count(&self)->usize{self.items.computations()}

}

fn ident(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
pub fn valid_id(id: &str) -> bool { !id.is_empty() && id.len() <= 80 && !id.chars().any(char::is_control) }
fn valid_value(value: &RuntimeValue) -> bool {
    value.valid(1024)
}
fn schema_valid(schema: &Schema) -> bool { !schema.is_empty() && schema.len() <= 12 && schema.iter().all(|(k,t)| ident(k) && k != "id" && t.valid()) }

impl Dataset {
    pub fn initial_snapshot(&self) -> &RowSnapshot {
        match self { Self::Static(rows) => rows, Self::Reactive(spec) => &spec.rows }
    }
    pub fn initial(&self) -> &[DataRow] { self.initial_snapshot() }
    pub fn capacity(&self) -> usize {
        match self { Self::Static(rows) => rows.len(), Self::Reactive(spec) => spec.capacity }
    }
    pub fn schema_ref(&self) -> &Schema {
        match self { Self::Static(rows) => rows.inferred_schema(), Self::Reactive(spec) => &spec.schema }
    }
    pub fn schema(&self) -> Schema { self.schema_ref().clone() }
    pub fn expression_type(&self) -> ValueType { expression_type(self.schema_ref()) }
    #[cfg(any(test, feature="test-support"))]
    pub fn expression_snapshot(&self, rows: &[DataRow]) -> Result<RuntimeValue, String> {
        project_rows(self.schema_ref(), rows)
    }
    pub fn project_snapshot(&self, rows: &RowSnapshot) -> Result<RuntimeValue, String> {
        rows.project(self.schema_ref(), self.capacity())
    }

    pub fn reactive(&self) -> Option<&std::sync::Arc<CollectionSpec>> { if let Self::Reactive(spec) = self { Some(spec) } else { None } }
    pub fn validate(&self) -> Result<(), String> {
        let cap = self.capacity();
        let schema = self.schema_ref();
        if cap == 0 || cap > MAX_ROWS || !schema_valid(schema) { return Err("Invalid dataset schema or capacity".into()); }
        self.initial_snapshot().validate_for(schema, cap)
    }
}

fn expression_type(schema: &Schema) -> ValueType {
    let mut fields = schema.clone();
    fields.insert("id".into(), ValueType::Text);
    ValueType::array(ValueType::record(fields))
}
fn project_rows(schema: &Schema, rows: &[DataRow]) -> Result<RuntimeValue, String> {
    let ty = expression_type(schema);
    let element = ty.element().ok_or("Expected dataset row type")?;
    let values = rows.iter().map(|row| {
        let mut fields = row.values.clone();
        fields.insert("id".into(), RuntimeValue::Text(row.id.clone()));
        RuntimeValue::record_with_type(fields, element.clone())
    }).collect::<Result<Vec<_>, _>>()?;
    RuntimeValue::array_with_type(ty, values)
}

fn validate_rows(rows: &[DataRow], schema: &Schema, cap: usize) -> Result<(), String> {
    if rows.len() > cap { return Err("Collection capacity exceeded".into()); }
    let mut ids = BTreeSet::new();
    for row in rows {
        if !valid_id(&row.id) || !ids.insert(&row.id) || row.values.len() != schema.len() || row.values.iter().any(|(key, value)| schema.get(key) != Some(&ValueType::of(value)) || !valid_value(value)) {
            return Err("Inconsistent collection row or duplicate ID".into());
        }
    }
    Ok(())
}
impl CollectionSpec {
    pub fn edit(&self, rows: &RowSnapshot, edit: &ResolvedEdit) -> Result<RowSnapshot, String> {
        rows.validate_for(&self.schema, self.capacity)?;
        let mut next = rows.to_vec();
        let position = |id: &str| rows.iter().position(|row| row.id == id).ok_or_else(|| format!("Unknown row: {id}"));
        match edit {
            ResolvedEdit::Insert { id, values } => {
                if rows.len() == self.capacity { return Err("Collection is full".into()); }
                next.push(DataRow { id: id.clone(), values: values.clone() });
            }
            ResolvedEdit::Update { id, values } => {
                if values.is_empty() || values.keys().any(|key| !self.schema.contains_key(key)) { return Err("Invalid collection update fields".into()); }
                next[position(id)?].values.extend(values.clone());
            }
            ResolvedEdit::Remove { id } => { next.remove(position(id)?); }
            ResolvedEdit::Move { id, before } => {
                let from = position(id)?;
                if before.as_deref() != Some(id.as_str()) {
                    let to = before.as_ref().map(|target| position(target)).transpose()?.unwrap_or(rows.len());
                    let row = next.remove(from);
                    next.insert(if to > from { to - 1 } else { to }, row);
                }
            }
            ResolvedEdit::Clear => next.clear(),
        }
        if rows_same_bits(rows, &next) { return Ok(rows.clone()); }
        let next = RowSnapshot::from(next);
        next.validate_for(&self.schema, self.capacity)?;
        Ok(next)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CollectionEdit {
    Insert { id: Expr, values: BTreeMap<String, Expr> },
    Update { id: Expr, values: BTreeMap<String, Expr> },
    Remove { id: Expr },
    Move { id: Expr, #[serde(default)] before: Option<Expr> },
    Clear,
}
/// A collection edit in an atomic visual event. Expressions use the pre-event environment.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditStep {
    pub dataset: String,
    pub edit: CollectionEdit,
}

#[derive(Clone, Debug)]
pub enum ResolvedEdit {
    Insert { id: String, values: Vars },
    Update { id: String, values: Vars },
    Remove { id: String },
    Move { id: String, before: Option<String> },
    Clear,
}
impl CollectionEdit {
    pub fn expressions(&self) -> impl Iterator<Item=&Expr> {
        let (id, before, values) = match self {
            Self::Insert { id, values } | Self::Update { id, values } => (Some(id), None, Some(values)),
            Self::Remove { id } => (Some(id), None, None),
            Self::Move { id, before } => (Some(id), before.as_ref(), None),
            Self::Clear => (None, None, None),
        };
        id.into_iter().chain(before).chain(values.into_iter().flat_map(|fields| fields.values()))
    }
    pub fn evaluate(&self, vars:&dyn VarRead) -> Result<ResolvedEdit, String> {
        let key = |expr: &Expr| -> Result<String, String> { match expr.eval(vars)? {
            RuntimeValue::Text(id) if valid_id(&id) => Ok(id),
            _ => Err("Row ID must be nonempty text (up to 80 bytes)".into()),
        }};
        let values = |map: &BTreeMap<String, Expr>| -> Result<Vars, String> { map.iter().map(|(name, expr)| Ok((name.clone(), expr.eval(vars)?))).collect() };
        Ok(match self {
            Self::Insert { id, values: fields } => ResolvedEdit::Insert { id: key(id)?, values: values(fields)? },
            Self::Update { id, values: fields } => ResolvedEdit::Update { id: key(id)?, values: values(fields)? },
            Self::Remove { id } => ResolvedEdit::Remove { id: key(id)? },
            Self::Move { id, before } => ResolvedEdit::Move { id: key(id)?, before: before.as_ref().map(key).transpose()? },
            Self::Clear => ResolvedEdit::Clear,
        })
    }
}

/// Prepare all collection effects without publishing any state. Edits are applied
/// in order, but their expressions have already been evaluated in one environment.
#[cfg(any(feature="desktop",test))]
pub fn stage_edits(
    overrides: &CollectionOverrides,
    datasets: &crate::dsl::Datasets,
    edits: &[(String, ResolvedEdit)],
) -> Result<(CollectionOverrides, BTreeSet<(String, String)>), String> {
    let mut candidate = overrides.clone();
    let mut removed = BTreeSet::new();
    for (name, edit) in edits {
        let spec = datasets.get(name).and_then(Dataset::reactive).ok_or("Collection action requires a reactive dataset")?;
        let current = candidate.get(name).filter(|rows| rows.accepts(spec)).unwrap_or(&spec.rows);
        let next = spec.edit(current, edit)?;
        for row in current.iter() {
            if !next.iter().any(|r| r.id == row.id) { removed.insert((name.clone(), row.id.clone())); }
        }
        if next == spec.rows { candidate.remove(name); }
        else { candidate.insert(name.clone(), next); }
    }
    Ok((candidate, removed))
}

#[cfg(any(feature="desktop",test))]
pub fn row_key(id: &str) -> String {
    let mut out = String::with_capacity(id.len() * 2);
    push_hex(&mut out,id.as_bytes());
    out
}

#[cfg(any(feature="desktop",test))]
pub fn push_hex(out:&mut String,bytes:&[u8]) {
    const HEX:&[u8;16]=b"0123456789abcdef";
    for &byte in bytes {out.push(HEX[(byte>>4) as usize] as char);out.push(HEX[(byte&15) as usize] as char);}
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> CollectionSpec { serde_json::from_str(r#"{"capacity":3,"schema":{"score":"number","label":"text"},"rows":[{"id":"a","values":{"score":1,"label":"A"}},{"id":"b","values":{"score":2,"label":"B"}}]}"#).unwrap() }
    #[test]
    fn named_dataset_expression_snapshots_keep_identity_and_bounds(){
        use crate::dsl::RuntimeValue;
        let d:Dataset=serde_json::from_str(r#"{"schema":{"score":"number","label":"text"},"capacity":80,"rows":[{"id":"a","values":{"score":8,"label":"Alpha"}}]}"#).unwrap();
        let a=d.expression_snapshot(d.initial()).unwrap();
        assert_eq!(ValueType::of(&a),d.expression_type());
        assert_eq!(a.payload(),serde_json::json!([{"id":"a","score":8.0,"label":"Alpha"}]));
        let empty=d.expression_snapshot(&[]).unwrap();
        assert_eq!(empty.array_len(),Some(0));assert_eq!(ValueType::of(&empty),d.expression_type());
        let many=(0..65).map(|i|DataRow{id:i.to_string(),values:d.initial()[0].values.clone()}).collect::<Vec<_>>();
        assert!(RowSnapshot::from(many.clone()).accepts(d.reactive().unwrap()));assert!(d.expression_snapshot(&many).is_err());
        let static_data:Dataset=serde_json::from_str(r#"[{"id":"a","values":{"score":8,"label":"Alpha"}}]"#).unwrap();
        assert!(a.same_bits(&static_data.expression_snapshot(static_data.initial()).unwrap()));
        assert!(matches!(a.array_at(0).unwrap().fields().unwrap()["id"],RuntimeValue::Text(_)));
    }

    #[test]
    fn immutable_dataset_snapshots_share_lazy_reads_and_keep_wire_format() {
        let dataset: Dataset = serde_json::from_str(r#"{"schema":{"score":"number","label":"text"},"capacity":80,"rows":[{"id":"a","values":{"score":0,"label":"A"}}]}"#).unwrap();
        let spec = dataset.reactive().unwrap();
        let initial = dataset.initial_snapshot();
        dataset.validate().unwrap();
        assert_eq!(initial.read_counts(), (1,0));
        let before = serde_json::to_string(initial).unwrap();
        let a = dataset.project_snapshot(initial).unwrap();
        for _ in 0..100 {
            assert!(initial.accepts(spec));
            assert!(a.same_bits(&dataset.project_snapshot(initial).unwrap()));
        }
        assert_eq!(initial.read_counts(), (1,1));
        assert_eq!(serde_json::to_string(initial).unwrap(), before);
        let restored: RowSnapshot = serde_json::from_str(&before).unwrap();
        assert!(!restored.shares_storage(initial));
        assert_eq!(restored.read_counts(), (0,0));
        assert!(a.same_bits(&dataset.project_snapshot(&restored).unwrap()));
        let same = spec.edit(initial, &ResolvedEdit::Update{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(0.))])}).unwrap();
        assert!(same.shares_storage(initial));
        let signed = spec.edit(initial, &ResolvedEdit::Update{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(-0.))])}).unwrap();
        assert!(!signed.shares_storage(initial));
        assert!(!a.same_bits(&dataset.project_snapshot(&signed).unwrap()));
        assert_eq!(signed.read_counts(), (1,1));
        let data = crate::dsl::Datasets::from([("a".into(),dataset.clone()),("b".into(),dataset.clone())]);
        let overrides = CollectionOverrides::from([("a".into(),signed.clone()),("b".into(),restored.clone())]);
        let (changed,_) = stage_edits(&overrides,&data,&[("a".into(),ResolvedEdit::Update{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(0.))])})]).unwrap();
        assert!(!changed.contains_key("a"));
        assert!(changed["b"].shares_storage(&restored));
        let (unchanged,_) = stage_edits(&CollectionOverrides::new(),&data,&[("a".into(),ResolvedEdit::Update{id:"a".into(),values:Vars::from([("score".into(),RuntimeValue::Num(-0.))])})]).unwrap();
        assert_eq!(unchanged["a"][0].values["score"].num().unwrap().to_bits(),(-0.0f64).to_bits());
        let cleared = spec.edit(initial,&ResolvedEdit::Clear).unwrap();
        assert_eq!(cleared.read_counts(), (1,0));
        let empty = dataset.project_snapshot(&cleared).unwrap();
        assert_eq!(empty.array_len(),Some(0));
        assert_eq!(ValueType::of(&empty),dataset.expression_type());
        let incompatible: Dataset = serde_json::from_str(r#"{"schema":{"label":"text","score":"boolean"},"capacity":80}"#).unwrap();
        assert!(incompatible.project_snapshot(initial).is_err());
        assert!(dataset.project_snapshot(initial).unwrap().same_bits(&a));
        let many = RowSnapshot::from((0..65).map(|i|DataRow{id:i.to_string(),values:initial[0].values.clone()}).collect::<Vec<_>>());
        assert!(many.accepts(spec));
        let first = dataset.project_snapshot(&many).unwrap_err();
        assert_eq!(first, dataset.project_snapshot(&many).unwrap_err());
        assert_eq!(many.read_counts(),(1,1));
        assert!(many.accepts(spec));
    }

    #[test]
    fn dataset_read_projection_rebuild_count_and_logical_payload() {
        use std::{hint::black_box,time::Instant};
        let dataset: Dataset = serde_json::from_str(r#"{"schema":{"score":"number","label":"text","active":"boolean","cost":"number","weight":"number"},"capacity":64}"#).unwrap();
        let rows = RowSnapshot::from((0..48).map(|i|DataRow{id:format!("row-{i:02}"),values:Vars::from([
            ("score".into(),RuntimeValue::Num(i as f64)),("label".into(),RuntimeValue::Text(format!("Benchmark {i:02}"))),
            ("active".into(),RuntimeValue::Bool(i%2==0)),("cost".into(),RuntimeValue::Num(1.5*i as f64)),("weight".into(),RuntimeValue::Num(2.))
        ])}).collect::<Vec<_>>());
        let spec=dataset.reactive().unwrap();
        let reads=200;
        let t=Instant::now();
        let mut baseline=None;
        for _ in 0..reads {
            validate_rows(&rows,&spec.schema,spec.capacity).unwrap();
            baseline=Some(black_box(dataset.expression_snapshot(&rows).unwrap()));
        }
        let fresh=t.elapsed();
        let t=Instant::now();
        for _ in 0..reads {
            assert!(rows.accepts(spec));
            black_box(dataset.project_snapshot(&rows).unwrap());
        }
        let cached=t.elapsed();
        assert_eq!(rows.read_counts(),(1,1));
        let actual=dataset.project_snapshot(&rows).unwrap();
        assert!(actual.same_bits(&baseline.unwrap()));
        println!("48 rows / 5 fields, {reads} reads: fresh validations={reads}, builds={reads}; cached validations=1, builds=1; fresh={fresh:?}, cached={cached:?}; raw serialized={}B, projected serialized={}B",serde_json::to_vec(&rows).unwrap().len(),serde_json::to_vec(&actual).unwrap().len());
    }

    #[cfg(not(feature="desktop"))]
    #[test]
    fn dataset_read_allocator_profile() {
        use std::hint::black_box;
        let dataset: Dataset = serde_json::from_str(r#"{"schema":{"score":"number","label":"text","active":"boolean","cost":"number","weight":"number"},"capacity":64}"#).unwrap();
        let rows = RowSnapshot::from((0..48).map(|i|DataRow{id:format!("row-{i:02}"),values:Vars::from([
            ("score".into(),RuntimeValue::Num(i as f64)),("label".into(),RuntimeValue::Text(format!("Benchmark {i:02}"))),
            ("active".into(),RuntimeValue::Bool(i%2==0)),("cost".into(),RuntimeValue::Num(1.5*i as f64)),("weight".into(),RuntimeValue::Num(2.))
        ])}).collect::<Vec<_>>());
        let spec=dataset.reactive().unwrap();
        let reads=200;
        let fresh=crate::test_alloc::measure(||for _ in 0..reads {
            validate_rows(&rows,&spec.schema,spec.capacity).unwrap();
            drop(black_box(dataset.expression_snapshot(&rows).unwrap()));
        });
        let cold=crate::test_alloc::measure(||for _ in 0..reads {
            assert!(rows.accepts(spec));
            drop(black_box(dataset.project_snapshot(&rows).unwrap()));
        });
        let warm=crate::test_alloc::measure(||for _ in 0..reads {
            assert!(rows.accepts(spec));
            drop(black_box(dataset.project_snapshot(&rows).unwrap()));
        });
        assert_eq!(rows.read_counts(),(1,1));
        assert_eq!(fresh.live_delta,0);
        assert_eq!(warm.live_delta,0);
        assert_eq!(warm.allocations,0,"warm snapshot clone must not allocate: {warm:?}");
        assert_eq!(warm.reallocations,0);
        assert!(cold.live_delta>0);
        assert!(cold.allocations+cold.reallocations<fresh.allocations+fresh.reallocations);
        println!("48 rows / 5 fields / {reads} reads; same thread, requested bytes (not RSS); fresh={fresh:?}; cold={cold:?}; warm={warm:?}");
    }

    fn resolve(src:&str, vars:&dyn VarRead)->ResolvedEdit {serde_json::from_str::<CollectionEdit>(src).unwrap().evaluate(vars).unwrap()}
    #[test]
    fn expression_row_cache_exact_dependencies_and_lru_v86(){
        let source:RowSource=serde_json::from_str(r#"{"items":{"each":"filter","input":{"var":"rows"},"params":["r"],"body":{"op":"le","args":[{"op":"field","args":[{"bound":"r"},"score"]},{"var":"limit"}]}},"capacity":3}"#).unwrap();
        let RowSource::Expression(src)=&source else{panic!()};
        let RowSource::Expression(event_source)=source.clone() else{panic!()};
        assert!(Arc::ptr_eq(src,&event_source));
        let records=|json:&str|serde_json::from_str::<RuntimeValue>(json).unwrap();
        let mut vars=Vars::from([("rows".into(),records(r#"[{"record":{"id":"a","score":0.0}},{"record":{"id":"b","score":2}}]"#)),("limit".into(),RuntimeValue::Num(2.))]);
        let first=src.project(&vars).unwrap();assert_eq!(src.projection_count(),1);
        vars.insert("unrelated".into(),RuntimeValue::Text("other".into()));
        let second=event_source.project(&vars).unwrap();assert!(Arc::ptr_eq(&first.0,&second.0)&&first.1.shares_storage(&second.1));assert_eq!(src.projection_count(),1);
        vars.insert("rows".into(),records(r#"[{"record":{"id":"a","score":-0.0}},{"record":{"id":"b","score":2}}]"#));
        let signed=src.evaluate(&vars).unwrap();assert_eq!(signed[0].values["score"].num().unwrap().to_bits(),(-0.0f64).to_bits());assert!(!signed.shares_storage(&first.1));assert_eq!(src.projection_count(),2);
        vars.insert("limit".into(),RuntimeValue::Num(1.));let narrow=src.evaluate(&vars).unwrap();assert_eq!(narrow.len(),1);assert_eq!(src.projection_count(),3);
        vars.insert("limit".into(),RuntimeValue::Num(2.));assert!(src.evaluate(&vars).unwrap().shares_storage(&signed));assert_eq!(src.projection_count(),3);
        vars.insert("rows".into(),records(r#"[{"record":{"id":"b","score":2}},{"record":{"id":"a","score":-0.0}}]"#));
        let reordered=src.evaluate(&vars).unwrap();assert_eq!(reordered[0].id,"b");assert_eq!(src.projection_count(),4);
        vars.insert("rows".into(),records(r#"[{"record":{"id":"a","score":1}},{"record":{"id":"a","score":2}}]"#));assert!(src.evaluate(&vars).is_err());
        vars.remove("rows");assert!(event_source.evaluate(&vars).is_err());
        vars.insert("rows".into(),records(r#"[{"record":{"id":"b","score":2}},{"record":{"id":"a","score":-0.0}}]"#));assert!(src.evaluate(&vars).unwrap().shares_storage(&reordered));assert_eq!(src.projection_count(),6);
        for i in 3..10 {vars.insert("limit".into(),RuntimeValue::Num(i as f64));src.evaluate(&vars).unwrap();assert!(src.items.entry_count()<=4);}
        let before=src.projection_count();vars.insert("limit".into(),RuntimeValue::Num(2.));assert!(!src.evaluate(&vars).unwrap().shares_storage(&reordered));assert_eq!(src.projection_count(),before+1);
        let lazy:ExpressionRows=serde_json::from_str(r#"{"items":{"op":"if","args":[{"var":"enabled"},{"var":"rows"},{"array_type":{"record":{"id":"text","score":"number"}},"items":[]}]},"capacity":3}"#).unwrap();
        let mut env=Vars::from([("enabled".into(),RuntimeValue::Bool(false))]);assert!(lazy.evaluate(&env).unwrap().is_empty());env.insert("enabled".into(),RuntimeValue::Bool(true));assert!(lazy.evaluate(&env).is_err());env.insert("rows".into(),vars["rows"].clone());assert_eq!(lazy.evaluate(&env).unwrap().len(),2);
    }

    #[cfg(not(feature="desktop"))]
    #[test]
    fn expression_row_allocator_profile_v86(){
        let source:ExpressionRows=serde_json::from_str(r#"{"items":{"each":"filter","input":{"var":"rows"},"params":["r"],"body":{"op":"ge","args":[{"op":"field","args":[{"bound":"r"},"score"]},{"var":"threshold"}]}},"capacity":48}"#).unwrap();
        let records=(0..48).map(|i|RuntimeValue::record(Vars::from([("id".into(),RuntimeValue::Text(format!("row-{i}"))),("label".into(),RuntimeValue::Text(format!("Run {i}"))),("score".into(),RuntimeValue::Num(i as f64)),("enabled".into(),RuntimeValue::Bool(i%2==0))])).unwrap()).collect();
        let vars=Vars::from([("rows".into(),RuntimeValue::array(None,records).unwrap()),("threshold".into(),RuntimeValue::Num(12.))]);
        let reference=source.project_uncached(&vars).unwrap();assert_eq!(reference.1.len(),36);
        let fresh=crate::test_alloc::measure(||for _ in 0..200{let p=source.project_uncached(&vars).unwrap();assert_eq!(p.0,reference.0);assert_eq!(p.1,reference.1);});
        let cold=crate::test_alloc::measure(||for _ in 0..200{let p=source.project(&vars).unwrap();assert_eq!(p.0,reference.0);assert_eq!(p.1,reference.1);});
        let expected=source.project(&vars).unwrap();let count=source.projection_count();
        let warm=crate::test_alloc::measure(||for _ in 0..200{let p=source.project(&vars).unwrap();assert!(Arc::ptr_eq(&p.0,&expected.0)&&p.1.shares_storage(&expected.1));});
        assert_eq!(source.projection_count(),count);assert_eq!(warm.allocations,0);assert_eq!(warm.reallocations,0);assert_eq!(warm.requested,0);assert!(cold.allocations<fresh.allocations);
        println!("Expression rows 48 input/36 output/200 reads fresh={fresh:?}; cold={cold:?}; warm={warm:?}");
    }

    #[test]
    fn expression_rows_preserve_key_and_validate_before_projection(){
        let src:ExpressionRows=serde_json::from_str(r#"{"items":{"var":"rows"},"capacity":2}"#).unwrap();
        let vars=|json:&str|Vars::from([("rows".into(),serde_json::from_str(json).unwrap())]);
        let rows=src.evaluate(&vars(r#"[{"record":{"id":"b","ms":2}},{"record":{"id":"a","ms":1}}]"#)).unwrap();
        assert_eq!(rows.iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["b","a"]);
        assert_eq!(rows[1].values["ms"],RuntimeValue::Num(1.));
        assert!(!rows[0].values.contains_key("id"));
        let empty=vars(r#"{"array_type":{"record":{"id":"text","ms":"number"}},"items":[]}"#);
        assert!(src.evaluate(&empty).unwrap().is_empty());
        for bad in [r#"[{"record":{"id":"a","ms":1}},{"record":{"id":"a","ms":2}}]"#,r#"[{"record":{"id":"","ms":1}}]"#,r#"[{"record":{"id":2,"ms":1}}]"#,r#"[{"record":{"id":"a"}},{"record":{"id":"b"}},{"record":{"id":"c"}}]"#]{assert!(src.evaluate(&vars(bad)).is_err(),"{bad}");}
        let missing=src.evaluate(&vars(r#"[{"record":{"value":"cpu","label":"CPU","ms":1}}]"#)).unwrap_err();
        assert!(missing.contains("key 'id'")&&missing.contains("keyField")&&missing.contains("label, value"),"{missing}");
        let alternate:ExpressionRows=serde_json::from_str(r#"{"items":{"var":"rows"},"capacity":2,"key_field":"name"}"#).unwrap();
        let r=alternate.evaluate(&vars(r#"[{"record":{"name":"x","ms":1}}]"#)).unwrap();assert_eq!(r[0].id,"x");assert_eq!(r[0].values["name"],RuntimeValue::Text("x".into()));
    }
    #[test]
    fn expression_rows_frontend_parity_and_bounds(){
        let jsx=crate::dsl::parse(include_str!("../../../tests/fixtures/v55_query_rows.jsx")).unwrap();
        let json=crate::dsl::parse(include_str!("../../../tests/fixtures/v55_query_rows.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        for bad in [
            "state xs=[record({id:1,n:2})];<For each={xs} capacity={2}><Text>{item.n}</Text></For>",
            "state xs=[record({id:'a',n:2})];<For each={xs} capacity={13}><Text>{item.n}</Text></For>",
            "state xs=[record({id:'a',n:2})];<DataTable each={xs} capacity={2} columns={[{field:'bad',label:'Bad'}]}/>",
            "state xs=[record({id:'a',n:2})];<For each={xs} capacity={2}><Text>{item.bad}</Text></For>",
            "state xs=[record({id:'a',n:2})];<For each={xs} capacity={2} dataset='other'><Text>{item.n}</Text></For>",
        ]{assert!(crate::dsl::parse(bad).is_err(),"{bad}");}
        let nested="state xs=[record({id:'a',rows:[record({id:'b',n:2})]})];<For each={xs} capacity={2} as='outer'><For each={outer.rows} capacity={2} as='inner'><Text>{inner.n}</Text></For></For>";
        assert!(crate::dsl::parse(nested).is_ok(),"{:?}",crate::dsl::parse(nested).err());
    }
    #[test]
    fn mixed_transaction_frontend_parity_and_bounds(){
        let jsx=crate::dsl::parse(include_str!("../../../tests/fixtures/v58_transaction.jsx")).unwrap();
        let json=crate::dsl::parse(include_str!("../../../tests/fixtures/v58_transaction.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        let prelude="state n=0; collection rows={schema:{n:'number'},capacity:2};";
        for handler in ["setN(false); clear(rows)","setN(1); clear(other)","setN(1); insert(rows,'a',{n:false})","setN(1);setN(2);clear(rows)","clear(rows);reset()","reset();clear(rows)"]{
            let src=format!("{prelude}<Button onClick={{()=>{{{handler};}}}}>X</Button>");
            assert!(crate::dsl::parse(&src).is_err(),"{src}");
        }
        let src=format!("{prelude}<Button onClick={{()=>{{setN(1);{}}}}}>X</Button>","clear(rows);".repeat(16));
        assert!(crate::dsl::parse(&src).is_err());
        assert!(crate::dsl::parse(r#"{"type":"button","label":"X","action":{"kind":"transaction"}}"#).is_err());
        assert!(crate::dsl::parse(&format!("{prelude}<Slider bind={{n}} min={{0}} max={{5}} label='Clear' onChange={{()=>clear(rows)}}/>" )).is_ok());
    }
    #[test]
    fn ordered_collection_staging_is_all_or_none(){
        let spec=fixture();
        let datasets=crate::dsl::Datasets::from([("a".into(),Dataset::Reactive(std::sync::Arc::new(spec.clone()))),("b".into(),Dataset::Reactive(std::sync::Arc::new(spec.clone())))]);
        let before=CollectionOverrides::new();
        let insert=resolve(r#"{"op":"insert","id":"c","values":{"score":3,"label":"C"}}"#,&Vars::new());
        let update=resolve(r#"{"op":"update","id":"c","values":{"score":9}}"#,&Vars::new());
        let remove=ResolvedEdit::Remove{id:"a".into()};
        let steps=vec![("a".into(),insert),("a".into(),update),("b".into(),remove)];
        let (after,removed)=stage_edits(&before,&datasets,&steps).unwrap();
        assert_eq!(after["a"][2].values["score"],RuntimeValue::Num(9.));assert_eq!(after["b"].len(),1);assert!(removed.contains(&("b".into(),"a".into())));
        let mut bad=steps;bad.push(("b".into(),ResolvedEdit::Remove{id:"a".into()}));
        assert!(stage_edits(&before,&datasets,&bad).is_err());assert!(before.is_empty());
    }
    #[test]
    fn collection_actions_are_atomic_typed_and_stable(){
        let spec=fixture();let mut rows=spec.rows.clone();let vars=Vars::new();
        let run=|rows:&RowSnapshot,src:&str|spec.edit(rows,&resolve(src,&vars));
        rows=run(&rows,r#"{"op":"insert","id":"c","values":{"score":3,"label":"C"}}"#).unwrap();
        assert!(run(&rows,r#"{"op":"insert","id":"d","values":{"score":3,"label":"D"}}"#).is_err());
        rows=run(&rows,r#"{"op":"move","id":"a"}"#).unwrap();assert_eq!(rows.iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["b","c","a"]);
        rows=run(&rows,r#"{"op":"move","id":"a","before":"b"}"#).unwrap();assert_eq!(rows.iter().map(|r|r.id.as_str()).collect::<Vec<_>>(),["a","b","c"]);
        let current=crate::data_ui::row_scope(&vars,&rows[1]);
        rows=spec.edit(&rows,&resolve(r#"{"op":"update","id":{"var":"item_id"},"values":{"score":{"op":"add","args":[{"var":"item_score"},1]}}}"#,&current)).unwrap();
        assert_eq!(rows[1].values["score"],RuntimeValue::Num(3.));assert_eq!(rows[1].values["label"],RuntimeValue::Text("B".into()));
        let before=rows.clone();assert!(run(&rows,r#"{"op":"update","id":"b","values":{"score":"wrong"}}"#).is_err());assert!(run(&rows,r#"{"op":"move","id":"b","before":"missing"}"#).is_err());assert_eq!(rows,before);
        rows=run(&rows,r#"{"op":"remove","id":"a"}"#).unwrap();assert!(run(&rows,r#"{"op":"insert","id":"b","values":{"score":3,"label":"D"}}"#).is_err());
        assert!(run(&rows,r#"{"op":"clear"}"#).unwrap().is_empty());
        assert_ne!(row_key("a/b"),row_key("a-b"));assert_eq!(row_key("a"),"61");
    }
    #[test]
    fn compiler_checks_empty_schema_actions_and_capacity_not_initial_length(){
        let mut value=serde_json::json!({"type":"document","datasets":{"d":{"schema":{"n":"number"},"capacity":12}},"children":[{"type":"repeat","dataset":"d","style":{"direction":"grid","columns":2},"children":[{"type":"value","label":"N","value":{"var":"item_n"}},{"type":"button","label":"Remove","action":{"kind":"edit_collection","dataset":"d","edit":{"op":"remove","id":{"var":"item_id"}}}}]},{"type":"data_table","dataset":"d","columns":[{"field":"n","label":"N"}]}]});
        assert!(crate::dsl::parse(&value.to_string()).is_ok());
        value["datasets"]["d"]["capacity"]=13.into();assert!(crate::dsl::parse(&value.to_string()).is_err());value["datasets"]["d"]["capacity"]=12.into();
        value["children"][0]["children"][1]["action"]["edit"]=serde_json::json!({"op":"update","id":{"var":"item_id"},"values":{"n":false}});assert!(crate::dsl::parse(&value.to_string()).is_err());
        value["children"][0]["children"][1]["action"]["edit"]=serde_json::json!({"op":"update","id":{"var":"item_id"},"values":{"missing":1}});assert!(crate::dsl::parse(&value.to_string()).is_err());
        value["children"][0]["children"][1]["action"]["edit"]=serde_json::json!({"op":"remove","id":{"var":"item_id"}});value["datasets"]["d"]=serde_json::json!([{"id":"a","values":{"n":1}}]);assert!(crate::dsl::parse(&value.to_string()).is_err());
    }
    #[test]
    fn stateful_and_stateless_templates_can_repeat(){
        let mut value=serde_json::json!({"type":"document","datasets":{"d":{"schema":{"n":"number"},"capacity":3}},"components":{"Inner":{"parameters":["n"],"children":[{"type":"value","label":"N","value":{"param":"n"}}]},"Outer":{"children":[{"type":"component","name":"Inner","id":"inner","args":{"n":{"var":"item_n"}}}]}},"children":[{"type":"repeat","dataset":"d","children":[{"type":"component","name":"Outer","id":"outer"}]}]});
        assert!(crate::dsl::parse(&value.to_string()).is_ok());
        value["components"]["Inner"]["state"]=serde_json::json!({"a":1});assert!(crate::dsl::parse(&value.to_string()).is_ok());
    }
    #[test]
    fn nested_scopes_validate_aliases_dependencies_and_capacity(){
        let source=include_str!("../../../tests/fixtures/v46_nested.json");
        let doc:serde_json::Value=serde_json::from_str(source).unwrap();
        let check=|doc:&serde_json::Value|crate::dsl::parse(&doc.to_string());
        assert!(check(&doc).is_ok(),"{:?}",check(&doc).err());
        let mut bad=doc.clone();bad["children"][2]["children"][0]["children"][0]["alias"]="group".into();assert!(check(&bad).is_err());
        let mut bad=doc.clone();bad["components"]["Run"]["derived"]["cost"]=serde_json::json!({"local":"score"});assert!(check(&bad).is_err());
        let mut bad=doc.clone();bad["components"]["Run"]["derived"]["cost"]=serde_json::json!({"var":"missing"});assert!(check(&bad).is_err());
        let mut bad=doc.clone();bad["components"]["Run"]["children"][0]["children"][3]["action"]["var"]=serde_json::json!({"local_name":"score"});assert!(check(&bad).is_err());
        let mut bad=doc.clone();bad["children"].as_array_mut().unwrap().push(serde_json::json!({"type":"value","label":"Leak","value":{"var":"item_run_cost"}}));assert!(check(&bad).is_err());
        let mut bad=doc.clone();bad["datasets"]["groups"]["capacity"]=12.into();bad["datasets"]["runs"]["capacity"]=12.into();assert!(check(&bad).is_err());
    }
    #[test]
    fn static_component_derived_values_compile_without_mutable_scope(){
        let source=r#"<Document state={{factor:3}}><Define name="M" state={{n:2}} derived={{square:local.n*local.n*factor}}><Value label="S" value={local.square}/></Define><Component name="M" id="one"/><Component name="M" id="two"/></Document>"#;
        assert!(crate::dsl::parse(source).is_ok());
    }
    #[test]
    fn local_scope_is_lexical_and_capacity_weighted(){
        let mut doc=serde_json::json!({"type":"document","state":{"shared":0},"datasets":{"d":{"schema":{"n":"number"},"capacity":3}},"components":{"Counter":{"state":{"count":0,"enabled":false},"children":[{"type":"checkbox","var":{"local_name":"enabled"},"label":"Enabled","on_change":{"local.count":{"op":"add","args":[{"local":"count"},1]},"shared":{"var":"item_n"}}},{"type":"value","label":"Count","value":{"local":"count"}}]}},"children":[{"type":"repeat","dataset":"d","children":[{"type":"component","name":"Counter","id":"run"}]}]});
        assert!(crate::dsl::parse(&doc.to_string()).is_ok());
        doc["children"].as_array_mut().unwrap().push(serde_json::json!({"type":"value","label":"Leaked","value":{"var":"__cmp_run_count"}}));
        assert!(crate::dsl::parse(&doc.to_string()).is_err());doc["children"].as_array_mut().unwrap().pop();
        doc["components"]["Counter"]["children"][0]["on_change"]["local.count"]=serde_json::json!({"var":"event_value"});
        assert!(crate::dsl::parse(&doc.to_string()).is_err());
        doc["components"]["Counter"]["children"][0]["on_change"]["local.count"]=serde_json::json!(1);
        doc["components"]["Counter"]["state"]=serde_json::json!({"count":0,"enabled":false,"a":0,"b":0,"c":0,"d":0});doc["datasets"]["d"]["capacity"]=12.into();
        assert!(crate::dsl::parse(&doc.to_string()).is_err());
    }

    #[test]
    fn row_snapshot_identity_is_immutable_and_not_persisted_v92(){
        let first:RowSnapshot=serde_json::from_str(r#"[{"id":"a","values":{"score":0}}]"#).unwrap();
        let second=first.clone();assert_eq!(first.identity(),second.identity());
        let wire=serde_json::to_string(&first).unwrap();let restored:RowSnapshot=serde_json::from_str(&wire).unwrap();
        assert_eq!(first,restored);assert_ne!(first.identity(),restored.identity());assert_eq!(wire,serde_json::to_string(&restored).unwrap());
        let constructed=RowSnapshot::from(first.to_vec());assert_ne!(first.identity(),constructed.identity());
    }

}
