//! Bounded pure array combinators; lexical arguments never alias writable state.
use crate::environment::VarRead;
use crate::dsl::{Expr, MAX_VECTOR_LEN, RuntimeValue};
#[cfg(test)] use crate::dsl::Vars;
use crate::runtime_value::ValueType;
use crate::ui_source::Source;
use serde::Deserialize;
use std::{borrow::Cow, collections::BTreeSet, sync::OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combinator {
    Map,
    Filter,
    Reduce,
    SortBy,
}

#[derive(Clone, Debug)]
pub struct HigherOrder {
    pub kind: Combinator,
    pub input: Expr,
    pub seed: Option<Expr>,
    pub params: Vec<String>,
    pub body: Expr,
    result_type: OnceLock<ValueType>,
}

pub(crate) struct LexicalScope<'a> {
    parent: Option<&'a LexicalScope<'a>>,
    bindings: &'a [(&'a str, Cow<'a,RuntimeValue>)],
}

impl LexicalScope<'_> {
    pub(crate) fn empty() -> Self {
        Self { parent: None, bindings: &[] }
    }

    pub(crate) fn lookup(&self, name: &str) -> Option<&RuntimeValue> {
        self.bindings.iter().rev().find(|(key, _)| *key == name).map(|(_, value)| value.as_ref())
            .or_else(|| self.parent.and_then(|parent| parent.lookup(name)))
    }

    pub(crate) fn visit(&self, f: &mut impl FnMut(&str, &RuntimeValue)) {
        if let Some(parent) = self.parent { parent.visit(f); }
        for (name, value) in self.bindings { f(name, value.as_ref()); }
    }
}

pub fn valid_parameter(name: &str) -> bool {
    !matches!(
        name,
        "local" | "param" | "global" | "true" | "false" | "null" | "event_value" | "event_previous"
    ) && name.len() <= 32
        && name
            .bytes()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}
impl HigherOrder {
    pub(crate) fn same_compiled(&self,other:&Self)->bool {
        self.kind==other.kind&&self.params==other.params
            &&self.result_type.get().is_some_and(|ty|other.result_type.get()==Some(ty))
            &&self.input.same_compiled(&other.input)&&self.body.same_compiled(&other.body)
            &&match (&self.seed,&other.seed){(Some(a),Some(b))=>a.same_compiled(b),(None,None)=>true,_=>false}
    }
    pub fn from_source(mut fields: crate::ui_source::Record, depth: usize) -> Result<Self, String> {
        let kind = fields
            .remove("each")
            .ok_or("Missing combinator")?
            .decode()?;
        let input = Expr::decode_source(
            fields.remove("input").ok_or("Missing combinator input")?,
            depth + 1,
        )?;
        let seed = fields
            .remove("seed")
            .map(|v| Expr::decode_source(v, depth + 1))
            .transpose()?;
        let params = fields
            .remove("params")
            .ok_or("Missing lambda parameters")?
            .decode()?;
        let body = Expr::decode_source(
            fields.remove("body").ok_or("Missing lambda body")?,
            depth + 1,
        )?;
        if !fields.is_empty() {
            return Err("Unknown combinator field".into());
        }
        let result = Self {
            kind,
            input,
            seed,
            params,
            body,
            result_type: OnceLock::new(),
        };
        result.validate_signature()?;
        Ok(result)
    }
    fn validate_signature(&self) -> Result<(), String> {
        let reduction = self.kind == Combinator::Reduce;
        if self.params.len() != if reduction { 2 } else { 1 }
            || self.seed.is_some() != reduction
            || self.params.iter().any(|p| !valid_parameter(p))
            || self.params.iter().collect::<BTreeSet<_>>().len() != self.params.len()
        {
            return Err("Invalid combinator parameter list or seed".into());
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        self.validate_signature()?;
        self.input.validate_arity()?;
        if let Some(seed) = &self.seed {
            seed.validate_arity()?;
        }
        self.body.validate_arity()
    }
    pub fn cost(&self) -> usize {
        let calls = MAX_VECTOR_LEN.saturating_mul(1usize.saturating_add(self.body.cost()));
        let sort = if self.kind == Combinator::SortBy {
            MAX_VECTOR_LEN * 6
        } else {
            0
        };
        1usize
            .saturating_add(self.input.cost())
            .saturating_add(self.seed.as_ref().map_or(0, Expr::cost))
            .saturating_add(calls)
            .saturating_add(sort)
    }
    pub fn refs(&self, out: &mut BTreeSet<String>) {
        self.input.refs(out);
        if let Some(seed) = &self.seed {
            seed.refs(out);
        }
        self.body.refs(out);
    }
    pub fn set_type(&self, ty: ValueType) -> Result<ValueType, String> {
        if !ty.valid() {
            return Err("Combinator output type budget exceeded".into());
        }
        let stored = self.result_type.get_or_init(|| ty.clone());
        if *stored != ty {
            return Err("Combinator type changed after compilation".into());
        }
        Ok(ty)
    }
    fn call<const N: usize>(
        &self,
        vars:&dyn VarRead,
        scope: &LexicalScope<'_>,
        values: [Cow<'_,RuntimeValue>; N],
    ) -> Result<RuntimeValue, String> {
        if N != self.params.len() { return Err("Invalid combinator argument count".into()); }
        let mut params = self.params.iter();
        let bindings = values.map(|value| (params.next().expect("validated parameter count").as_str(), value));
        let local = LexicalScope { parent: Some(scope), bindings: &bindings };
        self.body.eval_in(vars, &local)
    }
    pub fn eval(
        &self,
        vars:&dyn VarRead,
        scope: &LexicalScope<'_>,
    ) -> Result<RuntimeValue, String> {
        let ty = match self.result_type.get() {
            Some(t) => t.clone(),
            None => crate::semantic::infer_runtime_combinator(self, vars, scope)?,
        };
        let input = self.input.eval_value(vars, scope)?;
        let len = input.array_len().ok_or("Combinator requires array input")?;
        if len>MAX_VECTOR_LEN{return Err("Array length limit (64)".into());}
        let items = (0..len).map(|index| input.array_at_value(index).expect("validated array index"));
        let result = match self.kind {
            Combinator::Map => {
                if ty == ValueType::NumberVector {
                    let mut out=[0.;MAX_VECTOR_LEN];
                    let mut type_mismatch=false;
                    for (index,item) in items.enumerate(){
                        match self.call(vars,scope,[item])? {
                            RuntimeValue::Num(n)=>out[index]=n,
                            _=>type_mismatch=true,
                        }
                    }
                    if type_mismatch{return Err("Expected number in numeric array".into());}
                    RuntimeValue::Vector(crate::number_vector::NumberVector::from_slice(&out[..len])?)
                }else{
                    let mut out=Vec::with_capacity(len);
                    for item in items {out.push(self.call(vars,scope,[item])?);}
                    RuntimeValue::array_with_type(ty.clone(),out)?
                }
            }
            Combinator::Filter => {
                let mut out = None;
                for (index, item) in items.enumerate() {
                    if self.call(vars, scope, [Cow::Borrowed(item.as_ref())])?.boolean().ok_or("Filter requires boolean predicate")? {
                        if let Some(out) = &mut out {
                            Vec::push(out, item.into_owned());
                        }
                    } else if out.is_none() {
                        let mut kept = Vec::with_capacity(len - 1);
                        kept.extend((0..index).map(|i| input.array_at(i).expect("validated array index")));
                        out = Some(kept);
                    }
                }
                match out {
                    Some(out) => RuntimeValue::array_with_type(ty.clone(), out)?,
                    None => input.into_owned(),
                }
            }
            Combinator::Reduce => {
                let mut acc = self
                    .seed
                    .as_ref()
                    .ok_or("Missing reduction seed")?
                    .eval_in(vars, scope)?;
                if ValueType::of(&acc) != ty {
                    return Err("Reduction seed type mismatch".into());
                }
                for item in items {
                    acc = self.call(vars, scope, [Cow::Owned(acc), item])?;
                    if ValueType::of(&acc) != ty {
                        return Err("Reduction accumulator type changed".into());
                    }
                }
                acc
            }
            Combinator::SortBy => {
                let mut pairs = Vec::with_capacity(len);
                for item in items {
                    let key = match self.call(vars, scope, [Cow::Borrowed(item.as_ref())])? {
                        RuntimeValue::Num(n) => SortKey::Number(n),
                        RuntimeValue::Text(s) => SortKey::Text(s),
                        RuntimeValue::Bool(b) => SortKey::Boolean(b),
                        _ => return Err("Sort key must be scalar".into()),
                    };
                    if pairs.first().is_some_and(|(first, _)| {
                        std::mem::discriminant(first) != std::mem::discriminant(&key)
                    }) {
                        return Err("Sort key type changed".into());
                    }
                    pairs.push((key, item.into_owned()));
                }
                pairs.sort_by(|(a, _), (b, _)| a.compare(b));
                RuntimeValue::array_with_type(
                    ty.clone(),
                    pairs.into_iter().map(|(_, item)| item).collect(),
                )?
            }
        };
        if ValueType::of(&result) != ty {
            return Err("Combinator output type mismatch".into());
        }
        Ok(result)
    }
}

enum SortKey {
    Number(f64),
    Text(String),
    Boolean(bool),
}
impl SortKey {
    fn compare(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            (Self::Boolean(a), Self::Boolean(b)) => a.cmp(b),
            _ => unreachable!("validated homogeneous keys"),
        }
    }
}

// Component parameters are expanded as expressions. An argument must not acquire a
// free lexical reference merely because a callee substitutes it under a lambda.
pub fn closed_lexical_source(source: &Source) -> bool {
    fn walk(s: &Source, scope: &mut Vec<String>) -> bool {
        match s {
            Source::Object(o) if o.len() == 1 && o.contains_key("bound") => o["bound"]
                .as_str()
                .is_some_and(|name| scope.iter().any(|n| n == name)),
            Source::Object(o) if o.len() == 1 && o.contains_key("record") => o["record"]
                .as_object()
                .is_some_and(|fields| fields.values().all(|v| walk(v, scope))),
            Source::Object(o)
                if o.len() == 2 && o.contains_key("array_type") && o.contains_key("items") =>
            {
                walk(&o["items"], scope)
            }
            Source::Object(o)
                if o.contains_key("each")
                    && o.contains_key("body")
                    && o.contains_key("params")
                    && o.contains_key("input") =>
            {
                if !walk(&o["input"], scope) || o.get("seed").is_some_and(|s| !walk(s, scope)) {
                    return false;
                }
                let Source::Array(params) = &o["params"] else {
                    return false;
                };
                let prior = scope.len();
                for param in params {
                    let Some(name) = param.as_str() else {
                        scope.truncate(prior);
                        return false;
                    };
                    scope.push(name.to_owned());
                }
                let valid = walk(&o["body"], scope);
                scope.truncate(prior);
                valid
            }
            Source::Object(o) => o.values().all(|v| walk(v, scope)),
            Source::Array(a) => a.iter().all(|v| walk(v, scope)),
            _ => true,
        }
    }
    walk(source, &mut Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        data_ui::{DerivedCache, DerivedPlan, batch},
        dsl::{self, Action, Node},
    };
    use serde_json::json;
    use std::collections::BTreeMap;

    fn eval(source: &str) -> Vars {
        let Node::Document { state, derived, .. } = dsl::parse(source).unwrap() else {
            panic!()
        };
        let plan = DerivedPlan::compile(&state, &derived).unwrap();
        let (values, errors) = DerivedCache::default().evaluate(state, &plan);
        assert!(errors.is_empty(), "{errors:?}");
        values
    }
    #[test]
    fn streaming_combinators_keep_types_order_and_errors() {
        let values = eval("state xs=[record({id:'a',n:-0.0}),record({id:'b',n:2}),record({id:'c',n:2})];derive all=filter(xs,r=>true);derive none=filter(xs,r=>false);derive tail=filter(xs,r=>not(eq(r.id,'a')));derive prefix=filter(xs,r=>not(eq(r.id,'c')));derive sorted=sort_by(xs,r=>r.n);derive mapped=map(xs,r=>record({id:r.id,n:r.n}));<Text>{all}</Text>");
        assert!(values["xs"].same_bits(&values["all"]));
        assert!(values["xs"].same_bits(&values["sorted"]));
        assert!(values["xs"].same_bits(&values["mapped"]));
        assert!(values["none"].same_kind(&values["xs"]));
        assert_eq!(values["none"].array_len(), Some(0));
        assert_eq!(values["tail"].payload(), json!([{"id":"b","n":2.},{"id":"c","n":2.}]));
        assert_eq!(values["prefix"].array_len(),Some(2));
        let expr: Expr=serde_json::from_str(r#"{"each":"filter","input":[1,2],"params":["n"],"body":{"op":"if","args":[{"op":"eq","args":[{"bound":"n"},1]},false,{"op":"gt","args":[{"op":"div","args":[1,0]},0]}]}}"#).unwrap();
        assert!(expr.eval(&Vars::new()).is_err());
    }

    #[test]
    fn numeric_map_stack_preserves_type_bits_and_error_order_v86(){
        let parse=|s:&str|serde_json::from_str::<Expr>(s).unwrap();
        let e=parse(r#"{"each":"map","input":{"var":"xs"},"params":["n"],"body":{"bound":"n"}}"#);
        let mut vars=Vars::from([("xs".into(),RuntimeValue::array(None,vec![RuntimeValue::Num(0.),RuntimeValue::Num(-0.)]).unwrap())]);
        assert!(e.eval(&vars).unwrap().same_bits(&vars["xs"]));
        vars.insert("xs".into(),RuntimeValue::array(None,vec![]).unwrap());
        assert!(e.eval(&vars).unwrap().same_bits(&vars["xs"]));
        let e=parse(r#"{"each":"map","input":[1,2],"params":["n"],"body":{"op":"if","args":[{"op":"eq","args":[{"bound":"n"},1]},{"var":"y"},{"op":"div","args":[1,{"var":"d"}]}]}}"#);
        vars.insert("y".into(),RuntimeValue::Num(1.));vars.insert("d".into(),RuntimeValue::Num(1.));
        assert!(e.eval(&vars).is_ok());
        vars.insert("y".into(),RuntimeValue::Bool(true));
        assert_eq!(e.eval(&vars).unwrap_err(),"Expected number in numeric array");
        vars.insert("d".into(),RuntimeValue::Num(0.));
        assert_eq!(e.eval(&vars).unwrap_err(),parse(r#"{"op":"div","args":[1,0]}"#).eval(&Vars::new()).unwrap_err());
    }

    #[cfg(not(feature="desktop"))]
    #[test]
    fn text_filter_allocator_v86() {
        let xs=RuntimeValue::array(None,(0..48).map(|_|RuntimeValue::Text("Serving".into())).collect()).unwrap();
        let vars=Vars::from([("xs".into(),xs.clone())]);
        let e:Expr=serde_json::from_str(r#"{"each":"filter","input":{"var":"xs"},"params":["t"],"body":{"op":"eq","args":[{"bound":"t"},"Serving"]}}"#).unwrap();
        assert!(e.eval(&vars).unwrap().same_bits(&xs));
        let result=crate::test_alloc::measure(||for _ in 0..200{assert!(std::hint::black_box(e.eval(&vars).unwrap()).same_bits(&xs));});
        println!("text filter: {result:?}");assert_eq!(result.allocations,0);assert_eq!(result.requested,0);
    }

    #[cfg(not(feature="desktop"))]
    #[test]
    fn combinator_allocator_profile() {
        use std::hint::black_box;
        let xs = RuntimeValue::array(None,(0..48).map(|i|RuntimeValue::record(Vars::from([
            ("id".into(), RuntimeValue::Text(format!("row-{i:02}"))),
            ("n".into(), RuntimeValue::Num(i as f64))
        ])).unwrap()).collect()).unwrap();
        let vars=Vars::from([("xs".into(),xs.clone())]);
        let expression: Expr=serde_json::from_str(r#"{"each":"filter","input":{"var":"xs"},"params":["r"],"body":true}"#).unwrap();
        assert!(expression.eval(&vars).unwrap().same_bits(&xs));
        let Expr::Higher(h)=&expression else { panic!() };
        // Reconstruct the prior input/output materialization strategy using the same current evaluator.
        let reference=crate::test_alloc::measure(||for _ in 0..200 {
            let scope=LexicalScope::empty();
            let input=h.input.eval_in(&vars,&scope).unwrap();
            let items=input.array_values().unwrap();
            let mut out=Vec::with_capacity(items.len());
            for item in items {if h.call(&vars,&scope,[Cow::Owned(item.clone())]).unwrap().boolean().unwrap(){out.push(item);}}
            let result=RuntimeValue::array_with_type(ValueType::of(&input),out).unwrap();
            assert!(result.same_bits(&xs));
            black_box(result);
        });
        let current=crate::test_alloc::measure(||for _ in 0..200 {
            let result=expression.eval(&vars).unwrap();
            assert!(result.same_bits(&xs));
            black_box(result);
        });
        assert_eq!(reference.live_delta,0);assert_eq!(current.live_delta,0);
        assert_eq!(current.allocations,0,"{current:?}");
        assert_eq!(current.reallocations,0);
        assert!(current.requested<reference.requested,"{reference:?} vs {current:?}");
        println!("48 records / 200 all-true filter calls: materializing reference={reference:?}; shared result={current:?}");
    }

    #[test]
    fn frontend_parity_reactive_compound_benchmark() {
        let a = dsl::parse(include_str!("../tests/fixtures/v54_compounds.jsx")).unwrap();
        let b = dsl::parse(include_str!("../tests/fixtures/v54_compounds.json")).unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        let Node::Document {
            state,
            derived,
            children,
            ..
        } = a
        else {
            panic!()
        };
        let plan = DerivedPlan::compile(&state, &derived).unwrap();
        let mut cache = DerivedCache::default();
        let (before, errors) = cache.evaluate(state.clone(), &plan);
        assert!(errors.is_empty());
        assert_eq!(before["times"].payload(), json!([12., 8., 8.]));
        assert_eq!(before["names"].payload(), json!(["Candidate"]));
        assert_eq!(before["total"].num(), Some(8.));
        assert_eq!(
            ValueType::of(&before["emptyNames"]),
            ValueType::array(ValueType::Text)
        );
        assert_eq!(before["emptyNames"].payload(), json!([]));
        let Node::Card { children, .. } = &children[0] else {
            panic!()
        };
        let Node::Row { children, .. } = &children[5] else {
            panic!()
        };
        let Node::Button {
            action: Action::Set { var, value },
            ..
        } = &children[0]
        else {
            panic!()
        };
        let mut next = state.clone();
        next.extend(
            batch(
                &state,
                &before,
                &BTreeMap::from([(var.clone(), value.clone())]),
            )
            .unwrap(),
        );
        let (after, errors) = cache.evaluate(next.clone(), &plan);
        assert!(errors.is_empty());
        assert_eq!(after["names"].payload(), json!(["Baseline", "Candidate"]));
        assert_eq!(after["total"].num(), Some(16.));
        let Node::Button {
            action: Action::Set { var, value },
            ..
        } = &children[1]
        else {
            panic!()
        };
        let updates = batch(
            &state,
            &after,
            &BTreeMap::from([(var.clone(), value.clone())]),
        )
        .unwrap();
        assert_eq!(updates["saved"].payload(), json!(["Baseline", "Candidate"]));
        next.extend(updates);
        let n = cache.evaluations;
        let _ = cache.evaluate(next, &plan);
        assert_eq!(
            cache.evaluations, n,
            "saving unrelated state must not recalculate queries"
        );
    }
    #[test]
    fn nested_lexical_scope_capture_and_empty_result() {
        let vars = eval(
            "state x=10;derive a=map([1,2], x=>x+global.x);derive b=map([1,2], x=>sum(map([3,4], y=>x*y)));derive c=map([[1,2],[3,4]], row=>reduce(row,0,(acc,x)=>acc+x));derive empty=map(typed_array('text',[]), x=>record({name:x,score:1/0}));derive folded=reduce([1,2],record({sum:0,count:0}),(acc,n)=>record({sum:acc.sum+n,count:acc.count+1}));<Text>{a}</Text>",
        );
        assert_eq!(vars["a"].payload(), json!([11., 12.]));
        assert_eq!(vars["b"].payload(), json!([7., 14.]));
        assert_eq!(vars["c"].payload(), json!([3., 7.]));
        assert_eq!(vars["empty"].array_len(), Some(0));
        assert_eq!(
            ValueType::of(&vars["empty"]),
            ValueType::array(ValueType::record(BTreeMap::from([
                ("name".into(), ValueType::Text),
                ("score".into(), ValueType::Number)
            ])))
        );
        assert_eq!(vars["folded"].payload(), json!({"sum":3.,"count":2.}));
    }
    #[test]
    fn static_shape_and_work_rejections() {
        for source in [
            "state xs=[1];<Value label='X' value={map(xs,x=>x+missing)}/>",
            "state xs=[1];<Text>{filter(xs,x=>x+1)}</Text>",
            "state xs=[1];<Text>{reduce(xs,0,(acc,x)=>true)}</Text>",
            "state xs=[1];<Text>{sort_by(xs,x=>[x])}</Text>",
            "state xs=[1];<Text>{map(xs,x=>map(xs,y=>map(xs,z=>x+y+z)))}</Text>",
            "state xs=[record({a:1})];<Text>{xs[0].missing}</Text>",
            "state xs=[record({a:1})];<Button onClick={()=>setXs([record({a:true})])}>Bad</Button>",
            "state xs=typed_array('text',[]);<Button onClick={()=>setXs(append(xs,1))}>Bad</Button>",
            "state xs=[record({a:1})];<Text>{field(xs[0],concat('a',''))}</Text>",
            "state xs=[record({a:1}),record({b:1})];<Text>{xs}</Text>",
            "state x=record({a:1});<Text>{with_field(x,'b',2)}</Text>",
            "state x=1;state y=record({a:x});<Text>{y}</Text>",
            "state xs=[1];<Text>{map(xs,(x,x)=>x)}</Text>",
        ] {
            assert!(dsl::parse(source).is_err(), "{source}");
        }
        assert!(dsl::parse(r#"{"type":"value","label":"X","value":{"bound":"x"}}"#).is_err());
        let expr: Expr = serde_json::from_str(
            r#"{"each":"map","input":[1],"params":["n"],"body":{"op":"div","args":[1,0]}}"#,
        )
        .unwrap();
        assert!(expr.eval(&Vars::new()).is_err());
    }
    #[test]
    fn component_arguments_do_not_capture_or_rewrite_record_fields() {
        let source = "state x=10;component Demo(value){derive named=record({var:'later'});derive later=1;derive data=record({param:value});derive result=map([1],x=>x+value);<Value label='A' value={named.var}/><Value label='B' value={data.param}/><Value label='C' value={result}/> }<Demo key='m' value={x}/>";
        let Node::Document {
            state, children, ..
        } = dsl::parse(source).unwrap()
        else {
            panic!()
        };
        let Node::LocalScope {
            derived, children, ..
        } = &children[0]
        else {
            panic!()
        };
        let (vals, errors) = DerivedCache::default().evaluate(
            state.clone(),
            &DerivedPlan::compile(&state, derived).unwrap(),
        );
        assert!(errors.is_empty(), "{errors:?}");
        for (i, want) in [json!("later"), json!(10.), json!([11.])]
            .into_iter()
            .enumerate()
        {
            let Node::Value { value, .. } = &children[i] else {
                panic!()
            };
            assert_eq!(value.eval(&vals).unwrap().payload(), want);
        }
        let source = "component Demo(value){<Value label='A' value={record({type:'component',param:value})}/>}<Demo key='m' value={2}/>";
        assert!(dsl::parse(source).is_ok());
        let captured = r#"{"type":"document","components":{"Demo":{"parameters":["p"],"children":[{"type":"value","label":"A","value":{"each":"map","input":[1],"params":["x"],"body":{"param":"p"}}}]}},"children":[{"type":"component","name":"Demo","id":"m","args":{"p":{"bound":"x"}}}]}"#;
        assert!(
            dsl::parse(captured)
                .unwrap_err()
                .contains("free lambda reference")
        );
    }
    #[test]
    fn typed_dataset_and_form_payload() {
        let source = r#"{"type":"document","datasets":{"runs":{"capacity":2,"schema":{"report":{"record":{"label":"text","times":"number_vector"}}},"rows":[{"id":"a","values":{"report":{"record":{"label":"A","times":[1,2]}}}}]}},"children":[{"type":"repeat","dataset":"runs","children":[{"type":"value","label":"Mean","value":{"op":"mean","args":[{"op":"field","args":[{"var":"item_report"},"times"]}]}}]}]}"#;
        assert!(dsl::parse(source).is_ok());
        assert!(dsl::parse(&source.replace("[1,2]", "[true,false]")).is_err());
        let values = eval(
            "state rows=[record({ms:1,name:'A'})];derive empty=filter(rows,r=>false);<Text>{rows}</Text>",
        );
        let fields: Vec<dsl::Field> =
            serde_json::from_str(r#"[{"var":"rows"},{"var":"empty"}]"#).unwrap();
        let payload = dsl::form_payload(&fields, &values, "Report").unwrap();
        let data: serde_json::Value =
            serde_json::from_str(payload.split_once('\n').unwrap().1).unwrap();
        assert_eq!(
            data["values"],
            json!({"rows":[{"ms":1.,"name":"A"}],"empty":[]})
        );
    }
}
