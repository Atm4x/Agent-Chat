//! Borrowed canonical visual-state projection. Preview and persistence share
//! one wire format; preview counts bytes instead of allocating JSON output.
use super::{CollectionOverrides, Scope, Vars, VisualState, valid_instance_key, valid_instance_value};
use crate::choice_ui::QuizState;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use std::{borrow::Cow, collections::BTreeMap, io};

const MAX_SNAPSHOT_BYTES: usize = 65536;

#[derive(Default)]
struct ByteCount(usize);
impl io::Write for ByteCount {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0 = self.0.saturating_add(data.len());
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

fn encoded_size(value: &impl Serialize) -> Result<usize, String> {
    let mut counter = ByteCount::default();
    serde_json::to_writer(&mut counter, value).map_err(|e| e.to_string())?;
    Ok(counter.0)
}

struct SplitVars<'a> {
    values: Option<&'a Vars>,
    len: usize,
    instances: bool,
}
impl SplitVars<'_> {
    fn is_empty(&self) -> bool { self.len == 0 }
}
impl Serialize for SplitVars<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.len))?;
        if let Some(values) = self.values {
            for (key, value) in values {
                if valid_instance_key(key) == self.instances {
                    map.serialize_entry(key, value)?;
                }
            }
        }
        map.end()
    }
}

#[derive(Serialize)]
struct SnapshotRow<'a> {
    block: usize,
    vars: SplitVars<'a>,
    quizzes: Cow<'a, BTreeMap<&'a str, &'a QuizState>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    collections: Option<&'a CollectionOverrides>,
    #[serde(skip_serializing_if = "SplitVars::is_empty")]
    instance_vars: SplitVars<'a>,
}
impl<'a> SnapshotRow<'a> {
    fn new(block: usize) -> Self {
        Self {
            block,
            vars: SplitVars { values: None, len: 0, instances: false },
            quizzes: Cow::Owned(BTreeMap::new()),
            collections: None,
            instance_vars: SplitVars { values: None, len: 0, instances: true },
        }
    }
    fn set_vars(&mut self, vars: &'a Vars) -> Result<(), String> {
        let mut instance_count = 0;
        for (key, value) in vars {
            if valid_instance_key(key) {
                instance_count += 1;
                if instance_count > 64 || !valid_instance_value(value) {
                    return Err("Local state limit exceeded".into());
                }
            }
        }
        self.vars.values = Some(vars);
        self.vars.len = vars.len() - instance_count;
        self.instance_vars.values = Some(vars);
        self.instance_vars.len = instance_count;
        Ok(())
    }
}

pub(super) struct SnapshotView<'a>(BTreeMap<usize, SnapshotRow<'a>>);
impl Serialize for SnapshotView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.values())
    }
}
impl<'a> SnapshotView<'a> {
    fn base(state: &'a VisualState, message: i64, replaced: Option<Scope>) -> Result<Self, String> {
        let mut scopes = BTreeMap::new();
        for (scope, vars) in &state.overrides {
            if scope.message == message && Some(*scope) != replaced && !vars.is_empty() {
                scopes.entry(scope.block).or_insert_with(|| SnapshotRow::new(scope.block)).set_vars(vars)?;
            }
        }
        for ((scope, key), quiz) in &state.quizzes {
            if scope.message == message {
                scopes.entry(scope.block).or_insert_with(|| SnapshotRow::new(scope.block)).quizzes.to_mut().insert(key, quiz);
            }
        }
        for (scope, collections) in &state.collections {
            if scope.message == message && Some(*scope) != replaced && !collections.is_empty() {
                scopes.entry(scope.block).or_insert_with(|| SnapshotRow::new(scope.block)).collections = Some(collections);
            }
        }
        Ok(Self(scopes))
    }
    fn collection_bytes(&self) -> usize {
        self.0.values().filter_map(|row| row.collections)
            .map(|collections| encoded_size(collections).unwrap_or(usize::MAX))
            .fold(0usize, usize::saturating_add)
    }
    pub(super) fn new(
        state: &'a VisualState,
        message: i64,
        candidate: Option<(Scope, &'a Vars, &'a CollectionOverrides)>,
    ) -> Result<Self, String> {
        let mut view = Self::base(state, message, candidate.map(|(scope, _, _)| scope))?;
        if let Some((scope, vars, collections)) = candidate {
            if !vars.is_empty() {
                view.0.entry(scope.block).or_insert_with(|| SnapshotRow::new(scope.block)).set_vars(vars)?;
            }
            if !collections.is_empty() {
                view.0.entry(scope.block).or_insert_with(|| SnapshotRow::new(scope.block)).collections = Some(collections);
            }
        }
        if view.collection_bytes() > crate::collection::MAX_STATE_BYTES {
            return Err("Collection state byte budget exceeded".into());
        }
        Ok(view)
    }
    pub(super) fn validate(&self) -> Result<(), String> {
        if encoded_size(self)? > MAX_SNAPSHOT_BYTES {
            return Err("Visual state byte budget exceeded".into());
        }
        Ok(())
    }
    pub(super) fn encode(&self) -> Result<String, String> {
        let data = serde_json::to_string(self).map_err(|e| e.to_string())?;
        if data.len() > MAX_SNAPSHOT_BYTES {
            return Err("Visual state byte budget exceeded".into());
        }
        Ok(data)
    }
}

/// One immutable render of a block can preview many candidate mutations.
/// Other blocks are counted with the canonical serializer once. The borrow of
/// VisualState prevents this budget from being used after a state mutation.
pub(super) struct PreviewBudget<'a> {
    block: usize,
    other_count: usize,
    other_bytes: Result<usize, String>,
    other_collection_bytes: usize,
    quizzes: Cow<'a, BTreeMap<&'a str, &'a QuizState>>,
}
impl<'a> PreviewBudget<'a> {
    pub(super) fn new(state: &'a VisualState, scope: Scope) -> Result<Self, String> {
        let mut base = SnapshotView::base(state, scope.message, Some(scope))?;
        let quizzes = base.0.remove(&scope.block).map(|row| row.quizzes).unwrap_or_default();
        let other_count = base.0.len();
        let other_collection_bytes = base.collection_bytes();
        let other_bytes = base.0.values().try_fold(0usize, |total, row| Ok(total.saturating_add(encoded_size(row)?)));
        Ok(Self { block: scope.block, other_count, other_bytes, other_collection_bytes, quizzes })
    }
    pub(super) fn validate(&self, vars: &Vars, collections: &CollectionOverrides) -> Result<(), String> {
        let mut row = SnapshotRow::new(self.block);
        row.quizzes = Cow::Borrowed(self.quizzes.as_ref());
        if !vars.is_empty() { row.set_vars(vars)?; }
        if !collections.is_empty() { row.collections = Some(collections); }
        let collection_bytes = self.other_collection_bytes.saturating_add(row.collections.map_or(0, |cols| encoded_size(cols).unwrap_or(usize::MAX)));
        if collection_bytes > crate::collection::MAX_STATE_BYTES {
            return Err("Collection state byte budget exceeded".into());
        }
        let present = !vars.is_empty() || !collections.is_empty() || !row.quizzes.is_empty();
        let candidate_bytes = if present { encoded_size(&row)? } else { 0 };
        let count = self.other_count + usize::from(present);
        // serde_json encodes the sequence as '[', comma-separated canonical
        // row objects, ']'. There is no whitespace or other delimiter.
        let bytes = 2usize.saturating_add(*self.other_bytes.as_ref().map_err(Clone::clone)?)
            .saturating_add(candidate_bytes).saturating_add(count.saturating_sub(1));
        if bytes > MAX_SNAPSHOT_BYTES { return Err("Visual state byte budget exceeded".into()); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{RuntimeValue,VisualSnapshot,instance_cell_key,instance_row_prefix};
    fn reference(state:&VisualState,message:i64,candidate:Option<(Scope,&Vars,&CollectionOverrides)>)->Result<String,String>{
        let mut scopes=std::collections::BTreeMap::<usize,VisualSnapshot>::new();
        let replaced=candidate.map(|(scope,_,_)|scope);
        let mut put_vars=|sc:Scope,v:&Vars|{
            if v.is_empty(){return;}
            let row=scopes.entry(sc.block).or_insert_with(||VisualSnapshot::empty(sc.block));
            for (key,value) in v{if valid_instance_key(key){row.instance_vars.insert(key.clone(),value.clone());}else{row.vars.insert(key.clone(),value.clone());}}
        };
        for (sc,v) in &state.overrides {if sc.message==message&&Some(*sc)!=replaced {put_vars(*sc,v);}}
        if let Some((sc,vars,_))=candidate{put_vars(sc,vars);}
        for ((sc,k),quiz) in &state.quizzes {if sc.message==message {let row=scopes.entry(sc.block).or_insert_with(||VisualSnapshot::empty(sc.block));row.quizzes.insert(k.clone(),quiz.clone());}}
        for (sc,collections) in &state.collections {if sc.message==message&&Some(*sc)!=replaced&&!collections.is_empty(){let row=scopes.entry(sc.block).or_insert_with(||VisualSnapshot::empty(sc.block));row.collections=collections.clone();}}
        if let Some((sc,_,collections))=candidate{if !collections.is_empty(){scopes.entry(sc.block).or_insert_with(||VisualSnapshot::empty(sc.block)).collections=collections.clone();}}
        if scopes.values().any(|row|row.instance_vars.len()>64||row.instance_vars.iter().any(|(key,value)|!valid_instance_key(key)||!valid_instance_value(value))){return Err("Local state limit exceeded".into());}
        let collection_bytes=scopes.values().filter(|row|!row.collections.is_empty()).map(|row|serde_json::to_vec(&row.collections).map(|v|v.len()).unwrap_or(usize::MAX)).fold(0usize,usize::saturating_add);
        if collection_bytes>crate::collection::MAX_STATE_BYTES{return Err("Collection state byte budget exceeded".into());}
        let data=serde_json::to_string(&scopes.into_values().collect::<Vec<_>>()).map_err(|e|e.to_string())?;
        if data.len()>65536{return Err("Visual state byte budget exceeded".into());}Ok(data)
    }
    #[test]
    fn borrowed_wire_and_count_match_owned_snapshot() {
        let message=7;
        let a=Scope{message,block:0};let b=Scope{message,block:3};let other=Scope{message:8,block:0};
        let mut state=VisualState::default();
        let key=instance_cell_key(&instance_row_prefix("runs","a/é"),"root-0","text");
        state.overrides.insert(a,Vars::from([("n".into(),RuntimeValue::Num(-0.)),(key.clone(),RuntimeValue::Text("line\n\"🦀".into()))]));
        state.overrides.insert(b,Vars::from([("rows".into(),serde_json::from_str(r#"{"array_type":{"record":{"x":"number"}},"items":[]}"#).unwrap())]));
        state.overrides.insert(other,Vars::from([("other".into(),RuntimeValue::Bool(true))]));
        state.quizzes.insert((b,"z".into()),QuizState::default());
        state.quizzes.insert((b,"a".into()),QuizState{page:2,answers:BTreeMap::from([("q".into(),["r".into()].into_iter().collect())]),graded:true});
        state.collections.insert(a,serde_json::from_str(r#"{"runs":[{"id":"a","values":{"x":4}}]}"#).unwrap());
        let candidate_vars=Vars::from([(key,RuntimeValue::Text("changed".into())),("zero".into(),RuntimeValue::Num(0.))]);
        let empty_vars=Vars::new();let empty=CollectionOverrides::new();
        for candidate in [None,Some((a,&candidate_vars,&empty)),Some((a,&empty_vars,&empty)),Some((b,&candidate_vars,&empty))] {
            let expected=reference(&state,message,candidate).unwrap();
            let view=SnapshotView::new(&state,message,candidate).unwrap();
            assert_eq!(view.encode().unwrap(),expected);
            assert_eq!(encoded_size(&view).unwrap(),expected.len());
            view.validate().unwrap();
        }
        assert_eq!(SnapshotView::new(&state,99,None).unwrap().encode().unwrap(),"[]");
        let mut restored=VisualState::default();let wire=state.snapshot(message).unwrap();restored.restore(message,&wire);assert_eq!(restored.snapshot(message).unwrap(),wire);
    }
    #[test]
    fn borrowed_validation_matches_owned_quota_boundaries() {
        let scope=Scope{message:12,block:0};let empty=CollectionOverrides::new();
        let mut state=VisualState::default();
        for block in 1..16 {state.overrides.insert(Scope{message:12,block},Vars::from([("v".into(),RuntimeValue::Text("x".repeat(4096)))]));}
        for length in [0,1,100,3800,4096,5000] {
            let vars=Vars::from([("v".into(),RuntimeValue::Text("x".repeat(length)))]);
            let candidate=Some((scope,&vars,&empty));let old=reference(&state,12,candidate);
            let new=SnapshotView::new(&state,12,candidate).and_then(|view|view.validate());
            assert_eq!(old.map(|_|()),new);
        }
        let prefix=instance_row_prefix("runs","a");let vars=(0..65).map(|i|(instance_cell_key(&prefix,&format!("p{i}"),"v"),RuntimeValue::Num(1.))).collect();
        let candidate=Some((scope,&vars,&empty));
        assert_eq!(reference(&state,12,candidate).map(|_|()),SnapshotView::new(&state,12,candidate).and_then(|v|v.validate()));
        let vars=Vars::new();let oversized:CollectionOverrides=serde_json::from_value(serde_json::json!({"runs":[{"id":"a","values":{"text":"x".repeat(17000)}}]})).unwrap_or_else(|_| {
            let rows=(0..20).map(|i|crate::dsl::DataRow{id:i.to_string(),values:Vars::from([("text".into(),RuntimeValue::Text("x".repeat(1024)))])}).collect::<Vec<_>>();
            CollectionOverrides::from([("runs".into(),rows.into())])
        });
        let candidate=Some((scope,&vars,&oversized));
        assert_eq!(reference(&state,12,candidate).map(|_|()),SnapshotView::new(&state,12,candidate).and_then(|v|v.validate()));
    }
    #[test]
    #[ignore="manual snapshot preview allocation profile"]
    fn profile_snapshot_preview_v92() {
        let scope=Scope{message:92,block:0};let mut state=VisualState::default();
        let prefix=instance_row_prefix("runs","a");
        for block in 0..4 {let mut vars=Vars::new();for i in 0..8{vars.insert(instance_cell_key(&prefix,&format!("path{i}"),"note"),RuntimeValue::Text("some text with a newline\n".repeat(8)));}state.overrides.insert(Scope{message:92,block},vars);}
        let candidate=Vars::from([("x".into(),RuntimeValue::Num(7.))]);let cols=CollectionOverrides::new();let next=Some((scope,&candidate,&cols));
        assert_eq!(reference(&state,92,next).unwrap(),SnapshotView::new(&state,92,next).unwrap().encode().unwrap());
        for label in ["owned","borrowed","borrowed","owned"] {
            let start=std::time::Instant::now();let stats=crate::test_alloc::measure(||for _ in 0..1000 {
                if label=="owned"{std::hint::black_box(reference(&state,92,next).unwrap());}
                else{std::hint::black_box(SnapshotView::new(&state,92,next).unwrap().validate().unwrap());}
            });
            println!("{label}: elapsed_ms={:.4} alloc={} realloc={} requested={} peak={}",start.elapsed().as_secs_f64()*1000.,stats.allocations,stats.reallocations,stats.requested,stats.peak_delta);
        }
    }
    #[test]
    fn render_preview_budget_matches_canonical_validation_v93() {
        let scope=Scope{message:93,block:3};let other=Scope{message:93,block:1};
        let prefix=instance_row_prefix("runs","é");let cell=instance_cell_key(&prefix,"path","note");
        let mut state=VisualState::default();
        state.overrides.insert(scope,Vars::from([(cell.clone(),RuntimeValue::Text("old".into()))]));
        state.overrides.insert(other,Vars::from([("v".into(),RuntimeValue::Text("x\n🦀".repeat(800)))]));
        state.overrides.insert(Scope{message:94,block:1},Vars::from([("v".into(),RuntimeValue::Text("not included".repeat(4000)))]));
        state.quizzes.insert((scope,"z".into()),QuizState::default());
        state.quizzes.insert((other,"a".into()),QuizState::default());
        state.collections.insert(other,serde_json::from_str(r#"{"runs":[{"id":"a","values":{"x":4}}]}"#).unwrap());
        let empty=CollectionOverrides::new();
        let collection:CollectionOverrides=serde_json::from_str(r#"{"runs":[{"id":"b","values":{"x":-0.0,"name":"α"}}]}"#).unwrap();
        let oversized=CollectionOverrides::from([("runs".into(),(0..20).map(|i|crate::dsl::DataRow{id:i.to_string(),values:Vars::from([("text".into(),RuntimeValue::Text("x".repeat(1024)))])}).collect::<Vec<_>>().into())]);
        let invalid=(0..65).map(|i|(instance_cell_key(&prefix,&format!("p{i}"),"v"),RuntimeValue::Num(1.))).collect::<Vars>();
        let variants=[Vars::new(),Vars::from([("x".into(),RuntimeValue::Num(-0.))]),Vars::from([(cell.clone(),RuntimeValue::Text("line\n\"🦀".into()))]),invalid];
        let budget=PreviewBudget::new(&state,scope).unwrap();
        for vars in &variants {for cols in [&empty,&collection,&oversized] {
            let full=SnapshotView::new(&state,93,Some((scope,vars,cols))).and_then(|v|v.validate());
            assert_eq!(budget.validate(vars,cols),full);
        }}
        drop(budget);
        // Candidate removal must be allowed to repair an oversized old block.
        state.overrides.insert(scope,Vars::from([("old".into(),RuntimeValue::Text("x".repeat(70000)))]));
        assert!(SnapshotView::new(&state,93,None).unwrap().validate().is_err());
        let budget=PreviewBudget::new(&state,scope).unwrap();assert!(budget.validate(&Vars::new(),&empty).is_ok());drop(budget);
        // A new render observes changed state; an old borrowed budget cannot
        // outlive a mutation to the state from which it was constructed.
        state.overrides.insert(other,Vars::from([("other".into(),RuntimeValue::Text("x".repeat(65400)))]));
        let budget=PreviewBudget::new(&state,scope).unwrap();
        for n in [0,20,50,100,200,300] {
            let vars=Vars::from([("x".into(),RuntimeValue::Text("x".repeat(n)))]);
            let full=SnapshotView::new(&state,93,Some((scope,&vars,&empty))).and_then(|v|v.validate());
            assert_eq!(budget.validate(&vars,&empty),full);
        }
        let no_blocks=VisualState::default();let budget=PreviewBudget::new(&no_blocks,scope).unwrap();
        assert_eq!(budget.validate(&Vars::new(),&empty),Ok(()));
    }
    #[test]
    #[ignore="manual prepared render snapshot budget profile"]
    fn profile_render_preview_budget_v93(){
        let scope=Scope{message:93,block:0};let mut state=VisualState::default();
        let prefix=instance_row_prefix("runs","a");
        for block in 0..4 {let mut vars=Vars::new();for i in 0..8{vars.insert(instance_cell_key(&prefix,&format!("path{i}"),"note"),RuntimeValue::Text("some text with a newline\n".repeat(8)));}state.overrides.insert(Scope{message:93,block},vars);}
        state.quizzes.insert((scope,"quiz".into()),QuizState::default());
        let cols=CollectionOverrides::new();let variants=(0..10).map(|i|Vars::from([("x".into(),RuntimeValue::Num(i as f64))])).collect::<Vec<_>>();
        for label in ["full","prepared","prepared","full"] {
            let start=std::time::Instant::now();let stats=crate::test_alloc::measure(||for _ in 0..100 {
                if label=="full"{for candidate in &variants{std::hint::black_box(SnapshotView::new(&state,93,Some((scope,candidate,&cols))).unwrap().validate().unwrap());}}
                else{let budget=PreviewBudget::new(&state,scope).unwrap();for candidate in &variants{std::hint::black_box(budget.validate(candidate,&cols).unwrap());}}
            });
            println!("{label}: elapsed_ms={:.4} alloc={} realloc={} requested={} peak={}",start.elapsed().as_secs_f64()*1000.,stats.allocations,stats.reallocations,stats.requested,stats.peak_delta);
        }
    }

}
