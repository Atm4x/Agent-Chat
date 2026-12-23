use crate::environment::VarRead;
use serde::Deserialize;
use std::{borrow::Cow, collections::BTreeMap};

pub use crate::runtime_value::{RuntimeValue, Vars};
use crate::runtime_value::ValueType;
use crate::higher_order::{HigherOrder, LexicalScope};
pub const MAX_EXPRESSION_WORK:usize=50_000;
pub const MAX_VECTOR_LEN: usize = crate::number_vector::MAX_LEN;
#[cfg(test)]
use crate::number_vector::NumberVector;
pub type Datasets = BTreeMap<String, crate::collection::Dataset>;

#[derive(Clone, Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct DataRow { pub id: String, pub values: Vars }

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataColumn { pub field: String, pub label: TextProp, #[serde(default)] pub unit: TextProp, #[serde(default)] pub tone: Option<TextTone> }

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum StatusTone { Neutral, Info, Success, Warning, Danger }
fn neutral() -> StatusTone { StatusTone::Neutral }
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum TextTone { Neutral, #[serde(alias="blue",alias="accent")] Info, #[serde(alias="green")] Success, #[serde(alias="yellow")] Warning, #[serde(alias="red")] Danger, Muted, Signed }
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextRun { pub text: String, #[serde(default)] pub tone: Option<TextTone>, #[serde(default)] pub bold: bool, #[serde(default)] pub mono: bool }

#[derive(Clone, Debug)]
pub enum TextProp { Template(String), Expression(Expr) }
impl Default for TextProp { fn default()->Self { Self::Template(String::new()) } }
impl<'de> Deserialize<'de> for TextProp {
    fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        match crate::ui_source::Source::deserialize(d)? {
            crate::ui_source::Source::Text(s)=>Ok(Self::Template(s)),
            other=>Expr::decode_source(other,0).map(Self::Expression).map_err(serde::de::Error::custom),
        }
    }
}
impl TextProp {
    pub fn literal_is_blank(&self)->bool {matches!(self,Self::Template(s) if s.trim().is_empty())}
    pub fn expression(&self)->Option<&Expr>{match self{Self::Expression(e)=>Some(e),_=>None}}
    pub fn validate(&self)->Result<(),String>{match self{Self::Template(s) if s.len()>8192=>Err("Text property size limit".into()),Self::Expression(e)=>e.validate_arity(),_=>Ok(())}}
    pub fn resolve(&self,vars:&dyn VarRead)->Result<String,String>{
        let text=match self{Self::Template(s)=>interpolate(s,vars),Self::Expression(e)=>match e.eval(vars)?{RuntimeValue::Text(s)=>s,_=>return Err("Text property requires text".into())}};
        if text.len()>16384{Err("Expanded text property size limit".into())}else{Ok(text)}
    }
}

/// A categorical axis can contain ordinary text properties or an expression
/// returning a homogeneous text array. Both forms use the same projection.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum TextList {
    Items(Vec<TextProp>),
    Expression(Expr),
}
impl TextList {
    pub fn expression(&self) -> Option<&Expr> {
        match self { Self::Expression(e) => Some(e), _ => None }
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Items(items) if !(1..=MAX_VECTOR_LEN).contains(&items.len()) => Err("Invalid chart label count".into()),
            Self::Items(items) => items.iter().try_for_each(TextProp::validate),
            Self::Expression(e) => e.validate_arity(),
        }
    }
    pub fn resolve(&self, vars:&dyn VarRead) -> Result<Vec<String>, String> {
        let labels = match self {
            Self::Items(items) => items.iter().map(|p| p.resolve(vars)).collect::<Result<Vec<_>, _>>()?,
            Self::Expression(e) => {
                let v = e.eval(vars)?;
                if ValueType::of(&v) != ValueType::array(ValueType::Text) {
                    return Err("Chart labels require a text array".into());
                }
                v.array_values().ok_or("Chart labels require an array")?.into_iter().map(|v| match v {
                    RuntimeValue::Text(s) => Ok(s),
                    _ => Err("Chart labels require text".to_owned()),
                }).collect::<Result<Vec<_>, _>>()?
            }
        };
        if labels.len() > MAX_VECTOR_LEN || labels.iter().map(String::len).sum::<usize>() > 16384 {
            return Err("Chart label budget exceeded".into());
        }
        Ok(labels)
    }
}

#[derive(Clone, Debug)]
pub enum Expr {
    Array(Vec<Expr>),
    TypedArray { element: ValueType, items: Vec<Expr> },
    Record(BTreeMap<String, Expr>),
    Lit(RuntimeValue),
    Ref(Reference),
    Bound(String),
    Higher(Box<HigherOrder>),
    Call(Call),
}
impl Expr {
    /// Exact compiled expression identity. Semantic annotations are included;
    /// uncompiled higher-order expressions are deliberately not interned.
    pub fn same_compiled(&self, other:&Self)->bool {
        fn list(a:&[Expr],b:&[Expr])->bool{a.len()==b.len()&&a.iter().zip(b).all(|(a,b)|a.same_compiled(b))}
        match (self,other) {
            (Self::Array(a),Self::Array(b))=>list(a,b),
            (Self::TypedArray{element:a,items:x},Self::TypedArray{element:b,items:y})=>a==b&&list(x,y),
            (Self::Record(a),Self::Record(b))=>a.len()==b.len()&&a.iter().zip(b).all(|((ak,av),(bk,bv))|ak==bk&&av.same_compiled(bv)),
            (Self::Lit(a),Self::Lit(b))=>a.same_bits(b),
            (Self::Ref(a),Self::Ref(b))=>a.var==b.var&&a.dataset_read.get().is_some()==b.dataset_read.get().is_some(),
            (Self::Bound(a),Self::Bound(b))=>a==b,
            (Self::Higher(a),Self::Higher(b))=>a.same_compiled(b),
            (Self::Call(a),Self::Call(b))=>a.op==b.op&&list(&a.args,&b.args),
            _=>false,
        }
    }
    pub fn decode_source(source: crate::ui_source::Source, depth: usize) -> Result<Self,String> {
        use crate::ui_source::Source;
        if depth>40 {return Err("Expression nesting limit".into());}
        let items=|items:Vec<Source>|->Result<Vec<Self>,String>{
            if items.len()>MAX_VECTOR_LEN {return Err("Expression array limit (64)".into());}
            items.into_iter().map(|v|Self::decode_source(v,depth+1)).collect()
        };
        Ok(match source {
            Source::Array(a)=>Self::Array(items(a)?),
            Source::Object(mut o) if o.len()==1 && o.contains_key("record")=>{
                let Some(Source::Object(fields))=o.remove("record") else{return Err("Expected record fields".into());};
                Self::Record(fields.into_iter().map(|(k,v)|Ok((k,Self::decode_source(v,depth+1)?))).collect::<Result<_,String>>()?)
            },
            Source::Object(mut o) if o.len()==2 && o.contains_key("array_type")&&o.contains_key("items")=>{
                let element=o.remove("array_type").unwrap().decode()?;
                let Some(Source::Array(a))=o.remove("items") else{return Err("Expected typed array items".into());};
                Self::TypedArray{element,items:items(a)?}
            },
            Source::Object(o) if o.contains_key("each")=>Self::Higher(Box::new(HigherOrder::from_source(o,depth)?)),
            Source::Object(mut o) if o.len()==1&&o.contains_key("bound")=>{
                let Some(Source::Text(name))=o.remove("bound")else{return Err("Expected lexical argument name".into());};
                if !crate::higher_order::valid_parameter(&name){return Err("Invalid lexical argument".into());}
                Self::Bound(name)
            },
            Source::Object(mut o) if o.len()==1&&o.contains_key("var")=>{
                let Some(Source::Text(var))=o.remove("var") else{return Err("Expected variable name".into());};
                Self::Ref(Reference{var,dataset_read:Default::default()})
            },
            Source::Object(mut o) if o.len()==2&&o.contains_key("op")&&o.contains_key("args")=>{
                let op=o.remove("op").unwrap().decode()?;
                let Some(Source::Array(args))=o.remove("args") else{return Err("Expected operator arguments".into());};
                Self::Call(Call{op,args:items(args)?})
            },
            Source::Object(_)=>return Err("Unknown expression object".into()),
            v=>Self::Lit(v.decode()?),
        })
    }
}
impl<'de> Deserialize<'de> for Expr {
    fn deserialize<D:serde::Deserializer<'de>>(d:D)->Result<Self,D::Error>{
        Self::decode_source(crate::ui_source::Source::deserialize(d)?,0).map_err(serde::de::Error::custom)
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub var: String,
    #[serde(skip)] pub dataset_read: std::sync::OnceLock<()>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub op: Op,
    pub args: Vec<Expr>,
}
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Min,
    Max,
    Abs,
    Sqrt,
    Sin,
    Cos,
    Log,
    Exp,
    Eq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    Not,
    Concat,
    If,
    Round,
    Floor,
    Ceil,
    Tan,
    Atan2,
    Length,
    At,
    Sum,
    Mean,
    Dot,
    Append,
    ReplaceAt,
    RemoveAt,
    Slice,
    Field,
    WithField,
}
impl Op {
    fn vector_work(&self) -> usize {
        match self {
            Self::Length | Self::At | Self::Field => 1,
            Self::WithField => 512,
            Self::Sum | Self::Mean | Self::Dot | Self::Append | Self::ReplaceAt | Self::RemoveAt | Self::Slice => MAX_VECTOR_LEN,
            _ => 1,
        }
    }
    fn arity(&self)->std::ops::RangeInclusive<usize> {
        match self {
            Self::Concat=>2..=16,
            Self::If|Self::ReplaceAt|Self::Slice|Self::WithField=>3..=3,
            Self::Length|Self::Sum|Self::Mean|Self::Abs|Self::Sqrt|Self::Sin|Self::Cos|Self::Log|Self::Exp|Self::Not|Self::Round|Self::Floor|Self::Ceil|Self::Tan=>1..=1,
            _=>2..=2,
        }
    }
    fn validate_count(&self,count:usize)->Result<(),String>{
        let allowed=self.arity();
        if allowed.contains(&count){return Ok(());}
        let (min,max)=(*allowed.start(),*allowed.end());
        let range=if min==max{min.to_string()}else{format!("{min}–{max}")};
        Err(format!("Wrong operator arity: {self:?} expects {range} arguments"))
    }
    fn work(&self,count:usize)->usize{
        if matches!(self,Self::Concat){count.saturating_sub(1).max(1)}else{self.vector_work()}
    }
}
impl Expr {
    pub fn validate_arity(&self)->Result<(),String>{
        if self.cost()>MAX_EXPRESSION_WORK{return Err("Expression computation budget exceeded".into());}
        match self {
            Self::Higher(h)=>h.validate()?,
            Self::Bound(name) if !crate::higher_order::valid_parameter(name)=>return Err("Invalid lexical argument".into()),
            Self::Call(c) => {
                c.op.validate_count(c.args.len())?;
                for a in &c.args { a.validate_arity()?; }
            }
            Self::Array(v) | Self::TypedArray {items:v,..} => {
                if v.len()>MAX_VECTOR_LEN {return Err("Array length limit (64)".into());}
                for a in v {a.validate_arity()?;}
                if let Self::TypedArray{element,..}=self {if !ValueType::array(element.clone()).valid(){return Err("Invalid array type".into());}}
            }
            Self::Record(fields)=>{
                if fields.is_empty()||fields.len()>16||fields.keys().any(|k|!crate::runtime_value::field_name(k)){return Err("Invalid record fields".into());}
                for a in fields.values(){a.validate_arity()?;}
            }
            Self::Lit(v) if !v.valid(8192) => return Err("Invalid expression literal".into()),
            _ => {}
        }
        Ok(())
    }
    pub fn cost(&self) -> usize {
        (match self {
            Self::Higher(h)=>h.cost(),
            Self::Call(c) => c.op.work(c.args.len()) + c.args.iter().map(Self::cost).sum::<usize>(),
            Self::Array(v) | Self::TypedArray {items:v,..} => 1 + v.iter().map(Self::cost).sum::<usize>(),
            Self::Record(fields) => 1 + fields.values().map(Self::cost).sum::<usize>(),
            _ => 1,
        }).min(MAX_EXPRESSION_WORK+1)
    }
    pub fn refs(&self, out: &mut std::collections::BTreeSet<String>) {
        match self { Self::Higher(h)=>h.refs(out), Self::Ref(r) => {out.insert(r.var.clone());}, Self::Call(c) => for e in &c.args { e.refs(out); }, Self::Array(v) | Self::TypedArray {items:v,..} => for e in v { e.refs(out); }, Self::Record(fields)=>for e in fields.values(){e.refs(out);}, _ => {} }
    }
    pub fn eval(&self, v:&dyn VarRead) -> Result<RuntimeValue, String> {
        self.eval_in(v,&LexicalScope::empty())
    }
    pub fn eval_in(&self,v:&dyn VarRead,scope:&LexicalScope<'_>)->Result<RuntimeValue,String>{
        Ok(self.eval_value(v,scope)?.into_owned())
    }
    pub fn eval_value<'a>(&'a self,v:&'a dyn VarRead,scope:&'a LexicalScope<'_>)->Result<Cow<'a,RuntimeValue>,String>{
        let result=match self {
            Self::Higher(h)=>Cow::Owned(h.eval(v,scope)?),
            Self::Bound(name)=>Cow::Borrowed(scope.lookup(name).ok_or_else(||format!("Unbound lexical argument: {name}"))?),
            Self::Array(values) | Self::TypedArray {items:values,..} => {
                if values.len() > MAX_VECTOR_LEN { return Err("Array length limit (64)".into()); }
                let element=match self {Self::TypedArray{element,..}=>Some(element.clone()),_=>None};
                Cow::Owned(RuntimeValue::array(element,values.iter().map(|e|e.eval_in(v,scope)).collect::<Result<Vec<_>,_>>()?)?)
            }
            Self::Record(fields)=>Cow::Owned(RuntimeValue::record(fields.iter().map(|(k,e)|Ok((k.clone(),e.eval_in(v,scope)?))).collect::<Result<_,String>>()?)?),
            Self::Lit(value)=>Cow::Borrowed(value),
            Self::Ref(r)=>Cow::Borrowed(v.get(&r.var).ok_or_else(||if r.dataset_read.get().is_some(){
                format!("Dataset {} is unavailable as an expression: structural array budget exceeded",r.var)
            }else{format!("Unknown variable: {}",r.var)})?),
            Self::Call(c) if matches!(c.op,Op::If)=>{
                c.op.validate_count(c.args.len())?;
                let condition=c.args[0].eval_value(v,scope)?.boolean().ok_or("Expected boolean")?;
                c.args[if condition{1}else{2}].eval_value(v,scope)?
            },
            Self::Call(c)=>{
                c.op.validate_count(c.args.len())?;
                if c.args.len()<=3 {c.eval_operands::<3>(v,scope)?} else {c.eval_operands::<16>(v,scope)?}
            }
        };
        match result.as_ref() {
            RuntimeValue::Num(n) if !n.is_finite() || n.abs()>1e15=>Err("Numeric range exceeded".into()),
            RuntimeValue::Text(s) if s.len()>8192=>Err("Text limit exceeded".into()),
            _=>Ok(result),
        }
    }
}
impl Call {
    fn eval_operands<'a,const N:usize>(&'a self,v:&'a dyn VarRead,scope:&'a LexicalScope<'_>)->Result<Cow<'a,RuntimeValue>,String>{
        let mut operands:[Cow<'a,RuntimeValue>;N]=std::array::from_fn(|_|Cow::Owned(RuntimeValue::Bool(false)));
        for (slot,expr) in operands.iter_mut().zip(&self.args) { *slot=expr.eval_value(v,scope)?; }
        self.apply(&operands[..self.args.len()])
    }
    fn apply<'a>(&self,a:&[Cow<'a,RuntimeValue>])->Result<Cow<'a,RuntimeValue>,String>{
        let n = |i: usize| {
            a.get(i)
                .and_then(|v|v.num())
                .ok_or_else(|| "Expected number".to_string())
        };
        let b = |i: usize| {
            a.get(i)
                .and_then(|v|v.boolean())
                .ok_or_else(|| "Expected boolean".to_string())
        };
        let vector = |i:usize| a.get(i).and_then(|v|v.vector()).ok_or_else(|| "Expected numeric vector".to_string());
        let index = |i:usize, end:usize, allow_end:bool| -> Result<usize,String> {
            let x = n(i)?;
            if x < 0. || x.fract()!=0. || x > end as f64 || (!allow_end && x==end as f64) {return Err("Array index out of bounds".into());}
            Ok(x as usize)
        };
        let array_len=||a[0].array_len().ok_or_else(||"Expected array".to_owned());
        let field=||match a[1].as_ref(){RuntimeValue::Text(k)=>Ok(k),_=>Err("Expected record field name".to_owned())};
        use Op::*;
        Ok(Cow::Owned(match self.op {
            Add => RuntimeValue::Num(n(0)? + n(1)?),
            Sub => RuntimeValue::Num(n(0)? - n(1)?),
            Mul => RuntimeValue::Num(n(0)? * n(1)?),
            Div => RuntimeValue::Num(n(0)? / n(1)?),
            Rem => RuntimeValue::Num(n(0)? % n(1)?),
            Pow => RuntimeValue::Num(n(0)?.powf(n(1)?)),
            Min => RuntimeValue::Num(n(0)?.min(n(1)?)),
            Max => RuntimeValue::Num(n(0)?.max(n(1)?)),
            Abs => RuntimeValue::Num(n(0)?.abs()),
            Sqrt => RuntimeValue::Num(n(0)?.sqrt()),
            Sin => RuntimeValue::Num(n(0)?.sin()),
            Cos => RuntimeValue::Num(n(0)?.cos()),
            Log => RuntimeValue::Num(n(0)?.ln()),
            Exp => RuntimeValue::Num(n(0)?.exp()),
            Eq => RuntimeValue::Bool(a[0].as_ref() == a[1].as_ref()),
            Lt => RuntimeValue::Bool(n(0)? < n(1)?),
            Le => RuntimeValue::Bool(n(0)? <= n(1)?),
            Gt => RuntimeValue::Bool(n(0)? > n(1)?),
            Ge => RuntimeValue::Bool(n(0)? >= n(1)?),
            And => RuntimeValue::Bool(b(0)? && b(1)?),
            Or => RuntimeValue::Bool(b(0)? || b(1)?),
            Not => RuntimeValue::Bool(!b(0)?),
            Concat => {
                let mut text=String::new();
                for value in a {
                    let part=match value.as_ref(){RuntimeValue::Text(t)=>Cow::Borrowed(t.as_str()),v=>Cow::Owned(v.display())};
                    if text.len()+part.len()>8192{return Err("Text limit exceeded".into());}
                    text.push_str(&part);
                }
                RuntimeValue::Text(text)
            },
            Round => RuntimeValue::Num(n(0)?.round()),
            Floor => RuntimeValue::Num(n(0)?.floor()),
            Ceil => RuntimeValue::Num(n(0)?.ceil()),
            Tan => RuntimeValue::Num(n(0)?.tan()),
            Atan2 => RuntimeValue::Num(n(0)?.atan2(n(1)?)),
            Length => RuntimeValue::Num(array_len()? as f64),
            At => {
                let i=index(1,array_len()?,false)?;
                return match &a[0] {
                    Cow::Borrowed(v)=>v.array_at_value(i),
                    Cow::Owned(v)=>v.array_at(i).map(Cow::Owned),
                }.ok_or_else(||"Array index out of bounds".into());
            },
            Sum => RuntimeValue::Num(vector(0)?.iter().sum()),
            Mean => {let v=vector(0)?;if v.is_empty(){return Err("Mean of empty vector".into());}RuntimeValue::Num(v.iter().sum::<f64>()/v.len() as f64)},
            Dot => {let a=vector(0)?;let b=vector(1)?;if a.len()!=b.len(){return Err("Dot requires equal vector lengths".into());}RuntimeValue::Num(a.iter().zip(b).map(|(x,y)|x*y).sum())},
            Append => a[0].append(a[1].as_ref().clone())?,
            ReplaceAt => a[0].replace_at(index(1,array_len()?,false)?,a[2].as_ref().clone())?,
            RemoveAt => a[0].remove_at(index(1,array_len()?,false)?)?,
            Slice => a[0].slice(index(1,array_len()?,true)?,index(2,array_len()?,true)?)?,
            Field => {
                let key=field().map_err(|_|"Unknown record field")?;
                return match &a[0] {
                    Cow::Borrowed(v)=>v.fields().and_then(|r|r.get(key)).map(Cow::Borrowed),
                    Cow::Owned(v)=>v.fields().and_then(|r|r.get(key)).cloned().map(Cow::Owned),
                }.ok_or_else(||"Unknown record field".into());
            },
            WithField => {let mut fields=a[0].fields().ok_or("Expected record")?.clone();let key=field()?;let current=fields.get(key).ok_or("Unknown record field")?;if !current.same_kind(&a[2]){return Err("Record field type mismatch".into());}fields.insert(key.clone(),a[2].as_ref().clone());RuntimeValue::record_with_type(fields,ValueType::of(&a[0]))?},
            If => unreachable!(),
        }))
    }
}

/// A bounded list of authored items or a typed array expression.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ItemList<T> {
    Items(Vec<T>),
    Expression(Expr),
}
impl<T> ItemList<T> {
    pub fn literal(&self) -> &[T] {
        match self { Self::Items(items) => items, Self::Expression(_) => &[] }
    }
    pub fn expression(&self) -> Option<&Expr> {
        match self { Self::Expression(e) => Some(e), _ => None }
    }
    pub fn validate_count(&self, max: usize) -> Result<(), String> {
        match self {
            Self::Items(items) if !(1..=max).contains(&items.len()) => Err("Invalid visual item count".into()),
            Self::Items(_) => Ok(()),
            Self::Expression(e) => e.validate_arity(),
        }
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub label: TextProp,
    pub value: Expr,
    #[serde(default)] pub tone: Option<TextTone>,
    #[serde(default)]
    pub unit: String,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bar {
    pub label: TextProp,
    pub value: Expr,
    #[serde(default)] pub id: Option<String>,
    #[serde(default)] pub color: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterfallStep {
    pub label: TextProp,
    pub value: Expr,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub name: TextProp,
    pub values: Expr,
    #[serde(default)] pub id: Option<String>,
    #[serde(default)] pub color: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlotSeries {
    pub name: TextProp,
    pub value: Expr,
    #[serde(default)]
    pub band: Option<[Expr; 2]>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub points: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tab {
    pub label: TextProp,
    pub value: String,
    pub children: Vec<Node>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub label: TextProp,
    pub value: String,
    #[serde(default)]
    pub description: TextProp,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum ChoiceItem {
    Text(String),
    Record(Choice),
}
impl ChoiceItem {
    pub fn value(&self) -> &str {
        match self { Self::Text(s) => s, Self::Record(c) => &c.value }
    }
    pub fn text_props(&self) -> Vec<&TextProp> {
        match self { Self::Text(_) => vec![], Self::Record(c) => vec![&c.label, &c.description] }
    }
}
pub type ChoiceList = ItemList<ChoiceItem>;
impl ChoiceList {
    pub fn validate_choices(&self, max: usize) -> Result<(), String> {
        self.validate_count(max)?;
        let mut ids = std::collections::BTreeSet::new();
        for choice in self.literal() {
            if !ids.insert(choice.value()) || choice.value().is_empty() || choice.value().len() > 1024 {
                return Err("Choice values must be unique, nonempty, and at most 1024 bytes".into());
            }
            if match choice { ChoiceItem::Text(s) => s.trim().is_empty(), ChoiceItem::Record(c) => c.label.literal_is_blank() } {
                return Err("Choice labels must be nonempty".into());
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldCheck {
    pub valid: Expr,
    pub message: TextProp,
}
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub source: Expr,
    pub label: Option<TextProp>,
    pub when: Option<Expr>,
    pub required: bool,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub checks: Vec<FieldCheck>,
    pub row_checks: Vec<FieldCheck>,
}
impl<'de> Deserialize<'de> for Field {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            var: Option<String>,
            value: Option<Expr>,
            name: Option<String>,
            label: Option<TextProp>,
            when: Option<Expr>,
            #[serde(default)] required: bool,
            min: Option<f64>,
            max: Option<f64>,
            #[serde(default)] checks: Vec<FieldCheck>,
            #[serde(default)] row_checks: Vec<FieldCheck>,
        }
        let wire = Wire::deserialize(d)?;
        let (name, source) = match (wire.var, wire.value) {
            (Some(var), None) => {
                if !crate::runtime_value::field_name(&var) { return Err(serde::de::Error::custom("Invalid form variable")); }
                (wire.name.unwrap_or_else(|| var.clone()), Expr::Ref(Reference { var, dataset_read: Default::default() }))
            },
            (None, Some(value)) => (wire.name.ok_or_else(|| serde::de::Error::custom("Expression form field requires a name"))?, value),
            _ => return Err(serde::de::Error::custom("Form field requires exactly one of var or value")),
        };
        let field = Self { name, source, label: wire.label, when: wire.when, required: wire.required, min: wire.min, max: wire.max, checks: wire.checks, row_checks: wire.row_checks };
        field.validate().map_err(serde::de::Error::custom)?;
        Ok(field)
    }
}
impl Field {
    fn validate(&self) -> Result<(), String> {
        if !crate::runtime_value::field_name(&self.name) { return Err("Invalid form field name (1–48 ASCII letters, digits or underscores)".into()); }
        if self.min.zip(self.max).is_some_and(|(a,b)| a>b) || [self.min,self.max].into_iter().flatten().any(|n| !n.is_finite()) { return Err("Invalid form field bounds".into()); }
        if let Some(label)=&self.label { label.validate()?; if label.literal_is_blank() {return Err("Form field label cannot be blank".into());} }
        if self.checks.len()>4 || self.row_checks.len()>4 { return Err("Form field supports at most four field checks and four row checks".into()); }
        if self.row_check_cost()>MAX_EXPRESSION_WORK {return Err("Form row validation computation budget exceeded".into());}
        for check in self.checks.iter().chain(&self.row_checks) {
            check.valid.validate_arity()?;
            check.message.validate()?;
            if check.message.literal_is_blank() { return Err("Form validation message cannot be blank".into()); }
        }
        if let Some(when)=&self.when {when.validate_arity()?;}
        self.source.validate_arity()
    }
    fn row_check_cost(&self)->usize {
        MAX_VECTOR_LEN * self.row_checks.iter().map(|check|1+check.valid.cost()+check.message.expression().map_or(1,Expr::cost)).sum::<usize>()
    }
    fn assess(&self, vars:&dyn VarRead) -> Option<FieldReport> {
        let mut report=FieldReport {name:self.name.clone(), label:self.name.clone(), value:None, issues:vec![], row_issues:Default::default()};
        if let Some(when)=&self.when {
            match when.eval(vars).and_then(|v|v.boolean().ok_or_else(||"Expected boolean".into())) {
                Ok(false)=>return None,
                Ok(true)=>{},
                Err(e)=>{report.issues.push(format!("{}: inclusion unavailable ({e})",self.name));return Some(report);},
            }
        }
        match self.label.as_ref().map(|p|p.resolve(vars)).transpose() {
            Ok(Some(label)) if !label.trim().is_empty() && label.len()<=256 => report.label=label,
            Ok(None)=>{},
            _=>report.issues.push(format!("Invalid label for form field {}", self.name)),
        }
        let label=&report.label;
        let v=match self.source.eval(vars) {
            Ok(v)=>v,
            Err(e)=>{report.issues.push(format!("{label}: {e}"));return Some(report);},
        };
        if self.required && (matches!(&v, RuntimeValue::Text(s) if s.trim().is_empty()) || v.array_len()==Some(0)) {
            report.issues.push(format!("{label} is required"));
        }
        if self.required && matches!(v, RuntimeValue::Bool(false)) { report.issues.push(format!("{label} must be selected")); }
        if self.min.is_some() || self.max.is_some() {
            match v.num() {
                Some(n) if self.min.is_some_and(|min|n<min)||self.max.is_some_and(|max|n>max) => report.issues.push(format!("{label} is outside its allowed range")),
                Some(_)=>{},
                None=>report.issues.push(format!("{label} must be numeric")),
            }
        }
        report.issues.extend(self.checks.iter().filter_map(|check|check.issue(vars,label)));
        if !self.row_checks.is_empty() {
            match keyed_form_rows(&v) {
                Ok(rows)=>{
                    for (id,row) in rows {
                        let local=crate::environment::InlineBindings([("form_row",row)]);
                        let env=crate::environment::Overlay{parent:vars,local:&local};
                        let issues=self.row_checks.iter().filter_map(|check|check.issue(&env,label)).collect::<Vec<_>>();
                        if !issues.is_empty(){report.row_issues.insert(id,issues);}
                    }
                },
                Err(error)=>report.issues.push(format!("{label}: {error}")),
            }
        }
        let value=v.payload();
        match serde_json::to_string(&value) {
            Ok(json)=>report.value=Some(ProjectedValue{value,json}),
            Err(e)=>report.issues.push(format!("{label}: {e}")),
        }
        Some(report)
    }
}
impl FieldCheck {
    fn issue(&self,vars:&dyn VarRead,label:&str)->Option<String>{
        match self.valid.eval(vars).and_then(|v|v.boolean().ok_or_else(||"Expected boolean".into())) {
            Ok(true)=>None,
            Ok(false)=>Some(match self.message.resolve(vars) {
                Ok(message) if !message.trim().is_empty() && message.len()<=256=>message,
                _=>format!("{label}: invalid validation message"),
            }),
            Err(e)=>Some(format!("{label}: validation unavailable ({e})")),
        }
    }
}
fn keyed_form_rows(value:&RuntimeValue)->Result<Vec<(String,RuntimeValue)>,String>{
    let rows=value.array_values().ok_or("Row validation requires a record array")?;
    let mut ids=std::collections::BTreeSet::new();
    rows.into_iter().map(|row| {
        let Some(RuntimeValue::Text(id))=row.fields().and_then(|f|f.get("id")) else{return Err("Row validation requires text id on each record".into());};
        if !crate::collection::valid_id(id)||!ids.insert(id.clone()){return Err("Row validation requires unique valid record IDs".into());}
        Ok((id.clone(),row))
    }).collect()
}
#[derive(Clone, Debug)]
pub struct ProjectedValue {
    value: serde_json::Value,
    pub json: String,
}
#[derive(Clone, Debug)]
pub struct FieldReport {
    pub name: String,
    pub label: String,
    pub value: Option<ProjectedValue>,
    pub issues: Vec<String>,
    pub row_issues: BTreeMap<String,Vec<String>>,
}
impl FieldReport {
    pub fn first_issue(&self)->Option<&String>{self.issues.first().or_else(||self.row_issues.values().find_map(|issues|issues.first()))}
    pub fn feedback(&self,row:Option<&str>)->&[String]{
        match row {Some(id)=>self.row_issues.get(id).map(Vec::as_slice).unwrap_or_default(),None=>&self.issues}
    }
}
#[derive(Clone, Debug)]
pub struct FormReport {
    pub fields: Vec<FieldReport>,
    pub payload: Result<String,String>,
}
impl FormReport {
    pub fn into_projection(self)->Result<FormProjection,String> {
        let payload=self.payload?;
        let fields=self.fields.into_iter().map(|f| {
            let ProjectedValue{value,json}=f.value.ok_or("Form field value unavailable")?;
            Ok(ProjectedField{name:f.name,label:f.label,value,json})
        }).collect::<Result<Vec<_>,String>>()?;
        Ok(FormProjection{fields,payload})
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedField {
    pub name: String,
    pub label: String,
    pub value: serde_json::Value,
    pub json: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct FormProjection {
    pub fields: Vec<ProjectedField>,
    pub payload: String,
}
impl FormProjection {
    #[cfg(feature="desktop")]
    pub fn revision(&self) -> String {
        let mut digest=ring::digest::Context::new(&ring::digest::SHA256);
        digest.update(&(self.payload.len() as u64).to_le_bytes());
        digest.update(self.payload.as_bytes());
        for field in &self.fields {
            for text in [&field.name,&field.label] {
                digest.update(&(text.len() as u64).to_le_bytes());
                digest.update(text.as_bytes());
            }
        }
        digest.finish().as_ref().iter().map(|b|format!("{b:02x}")).collect()
    }
}
pub fn form_report(fields: &[Field], vars:&dyn VarRead, title: &str) -> FormReport {
    let fields=fields.iter().filter_map(|field|field.assess(vars)).collect::<Vec<_>>();
    let payload=(|| {
        if fields.is_empty(){return Err("Form has no active fields".into());}
        let mut values=serde_json::Map::new();
        for field in &fields {
            if let Some(issue)=field.first_issue(){return Err(issue.clone());}
            let value=&field.value.as_ref().ok_or("Form field value unavailable")?.value;
            if values.insert(field.name.clone(),value.clone()).is_some(){return Err(format!("Duplicate form field: {}",field.name));}
        }
        let data=serde_json::json!({"form":title,"values":values});
        let message=format!("Form submission:\n{}",serde_json::to_string(&data).map_err(|e|e.to_string())?);
        if message.len()>65536{return Err("Form payload exceeds message limit".into());}
        Ok(message)
    })();
    FormReport{fields,payload}
}
pub fn form_projection(fields: &[Field], vars:&dyn VarRead, title: &str) -> Result<FormProjection, String> {
    form_report(fields,vars,title).into_projection()
}
#[cfg(test)]
pub fn form_payload(fields: &[Field], vars:&dyn VarRead, title: &str) -> Result<String, String> {
    Ok(form_projection(fields, vars, title)?.payload)
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParametricSeries {
    pub name: TextProp,
    pub x: Expr,
    pub y: Expr,
    #[serde(default)]
    pub color: Option<String>,
}
fn plot_height() -> Expr {
    crate::numeric_prop::literal(245.)
}
fn resolution() -> usize {
    32
}
fn image_height() -> f32 {
    220.
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonTone {
    Primary,
    Secondary,
    Quiet,
}
#[derive(Clone, Debug, Default)]
pub struct ChangeHandler {
    pub values: BTreeMap<String, Expr>,
    pub edits: Vec<crate::collection::EditStep>,
}
impl ChangeHandler {
    pub fn is_empty(&self) -> bool { self.values.is_empty() && self.edits.is_empty() }
    pub fn expressions(&self) -> impl Iterator<Item=&Expr> {
        self.values.values().chain(self.edits.iter().flat_map(|step|step.edit.expressions()))
    }
    pub fn operation_count(&self) -> usize { self.values.len() + self.edits.len() }
    pub fn validate_binding(&self, var: &str) -> Result<(), String> {
        if self.values.len() + self.edits.len() > 16 || self.values.contains_key(var) {
            return Err("Invalid change transaction (bound variable is assigned automatically; max 16 additional operations)".into());
        }
        Ok(())
    }
}
impl<'de> Deserialize<'de> for ChangeHandler {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use crate::ui_source::Source;
        let source = Source::deserialize(d)?;
        // Legacy assignment maps remain valid, including state named `kind`.
        if let Ok(values) = source.clone().decode::<BTreeMap<String, Expr>>() {
            return Ok(Self { values, edits: vec![] });
        }
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum Wire { Transaction { values: BTreeMap<String, Expr>, edits: Vec<crate::collection::EditStep> } }
        match source.decode::<Wire>().map_err(serde::de::Error::custom)? {
            Wire::Transaction { values, edits } => Ok(Self { values, edits }),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Set { var: String, value: Expr },
    Batch { values: BTreeMap<String, Expr> },
    Transaction {
        #[serde(default)] values: BTreeMap<String, Expr>,
        #[serde(default)] edits: Vec<crate::collection::EditStep>,
    },
    Reset,
    EditCollection { dataset: String, edit: crate::collection::CollectionEdit },
    Send { message: String },
}
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mark {
    Line {
        from: [Expr; 2],
        to: [Expr; 2],
        #[serde(default = "stroke")]
        width: f32,
        #[serde(default = "accent")]
        color: String,
    },
    Rect {
        at: [Expr; 2],
        size: [Expr; 2],
        #[serde(default = "accent")]
        color: String,
    },
    Circle {
        center: [Expr; 2],
        radius: Expr,
        #[serde(default = "accent")]
        color: String,
    },
    Polyline {
        points: Vec<[Expr; 2]>,
        #[serde(default = "stroke")]
        width: f32,
        #[serde(default = "accent")]
        color: String,
    },
}
fn stroke() -> f32 {
    2.0
}
fn accent() -> String {
    "#9bbce7".into()
}
fn step() -> Expr {
    crate::numeric_prop::literal(1.)
}
fn gap() -> Expr {
    crate::numeric_prop::literal(10.)
}
fn grid_cols() -> Expr {
    crate::numeric_prop::literal(2.)
}
fn chart_height() -> Expr {
    crate::numeric_prop::literal(150.)
}
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum PopupPlacement { #[default] BottomStart, BottomEnd, TopStart, TopEnd, Left, Right }
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Node {
    Document {
        #[serde(default)]
        state: Vars,
        #[serde(default)] derived: BTreeMap<String, Expr>,
        #[serde(default)] datasets: Datasets,
        #[serde(skip)] dataset_reads: std::sync::OnceLock<std::collections::BTreeSet<String>>,
        children: Vec<Node>,
    },
    LocalScope { #[serde(default)] state: Vars, #[serde(default)] derived: BTreeMap<String, Expr>, children: Vec<Node> },
    Box { style: crate::layout_model::BoxStyle, children: Vec<Node> },
    Typography { spec: crate::layout_model::Typography },
    SegmentBar { spec: crate::layout_model::SegmentBar },
    FileTree { spec: crate::workspace_model::TreeSpec },
    Diff { spec: crate::workspace_model::DiffSpec },
    DiffRef { snapshot_id: String },
    ImageComparison { spec: crate::image_comparison::ComparisonSpec },
    Icon { spec: crate::layout_model::IconSpec },
    Benchmark { spec: crate::workspace_model::BenchmarkSpec },
    Column {
        #[serde(default = "gap")]
        gap: Expr,
        children: Vec<Node>,
    },
    Row {
        #[serde(default = "gap")]
        gap: Expr,
        children: Vec<Node>,
    },
    Grid {
        #[serde(default = "grid_cols")]
        columns: Expr,
        children: Vec<Node>,
    },
    Card {
        #[serde(default)]
        title: TextProp,
        children: Vec<Node>,
    },
    Text {
        text: String,
        #[serde(default)]
        tone: Option<String>,
    },
    ComputedText { value: Expr, #[serde(default)] tone: Option<String> },
    RichText { runs: Vec<TextRun> },
    Markdown {
        text: String,
    },
    Math {
        tex: String,
    },
    Divider,
    Badge { text: String, #[serde(default="neutral")] tone: StatusTone },
    Callout { title: TextProp, #[serde(default="neutral")] tone: StatusTone, children: Vec<Node> },
    Repeat { #[serde(alias="dataset")] source: crate::collection::RowSource, #[serde(default)] alias: Option<String>, #[serde(default)] filter: Option<Expr>, #[serde(default)] style: Option<crate::layout_model::BoxStyle>, children: Vec<Node> },
    DataTable { #[serde(alias="dataset")] source: crate::collection::RowSource, columns: Vec<DataColumn>, #[serde(default)] query: Option<String>, #[serde(default)] sort: Option<String>, #[serde(default)] selection: Option<String> },
    Waterfall { title: TextProp, items: Vec<WaterfallStep>, #[serde(default)] unit: String },
    Section {
        title: TextProp,
        #[serde(default)]
        description: TextProp,
        children: Vec<Node>,
    },
    Tabs { var: String, tabs: Vec<Tab>, #[serde(default)] on_change: ChangeHandler },
    Carousel { var: String, slides: Vec<Tab>, #[serde(default)] on_change: ChangeHandler },
    Popover { label: TextProp, #[serde(default)] placement: PopupPlacement, children: Vec<Node> },
    Tooltip { text: String, children: Vec<Node> },
    Disclosure { var: String, title: TextProp, #[serde(default)] indent: bool, children: Vec<Node>, #[serde(default)] on_change: ChangeHandler },
    Graphics { spec: crate::graphics_model::GraphicsSpec },
    Flowchart { spec: crate::spatial_model::FlowSpec },
    Surface3d { spec: crate::spatial_model::SurfaceSpec },
    ChoiceCards { spec: crate::choice_ui::ChoiceSpec },
    Quiz { spec: crate::choice_ui::QuizSpec },
    Radio { var: String, label: TextProp, options: ChoiceList, #[serde(default)] on_change: ChangeHandler },
    Switch { var: String, label: TextProp, #[serde(default)] description: TextProp, #[serde(default)] on_change: ChangeHandler },
    FieldFeedback { field: String, #[serde(default)] row_id: Option<Expr>, children: Vec<Node> },
    Form { title: TextProp, submit_label: TextProp, fields: Vec<Field>, #[serde(default)] children: Vec<Node> },
    Donut { title: TextProp, items: ItemList<Bar> },
    Parametric {
        title: TextProp,
        #[serde(default)] x_label: TextProp,
        #[serde(default)] y_label: TextProp,
        domain: Expr,
        series: Vec<ParametricSeries>,
        #[serde(default = "plot_height")] height: Expr,
    },
    Value {
        label: TextProp,
        value: Expr,
        #[serde(default)] tone: Option<TextTone>,
        #[serde(default)]
        unit: String,
    },
    Metrics {
        items: ItemList<Metric>,
    },
    Bars {
        title: TextProp,
        items: ItemList<Bar>,
    },
    LineChart {
        title: TextProp,
        labels: TextList,
        series: ItemList<Series>,
        #[serde(default = "chart_height")]
        height: Expr,
    },
    Table {
        columns: Vec<TextProp>,
        rows: Vec<Vec<Expr>>,
        #[serde(default)] tones: Vec<Option<TextTone>>,
        #[serde(default)] style: crate::layout_model::TableStyle,
        #[serde(default)] weights: Vec<f32>,
    },
    Progress {
        label: TextProp,
        value: Expr,
        #[serde(default = "one")]
        max: Expr,
    },
    Slider {
        var: String,
        label: TextProp,
        min: Expr,
        max: Expr,
        #[serde(default = "step")]
        step: Expr,
        #[serde(default)] on_change: ChangeHandler,
    },
    Checkbox {
        var: String,
        label: TextProp,
        #[serde(default)] on_change: ChangeHandler,
    },
    Select {
        var: String,
        label: TextProp,
        options: ChoiceList,
        #[serde(default)] on_change: ChangeHandler,
    },
    Input {
        var: String,
        label: TextProp,
        #[serde(default)]
        placeholder: TextProp,
        #[serde(default)] on_change: ChangeHandler,
    },
    Button {
        label: TextProp,
        action: Action,
        #[serde(default)]
        tone: Option<ButtonTone>,
        #[serde(default)]
        disabled: Option<Expr>,
    },
    If {
        condition: Expr,
        then: Vec<Node>,
        #[serde(default)]
        otherwise: Vec<Node>,
    },
    Plot {
        title: TextProp,
        #[serde(default)]
        x_label: TextProp,
        #[serde(default)]
        y_label: TextProp,
        domain: Expr,
        series: Vec<PlotSeries>,
        #[serde(default = "plot_height")]
        height: Expr,
    },
    Heatmap {
        title: TextProp,
        #[serde(default)]
        x_label: TextProp,
        #[serde(default)]
        y_label: TextProp,
        x_domain: Expr,
        y_domain: Expr,
        value: Expr,
        #[serde(default = "resolution")]
        resolution: usize,
        #[serde(default = "plot_height")]
        height: Expr,
    },
    Image {
        source: String,
        #[serde(default)]
        alt: String,
        #[serde(default)]
        caption: String,
        #[serde(default = "image_height")]
        height: f32,
    },
    ArtifactImage {
        artifact_id: String,
        #[serde(default)]
        alt: String,
        #[serde(default)]
        caption: String,
        #[serde(default = "image_height")]
        height: f32,
    },
    Scene {
        width: f32,
        height: f32,
        marks: Vec<Mark>,
    },
}
impl Node {
    pub fn numeric_props(&self)->Vec<(&Expr, crate::numeric_prop::Rule, &'static str)> {
        use crate::numeric_prop::{Rule,SliderRange};
        match self {
            Self::Row{gap,..}|Self::Column{gap,..}=>vec![(gap,Rule::Inclusive(0.,24.),"Layout gap")],
            Self::Grid{columns,..}=>vec![(columns,Rule::Integer(1,4),"Grid columns")],
            Self::Slider{min,max,step,..}=>vec![(min,SliderRange::LIMIT,"Slider min"),(max,SliderRange::LIMIT,"Slider max"),(step,Rule::Positive,"Slider step")],
            Self::Progress{max,..}=>vec![(max,Rule::Positive,"Progress max")],
            Self::LineChart{height,..}=>vec![(height,Rule::Inclusive(80.,360.),"LineChart height")],
            Self::Plot{height,..}|Self::Heatmap{height,..}|Self::Parametric{height,..}=>vec![(height,Rule::Inclusive(120.,360.),"Plot height")],
            _=>vec![],
        }
    }
    pub fn domain_props(&self)->Vec<&Expr> {
        match self {
            Self::Plot{domain,..}|Self::Parametric{domain,..}=>vec![domain],
            Self::Heatmap{x_domain,y_domain,..}=>vec![x_domain,y_domain],
            _=>vec![],
        }
    }
    pub fn text_props(&self)->Vec<&TextProp>{
        use Node::*;
        match self {
            Card{title,..}|Callout{title,..}|Disclosure{title,..}=>vec![title],
            Bars{title,items,..}|Donut{title,items,..}=>std::iter::once(title).chain(items.literal().iter().map(|b|&b.label)).collect(),
            Waterfall{title,items,..}=>std::iter::once(title).chain(items.iter().map(|b|&b.label)).collect(),
            Metrics{items}=>items.literal().iter().map(|m|&m.label).collect(),
            Table{columns,..}=>columns.iter().collect(),
            DataTable{columns,..}=>columns.iter().flat_map(|c|[&c.label,&c.unit]).collect(),
            Tabs{tabs,..}|Carousel{slides:tabs,..}=>tabs.iter().map(|t|&t.label).collect(),
            Radio{label,options,..}|Select{label,options,..}=>std::iter::once(label).chain(options.literal().iter().flat_map(ChoiceItem::text_props)).collect(),
            LineChart{title,labels,series,..}=>{
                let mut props=vec![title];
                if let TextList::Items(items)=labels {props.extend(items);}
                props.extend(series.literal().iter().map(|s|&s.name)); props
            },
            Parametric{title,x_label,y_label,series,..}=>vec![title,x_label,y_label].into_iter().chain(series.iter().map(|s|&s.name)).collect(),
            Plot{title,x_label,y_label,series,..}=>vec![title,x_label,y_label].into_iter().chain(series.iter().map(|s|&s.name)).collect(),
            Heatmap{title,x_label,y_label,..}=>vec![title,x_label,y_label],
            Section{title,description,..}=>vec![title,description],
            Switch{label,description,..}=>vec![label,description],
            Form{title,submit_label,fields,..}=>vec![title,submit_label].into_iter().chain(fields.iter().flat_map(|f|f.label.iter().chain(f.checks.iter().map(|check|&check.message)))).collect(),
            Input{label,placeholder,..}=>vec![label,placeholder],
            Value{label,..}|Progress{label,..}|Slider{label,..}|Checkbox{label,..}|Button{label,..}|Popover{label,..}=>vec![label],
            _=>vec![],
        }
    }
}
pub fn valid_artifact_image_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i,b)| {
        if matches!(i,8|13|18|23) { b == b'-' }
        else { b.is_ascii_digit() || matches!(b,b'a'..=b'f') }
    })
}

fn one() -> Expr {
    crate::numeric_prop::literal(1.)
}
fn bound(v: &crate::ui_source::Source, depth: usize, n: &mut usize) -> Result<(), String> {
    *n += 1;
    if depth > 40 || *n > 12000 {
        return Err("Document complexity limit".into());
    }
    match v {
        crate::ui_source::Source::Array(a) => {
            if a.len() > 512 {
                return Err("Array limit".into());
            }
            for x in a {
                bound(x, depth + 1, n)?
            }
        }
        crate::ui_source::Source::Object(a) => {
            if a.len() > 64 {
                return Err("Object limit".into());
            }
            for x in a.values() {
                bound(x, depth + 1, n)?
            }
        }
        _ => {}
    }
    Ok(())
}
pub fn authoring_source(src: &str) -> Result<crate::ui_source::Source, String> {
    if src.len() > 65536 { return Err("Visual block exceeds message byte limit (64 KiB)".into()); }
    if crate::ui_jsx::recognizes(src) { crate::ui_jsx::lower(src) }
    else { crate::ui_json::decode(src) }
}
pub fn parse(src: &str) -> Result<Node, String> {
    let mut node=validated_node(src)?;
    crate::expression_memo::intern_document(&mut node);
    Ok(node)
}
pub fn validated_node(src:&str)->Result<Node,String>{
    validated_node_with_budget(src).map(|(node,_)|node)
}

#[derive(serde::Serialize)]
pub struct VisualBudget {
    pub source_bytes: usize,
    pub lowered_bytes: usize,
    pub expanded_bytes: usize,
    pub layout_nodes: usize,
    pub evaluation_cost: usize,
}

pub fn validated_node_with_budget(src:&str)->Result<(Node,VisualBudget),String>{
    let v = authoring_source(src)?;
    bound(&v, 0, &mut 0)?;
    let lowered_bytes=if crate::ui_jsx::recognizes(src){v.encoded_size()?}else{src.len()};
    if src.len().max(lowered_bytes)>32768 && v.get("type").and_then(crate::ui_source::Source::as_str) != Some("diff") {
        return Err(format!("Visual block limit (32 KiB): source {} bytes, lowered {} bytes, limit 32768; standalone diff reviews may use the message byte budget",src.len(),lowered_bytes));
    }
    let v=crate::components::compile(v)?;
    bound(&v,0,&mut 0)?;
    let expanded_bytes=v.encoded_size()?;
    if expanded_bytes>65536{return Err(format!("Expanded visual document size limit: {expanded_bytes}/65536 bytes"));}
    let node: Node = v.decode()?;
    let mut count = 0;
    validate(&node, 0, &mut count, false)?;
    crate::data_ui::validate_document(&node)?;
    crate::semantic::validate(&node)?;
    let evaluation_cost=plot_cost(&node);
    if evaluation_cost > 250_000 {
        return Err(format!("Plot computation budget exceeded: {evaluation_cost}/250000"));
    }
    Ok((node,VisualBudget {source_bytes:src.len(),lowered_bytes,expanded_bytes,
        layout_nodes:count,evaluation_cost}))
}
fn plot_cost(n: &Node) -> usize {
    let props=n.text_props().into_iter().filter_map(TextProp::expression).map(Expr::cost).sum::<usize>();
    props + n.numeric_props().iter().map(|(e,_,_)|e.cost()).sum::<usize>() + n.domain_props().iter().map(|e|e.cost()).sum::<usize>() + match n {
        Node::LineChart {labels,series,..} => labels.expression().map_or(0,Expr::cost) + series.expression().map_or(0,Expr::cost) + series.literal().iter().map(|s|s.values.cost()).sum::<usize>(),
        Node::Radio {options,..} | Node::Select {options,..} => options.expression().map_or(0,Expr::cost),
        Node::Metrics {items} => items.expression().map_or(0,Expr::cost) + items.literal().iter().map(|m|m.value.cost()).sum::<usize>(),
        Node::Bars {items,..} | Node::Donut {items,..} => items.expression().map_or(0,Expr::cost) + items.literal().iter().map(|b|b.value.cost()).sum::<usize>(),
        Node::Surface3d {spec} => spec.cost(),
        Node::Graphics {spec} => spec.cost(),
        Node::Plot { series, .. } => {
            121 * series
                .iter()
                .map(|s| {
                    s.value.cost()
                        + s.band
                            .as_ref()
                            .map(|b| b[0].cost() + b[1].cost())
                            .unwrap_or(0)
                })
                .sum::<usize>()
        }
        Node::Heatmap {
            resolution, value, ..
        } => resolution * resolution * value.cost(),
        Node::Parametric { series, .. } => 241 * series.iter().map(|s| s.x.cost() + s.y.cost()).sum::<usize>(),
        Node::Tabs { tabs, .. } | Node::Carousel { slides: tabs, .. } => tabs.iter().map(|t| t.children.iter().map(plot_cost).sum()).max().unwrap_or(0),
        Node::Repeat { children, style, source, filter, .. } => source.expression_cost() + 12 * filter.as_ref().map_or(0,Expr::cost) + style.as_ref().map_or(0,crate::layout_model::BoxStyle::expression_cost) + 12 * children.iter().map(plot_cost).sum::<usize>(),
        Node::DataTable {source,..} => source.expression_cost(),
        Node::Form {fields,children,..} => fields.iter().map(|f|f.source.cost()+f.when.as_ref().map_or(0,Expr::cost)+f.checks.iter().map(|check|check.valid.cost()).sum::<usize>()+f.row_check_cost()).sum::<usize>() + children.iter().map(plot_cost).sum::<usize>(),
        Node::Box { children, style } => style.expression_cost() + children.iter().map(plot_cost).sum::<usize>(),
        Node::Document { children, .. }
        | Node::LocalScope { children, .. }
        | Node::Callout { children, .. }
        | Node::Column { children, .. }
        | Node::Row { children, .. }
        | Node::Card { children, .. }
        | Node::Section { children, .. }
        | Node::Disclosure { children, .. }
        | Node::Popover { children, .. }
        | Node::Tooltip { children, .. }
        | Node::Grid { children, .. } => children.iter().map(plot_cost).sum(),
        Node::FieldFeedback {row_id,children,..}=>row_id.as_ref().map_or(0,Expr::cost)+children.iter().map(plot_cost).sum::<usize>(),
        Node::If {
            then, otherwise, ..
        } => then
            .iter()
            .map(plot_cost)
            .sum::<usize>()
            .max(otherwise.iter().map(plot_cost).sum()),
        _ => 0,
    }
}
fn validate(n: &Node, depth: usize, count: &mut usize, in_popup: bool) -> Result<(), String> {
    *count += 1;
    for prop in n.text_props(){prop.validate()?;}
    for (expr,rule,name) in n.numeric_props(){rule.validate(expr,name)?;}
    for expr in n.domain_props(){crate::numeric_prop::validate_domain(expr)?;}
    if depth > 12 || *count > 128 {
        return Err(format!("Layout node limit: depth {depth}/12, nodes visited {count}/128"));
    }
    let fail = || Err("Invalid visual component dimensions or count".to_string());
    if in_popup && matches!(n, Node::Popover { .. }) { return Err("Nested popovers are not supported".into()); }
    let in_popup = in_popup || matches!(n, Node::Popover { .. });
    let children = match n {
        Node::Box {style,children} => {style.validate()?;children},
        Node::Typography {spec} => {spec.validate()?;return Ok(());},
        Node::SegmentBar {spec} => {spec.validate()?;return Ok(());},
        Node::FileTree {spec} => {spec.compile()?;return Ok(());},
        Node::Diff {spec} => {spec.validate()?;return Ok(());},
        Node::DiffRef {snapshot_id} => {if depth!=0||!crate::workspace_model::valid_snapshot_id(snapshot_id){return Err("diff_ref must be a standalone visual block with a valid snapshot ID".into());}return Ok(());},
        Node::ImageComparison {spec} => {if depth!=0{return Err("image_comparison must be a standalone visual block".into());}spec.validate()?;return Ok(());},
        Node::Icon {spec} => {spec.validate()?;return Ok(());},
        Node::Benchmark {spec} => {spec.validate()?;return Ok(());},
        Node::Graphics {spec} => {spec.validate()?;return Ok(());},
        Node::Flowchart {spec} => {spec.validate()?;return Ok(());},
        Node::Surface3d {spec} => {spec.validate()?;return Ok(());},
        Node::Document { state, children, .. } => {
            if depth > 0
                || state.len() > 32
                || state.iter().any(|(k, v)| {
                    k.is_empty()
                        || k.len() > 48
                        || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                        || !v.valid(1024)
                })
            {
                return fail();
            }
            children
        }
        Node::LocalScope { state, derived, children } => {
            if (state.is_empty() && derived.is_empty()) || derived.len()>8 || state.len()>8 || state.iter().any(|(k,v)| k.is_empty() || k.len()>48 || !k.bytes().all(|c|c.is_ascii_alphanumeric()||c==b'_') || !v.valid(1024)) {return fail();}
            children
        },
        Node::Popover { label, children, .. } => {if matches!(label,TextProp::Template(s) if s.trim().is_empty()||s.len()>256) || children.is_empty(){return fail();}children},
        Node::Tooltip { text, children } => {if text.trim().is_empty() || text.len()>512 || children.is_empty(){return fail();}children},
        Node::Repeat { style, children, .. } => { if let Some(style)=style {style.validate()?;} children },
        Node::Callout { children, .. } | Node::Column { children, .. }
        | Node::Row { children, .. }
        | Node::Card { children, .. }
        | Node::Section { children, .. }
        | Node::Disclosure { children, .. } => children,
        Node::FieldFeedback { field, row_id, children } => {
            if let Some(id)=row_id{id.validate_arity()?;}
            if field.is_empty() || children.len()!=1 || !matches!(&children[0], Node::Input{..}|Node::Checkbox{..}|Node::Switch{..}|Node::Slider{..}|Node::Radio{..}|Node::Select{..}) { return Err("FieldFeedback requires one direct input control and a field key".into()); }
            children
        },
        Node::Form { fields, children, .. } => {
            let unique: std::collections::HashSet<_> = fields.iter().map(|f| &f.name).collect();
            if fields.is_empty() || fields.len() > 16 { return Err("Form requires 1–16 fields".into()); }
            if unique.len() != fields.len() { return Err("Duplicate form field name".into()); }
            for f in fields { f.validate()?; }
            children
        }
        Node::Tabs { tabs, .. } | Node::Carousel { slides: tabs, .. } => {
            let unique: std::collections::HashSet<_> = tabs.iter().map(|t| &t.value).collect();
            if tabs.is_empty() || tabs.len() > 6 || unique.len()!=tabs.len() || tabs.iter().any(|t| t.label.literal_is_blank() || t.value.is_empty() || (matches!(n,Node::Carousel{..}) && t.value.len()>64)) { return fail(); }
            for t in tabs { for c in &t.children { validate(c, depth+1, count, in_popup)?; } }
            return Ok(());
        }
        Node::Radio { options, .. } => {options.validate_choices(8)?;return Ok(());},
        Node::Select { options, .. } => {options.validate_choices(6)?;return Ok(());},
        Node::Waterfall { items, .. } if items.is_empty() || items.len()>12 => return fail(),
        Node::DataTable { columns, .. } if columns.is_empty() || columns.len()>8 => return fail(),
        Node::Donut { items, .. } => {items.validate_count(8)?;crate::visual_items::validate_chart_metadata(items.literal().iter().map(|b|(b.id.as_deref(),b.color.as_deref())))?;return Ok(());},
        Node::Parametric { series, .. } if series.is_empty() || series.len()>5 => return fail(),
        Node::Grid { children, .. } => children,
        Node::If {
            then, otherwise, ..
        } => {
            for c in otherwise {
                validate(c, depth + 1, count, in_popup)?
            }
            then
        }
        Node::RichText { runs } if runs.is_empty() || runs.len()>64 || runs.iter().map(|r|r.text.len()).sum::<usize>()>8192 => return fail(),
        Node::Metrics { items } => {items.validate_count(12)?;return Ok(());},
        Node::Bars { items, .. } => {items.validate_count(32)?;crate::visual_items::validate_chart_metadata(items.literal().iter().map(|b|(b.id.as_deref(),b.color.as_deref())))?;return Ok(());},
        Node::Table { columns, rows, tones, weights,.. }
            if columns.is_empty()
                || columns.len() > 8
                || (!tones.is_empty() && tones.len() != columns.len())
                || (!weights.is_empty() && (weights.len()!=columns.len()||weights.iter().any(|v| !(0.1..=20.).contains(v))))
                || rows.len() > 40
                || rows.iter().any(|r| r.len() != columns.len()) =>
        {
            return fail();
        }
        Node::LineChart { labels, series, .. } => {
            labels.validate()?;
            series.validate_count(6)?;
            crate::visual_items::validate_chart_metadata(series.literal().iter().map(|s|(s.id.as_deref(),s.color.as_deref())))?;
            if let TextList::Items(items)=labels {
                if series.literal().iter().any(|s| matches!(&s.values,Expr::Array(v)|Expr::TypedArray{items:v,..} if v.len()!=items.len())) {return fail();}
            }
            for s in series.literal() {s.values.validate_arity()?;}
            return Ok(());
        }
        Node::Slider { min,max,step,.. } => {crate::numeric_prop::SliderRange::constant(min,max,step)?;return Ok(());}
        Node::Plot { series,.. } if series.is_empty() || series.len()>5 => return fail(),
        Node::Heatmap { resolution,.. } if !(8..=40).contains(resolution) => return fail(),
        Node::Image { source, height, .. }
            if source.len() > 24000 || !(80.0..=420.0).contains(height) =>
        {
            return fail();
        }
        Node::ArtifactImage {artifact_id,alt,caption,height}
            if !valid_artifact_image_id(artifact_id) || alt.len()>512 || caption.len()>1024
                || !(80.0..=420.0).contains(height) => return fail(),
        Node::Scene {
            width,
            height,
            marks,
        } if !(16.0..=1024.0).contains(width)
            || !(16.0..=600.0).contains(height)
            || marks.len() > 128 =>
        {
            return fail();
        }
        _ => return Ok(()),
    };
    for c in children {
        validate(c, depth + 1, count, in_popup)?
    }
    Ok(())
}
pub fn template_refs(mut src:&str, out:&mut std::collections::BTreeSet<String>){
    while let Some(start)=src.find("{{"){
        let tail=&src[start+2..];
        let Some(end)=tail.find("}}")else{break;};
        out.insert(tail[..end].to_owned());src=&tail[end+2..];
    }
}
pub fn interpolate(src: &str, vars:&dyn VarRead) -> String {
    let mut result = String::new();
    let mut rest = src;
    while let Some(i) = rest.find("{{") {
        result.push_str(&rest[..i]);
        let tail = &rest[i + 2..];
        let Some(j) = tail.find("}}") else {
            result.push_str(&rest[i..]);
            return result;
        };
        let key = &tail[..j];
        if let Some(v) = vars.get(key) {
            result.push_str(&v.display())
        } else {
            result.push_str(&rest[i..i + 4 + j])
        }
        rest = &tail[j + 2..];
        if result.len() > 32768 {
            break;
        }
    }
    result.push_str(rest);
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    fn expr(s: &str) -> Expr { serde_json::from_str(s).unwrap() }
    #[cfg(not(feature="desktop"))]
    #[test]
    fn call_allocator_profile_v86() {
        let mut values = Vars::from([
            ("n".into(), RuntimeValue::Num(7.)),
            ("r".into(), RuntimeValue::record(Vars::from([("score".into(), RuntimeValue::Num(3.)), ("tag".into(), RuntimeValue::Text("Serving".into()))])).unwrap()),
            ("tag".into(), RuntimeValue::Text("Serving".into())),
        ]);
        let records = (0..48).map(|i| RuntimeValue::record(Vars::from([("score".into(),RuntimeValue::Num(i as f64)),("tag".into(),RuntimeValue::Text("Serving".into()))])).unwrap()).collect();
        values.insert("xs".into(), RuntimeValue::array(None,records).unwrap());
        let cases = [
            ("arithmetic", r#"{"op":"add","args":[{"op":"mul","args":[{"var":"n"},3]},2]}"#,RuntimeValue::Num(23.)),
            ("field", r#"{"op":"field","args":[{"var":"r"},"score"]}"#,RuntimeValue::Num(3.)),
            ("text_equality",r#"{"op":"eq","args":[{"op":"field","args":[{"var":"r"},"tag"]},{"var":"tag"}]}"#,RuntimeValue::Bool(true)),
            ("filter_keep_all",r#"{"each":"filter","input":{"var":"xs"},"params":["r"],"body":{"op":"ge","args":[{"op":"field","args":[{"bound":"r"},"score"]},0]}}"#,values["xs"].clone()),
            ("reduce",r#"{"each":"reduce","input":{"var":"xs"},"seed":0,"params":["acc","r"],"body":{"op":"add","args":[{"bound":"acc"},{"op":"field","args":[{"bound":"r"},"score"]}]}}"#,RuntimeValue::Num(1128.)),
            ("map",r#"{"each":"map","input":{"var":"xs"},"params":["r"],"body":{"op":"mul","args":[{"op":"field","args":[{"bound":"r"},"score"]},2]}}"#,RuntimeValue::array(None,(0..48).map(|i|RuntimeValue::Num((2*i) as f64)).collect()).unwrap()),
        ];
        for (name,src,want) in cases {
            let e=expr(src);
            assert!(e.eval(&values).unwrap().same_bits(&want));
            let stats=crate::test_alloc::measure(||for _ in 0..200 {assert!(std::hint::black_box(e.eval(&values).unwrap()).same_bits(&want));});
            println!("{name}: {stats:?}");
            if name != "map" {assert_eq!(stats.allocations,0);assert_eq!(stats.reallocations,0);assert_eq!(stats.requested,0);}else{assert_eq!(stats.allocations,200);assert_eq!(stats.reallocations,0);}
        }
    }

    #[test]
    fn call_preserves_eager_order_lazy_if_and_validation_v86() {
        let v=Vars::from([("huge".into(),RuntimeValue::Num(1e16)),("long".into(),RuntimeValue::Text("x".repeat(8193)))]);
        for (src,want) in [
            (r#"{"op":"add","args":[{"var":"first"},{"var":"second"}]}"#,"Unknown variable: first"),
            (r#"{"op":"add","args":[false,{"var":"second"}]}"#,"Unknown variable: second"),
            (r#"{"op":"and","args":[false,{"var":"second"}]}"#,"Unknown variable: second"),
            (r#"{"op":"or","args":[true,{"var":"second"}]}"#,"Unknown variable: second"),
            (r#"{"op":"eq","args":[{"var":"huge"},1]}"#,"Numeric range exceeded"),
            (r#"{"op":"eq","args":[{"var":"long"},"x"]}"#,"Text limit exceeded"),
        ] {assert_eq!(expr(src).eval(&v).unwrap_err(),want);}
        assert_eq!(expr(r#"{"op":"if","args":[true,-0.0,{"var":"second"}]}"#).eval(&v).unwrap().num().unwrap().to_bits(),(-0.0f64).to_bits());
        let src=format!(r#"{{"op":"concat","args":[{}]}}"#,(0..16).map(|_|"\"a\"").collect::<Vec<_>>().join(","));
        assert_eq!(expr(&src).eval(&v).unwrap(),RuntimeValue::Text("a".repeat(16)));
        assert!(expr(r#"{"op":"add","args":[1]}"#).eval(&v).is_err());
    }
    #[test]
    fn expressions() {
        let v = Vars::from([("n".into(), RuntimeValue::Num(8.))]);
        let e: Expr = serde_json::from_str(r#"{"op":"mul","args":[{"var":"n"},3]}"#).unwrap();
        assert_eq!(e.eval(&v).unwrap(), RuntimeValue::Num(24.));
        assert_eq!(interpolate("Count {{n}}", &v), "Count 8");
        let e: Expr = serde_json::from_str(r#"{"op":"div","args":[1,0]}"#).unwrap();
        assert!(e.eval(&v).is_err());
    }
    #[test]
    fn forms_are_validated_and_whitelisted() {
        let fields: Vec<Field> = serde_json::from_str(r#"[{"var":"n","min":1,"max":8},{"var":"confirm","required":true}]"#).unwrap();
        let mut v=Vars::from([("n".into(),RuntimeValue::Num(3.)),("confirm".into(),RuntimeValue::Bool(false)),("private".into(),RuntimeValue::Text("not sent".into()))]);
        assert!(form_payload(&fields,&v,"Experiment").is_err());
        v.insert("confirm".into(),RuntimeValue::Bool(true));
        let payload=form_payload(&fields,&v,"Experiment").unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(payload.split_once('\n').unwrap().1).unwrap(),serde_json::json!({"form":"Experiment","values":{"n":3.,"confirm":true}}));
        v.insert("n".into(),RuntimeValue::Num(9.));
        assert!(form_payload(&fields,&v,"Experiment").is_err());
    }
    #[test]
    fn variadic_concat_has_shared_semantics_arity_and_work_bounds(){
        let jsx="state phase='Schema';state n=3;<Value label={concat(phase,' / ',n,' / ',true)} value={n}/>";
        let json=r#"{"type":"document","state":{"phase":"Schema","n":3},"children":[{"type":"value","label":{"op":"concat","args":[{"var":"phase"}," / ",{"var":"n"}," / ",true]},"value":{"var":"n"}}]}"#;
        let root=parse(jsx).unwrap();assert_eq!(format!("{root:?}"),format!("{:?}",parse(json).unwrap()));
        let Node::Document{state,children,..}=root else{panic!()};let Node::Value{label,..}=&children[0]else{panic!()};assert_eq!(label.resolve(&state).unwrap(),"Schema / 3 / true");
        let make=|args:Vec<serde_json::Value>|serde_json::from_value::<Expr>(serde_json::json!({"op":"concat","args":args})).unwrap();
        let flat=make(vec!["a".into(),"b".into(),"c".into(),"d".into()]);
        let nested:Expr=serde_json::from_str(r#"{"op":"concat","args":["a",{"op":"concat","args":["b",{"op":"concat","args":["c","d"]}]}]}"#).unwrap();
        assert_eq!(flat.cost(),nested.cost());assert_eq!(flat.eval(&Vars::new()),nested.eval(&Vars::new()));
        for n in [0,1,17] {let expr=make(vec!["x".into();n]);assert!(expr.validate_arity().is_err());assert!(expr.eval(&Vars::new()).is_err());}
        let expr=make(vec!["x".into();16]);assert!(expr.validate_arity().is_ok());assert_eq!(expr.eval(&Vars::new()).unwrap(),RuntimeValue::Text("x".repeat(16)));
        let expr=make(vec!["я".repeat(2048).into(),"я".repeat(2048).into()]);assert_eq!(expr.eval(&Vars::new()).unwrap().display().len(),8192);
        let expr=make(vec!["я".repeat(2048).into(),"я".repeat(2048).into(),"x".into()]);assert_eq!(expr.eval(&Vars::new()).unwrap_err(),"Text limit exceeded");
    }
    #[test]
    fn form_aliases_and_expressions_share_exact_projection() {
        let jsx=r#"state note='line\nquote: \"';state amount=1000000000.25;state private='not sent';<Form title='Review' submitLabel='Send' fields={[{name:'comment',value:note,label:'Review note',required:true},{name:'amount',var:'amount',label:'Exact amount',min:0},{name:'double',value:amount*2}]}/>"#;
        let json=r#"{"type":"document","state":{"note":"line\nquote: \"","amount":1000000000.25,"private":"not sent"},"children":[{"type":"form","title":"Review","submit_label":"Send","fields":[{"name":"comment","value":{"var":"note"},"label":"Review note","required":true},{"name":"amount","var":"amount","label":"Exact amount","min":0},{"name":"double","value":{"op":"mul","args":[{"var":"amount"},2]}}],"children":[]}]}"#;
        let root=parse(jsx).unwrap();assert_eq!(format!("{root:?}"),format!("{:?}",parse(json).unwrap()));
        let Node::Document{state,children,..}=root else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};
        let projection=form_projection(fields,&state,"Review").unwrap();
        assert_eq!(projection.fields[0].label,"Review note");
        let payload:serde_json::Value=serde_json::from_str(projection.payload.split_once('\n').unwrap().1).unwrap();
        assert_eq!(payload["values"],serde_json::json!({"comment":"line\nquote: \"","amount":1000000000.25,"double":2000000000.5}));
        for field in &projection.fields {assert_eq!(serde_json::from_str::<serde_json::Value>(&field.json).unwrap(),payload["values"][&field.name]);}
        assert!(!projection.payload.contains("not sent"));
        assert_eq!(projection.fields[1].json,"1000000000.25");
        let mut next=state.clone();next.insert("note".into(),RuntimeValue::Text(" ".into()));assert_eq!(form_projection(fields,&next,"Review").unwrap_err(),"Review note is required");
        let dataset=r#"collection runs={schema:{score:'number'},capacity:2,rows:[{id:'a',values:{score:4}}]};<Form title='Summary' submitLabel='Send' fields={[{name:'score',value:sum(map(runs,r=>r.score)),label:concat('Rows ',length(runs))}]}/>"#;
        let Node::Document{dataset_reads,..}=parse(dataset).unwrap() else{panic!()};assert!(dataset_reads.get().unwrap().contains("runs"));
    }
    #[test]
    fn field_feedback_validates_nearest_form_and_shared_frontends() {
        parse(include_str!("../../../tests/fixtures/v81_feedback/review.jsx")).unwrap();
        let jsx="state note='';<Form title='F' submitLabel='Send' fields={[{name:'note',value:note,required:true}]}><FieldFeedback field='note'><Input bind={note} label='Note'/></FieldFeedback></Form>";
        let json=r#"{"type":"document","state":{"note":""},"children":[{"type":"form","title":"F","submit_label":"Send","fields":[{"name":"note","value":{"var":"note"},"required":true}],"children":[{"type":"field_feedback","field":"note","children":[{"type":"input","var":"note","label":"Note"}]}]}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        for source in [
            jsx.replace("field='note'","field='missing'"),
            "state note='';<FieldFeedback field='note'><Input bind={note} label='Note'/></FieldFeedback>".into(),
            jsx.replace("<Input bind={note} label='Note'/>","<Text>Not an input</Text>"),
            jsx.replace("<Input bind={note} label='Note'/>","<Input bind={note} label='Note'/><Input bind={note} label='Again'/>"),
            jsx.replace("<FieldFeedback field='note'><Input bind={note} label='Note'/></FieldFeedback>","<Form title='Inner' submitLabel='Send' fields={[{name:'other',value:note}]}><FieldFeedback field='note'><Input bind={note} label='Note'/></FieldFeedback></Form>"),
        ] {assert!(parse(&source).is_err(),"{source}");}
    }

    #[test]
    fn keyed_row_checks_follow_projected_values_and_reject_duplicate_ids() {
        let source="state rows=[record({id:'b',note:''}),record({id:'a',note:'ok'})];<Form title='F' submitLabel='Send' fields={[{name:'reviews',value:rows,required:true,row_checks:[{valid:form_row.note!='',message:concat(form_row.id,' needs a note')}]}]}/>";
        let Node::Document{state,children,..}=parse(source).unwrap()else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};
        let report=form_report(fields,&state,"F");let field=&report.fields[0];assert!(field.issues.is_empty());assert_eq!(field.feedback(Some("b")),["b needs a note"]);assert!(field.feedback(Some("a")).is_empty());assert!(report.payload.is_err());
        let values=state["rows"].array_values().unwrap();let ty=ValueType::of(&values[0]);
        let projection=|rows:Vec<RuntimeValue>|{let mut next=state.clone();next.insert("rows".into(),RuntimeValue::array(Some(ty.clone()),rows).unwrap());form_report(fields,&next,"F")};
        let reordered=projection(vec![values[1].clone(),values[0].clone()]);assert_eq!(reordered.fields[0].feedback(Some("b")),["b needs a note"]);assert!(reordered.payload.is_err());
        let filtered=projection(vec![values[1].clone()]);assert!(filtered.fields[0].row_issues.is_empty());assert!(filtered.payload.unwrap().contains("\"id\":\"a\""));
        let duplicate=projection(vec![values[1].clone(),values[1].clone()]);assert!(duplicate.fields[0].issues[0].contains("unique"));assert!(duplicate.payload.is_err());
        let empty=projection(vec![]);assert!(empty.payload.is_err());assert!(empty.fields[0].row_issues.is_empty());
    }
    #[test]
    fn keyed_row_checks_frontend_parity_scope_and_type_failures() {
        let source="state rows=[record({id:'a',note:''})];state note='';<Form title='F' submitLabel='Send' fields={[{name:'reviews',value:rows,row_checks:[{valid:form_row.note!='',message:'Required'}]}]}><FieldFeedback field='reviews' rowId='a'><Input bind={note} label='Note'/></FieldFeedback></Form>";
        let json=r#"{"type":"document","state":{"rows":[{"record":{"id":"a","note":""}}],"note":""},"children":[{"type":"form","title":"F","submit_label":"Send","fields":[{"name":"reviews","value":{"var":"rows"},"row_checks":[{"valid":{"op":"not","args":[{"op":"eq","args":[{"op":"field","args":[{"var":"form_row"},"note"]},""]}]},"message":"Required"}]}],"children":[{"type":"field_feedback","field":"reviews","row_id":"a","children":[{"type":"input","var":"note","label":"Note"}]}]}]}"#;
        assert_eq!(format!("{:?}",parse(source).unwrap()),format!("{:?}",parse(json).unwrap()));
        parse(include_str!("../../../tests/fixtures/v82_row_checks/review.jsx")).unwrap();
        for bad in [source.replace("id:'a'","id:1"),source.replace("id:'a',",""),source.replace("form_row.note!=''","form_row.note"),source.replace("message:'Required'","message:form_row.missing"),source.replace("rowId='a'","rowId={1}"),source.replace("row_checks:","checks:"),format!("state form_row='bad';{source}")] {assert!(parse(&bad).is_err(),"{bad}");}
    }

    #[test]
    fn form_report_collects_all_field_errors_and_preserves_exact_values() {
        let source=r#"state n=6;state cap=4;state note='';state confirmed=false;state zero=0;<Form title='Deployment' submitLabel='Send' fields={[
            {name:'workers',value:n,label:'Workers',checks:[{valid:n<=cap,message:concat('Capacity: ',cap)},{valid:n<5,message:'Review limit is 4'}]},
            {name:'note',value:note,label:'Change note',required:true},
            {name:'confirm',value:confirmed,label:'Confirmation',required:true},
            {name:'ratio',value:1/zero,label:'Ratio'}
        ]}/>"#;
        let Node::Document{state,children,..}=parse(source).unwrap() else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};
        let report=form_report(fields,&state,"Deployment");assert_eq!(report.fields.len(),4);assert_eq!(report.fields[0].issues,["Capacity: 4","Review limit is 4"]);assert_eq!(report.fields[0].value.as_ref().unwrap().json,"6.0");
        assert_eq!(report.fields[1].issues,["Change note is required"]);assert_eq!(report.fields[1].value.as_ref().unwrap().json,"\"\"");
        assert_eq!(report.fields[2].issues,["Confirmation must be selected"]);assert!(report.fields[3].value.is_none());assert!(!report.fields[3].issues.is_empty());assert!(report.into_projection().is_err());
        let mut next=state.clone();next.insert("n".into(),RuntimeValue::Num(4.));next.insert("note".into(),RuntimeValue::Text("Ready".into()));next.insert("confirmed".into(),RuntimeValue::Bool(true));next.insert("zero".into(),RuntimeValue::Num(3.));
        let report=form_report(fields,&next,"Deployment");assert!(report.fields.iter().all(|f|f.issues.is_empty()));let projection=report.into_projection().unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(projection.payload.split_once('\n').unwrap().1).unwrap(),serde_json::json!({"form":"Deployment","values":{"workers":4.,"note":"Ready","confirm":true,"ratio":1./3.}}));
        assert_eq!(form_projection(fields,&next,"Deployment").unwrap(),projection);
        next.insert("cap".into(),RuntimeValue::Num(3.));assert!(form_projection(fields,&next,"Deployment").is_err());
    }
    #[test]
    fn form_checks_are_typed_bounded_and_track_dataset_reads() {
        let jsx=r#"state n=2;collection pools={schema:{free:'number'},capacity:2,rows:[{id:'a',values:{free:1}}]};<Form title='Request' submitLabel='Send' fields={[{name:'count',value:n,checks:[{valid:n<=sum(map(pools,p=>p.free)),message:concat('Capacity: ',sum(map(pools,p=>p.free)))}]}]}/>"#;
        let Node::Document{dataset_reads,state,datasets,children,..}=parse(jsx).unwrap() else{panic!()};assert!(dataset_reads.get().unwrap().contains("pools"));let Node::Form{fields,..}=&children[0]else{panic!()};
        let mut vars=state.clone();vars.insert("pools".into(),datasets["pools"].expression_snapshot(datasets["pools"].initial()).unwrap());assert_eq!(form_report(fields,&vars,"Request").fields[0].issues,["Capacity: 1"]);
        // A smaller cross-frontend fixture isolates the new rule syntax from lambda normalization.
        let simple_jsx="state n=2;state cap=1;<Form title='Request' submitLabel='Send' fields={[{name:'count',value:n,checks:[{valid:n<=cap,message:'Capacity'}]}]}/>";
        let simple_json=r#"{"type":"document","state":{"n":2,"cap":1},"children":[{"type":"form","title":"Request","submit_label":"Send","fields":[{"name":"count","value":{"var":"n"},"checks":[{"valid":{"op":"le","args":[{"var":"n"},{"var":"cap"}]},"message":"Capacity"}]}]}]}"#;
        assert_eq!(format!("{:?}",parse(simple_jsx).unwrap()),format!("{:?}",parse(simple_json).unwrap()));
        for rule in ["{valid:2,message:'Bad'}","{valid:unknown,message:'Bad'}","{valid:false,message:n}","{valid:false,message:''}","{valid:false}","{valid:false,message:'x',unexpected:true}"] {
            let source=format!("state n=2;<Form title='F' submitLabel='Send' fields={{[{{name:'n',value:n,checks:[{rule}]}}]}}/>");assert!(parse(&source).is_err(),"{source}");
        }
        let rule="{valid:false,message:'Check'}";let checks=std::iter::repeat_n(rule,5).collect::<Vec<_>>().join(",");let source=format!("<Form title='F' submitLabel='Send' fields={{[{{name:'n',value:1,checks:[{checks}]}}]}}/>");assert!(parse(&source).is_err());
        let source="state zero=0;state msg='';<Form title='F' submitLabel='Send' fields={[{name:'a',value:1,checks:[{valid:1/zero>0,message:'Never'}]},{name:'b',value:2,checks:[{valid:false,message:msg}]}]}/>";
        let Node::Document{state,children,..}=parse(source).unwrap()else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};let report=form_report(fields,&state,"F");assert!(report.fields[0].issues[0].contains("validation unavailable"));assert!(report.fields[1].issues[0].contains("invalid validation message"));assert!(report.into_projection().is_err());
    }
    #[test]
    fn form_inclusion_is_lazy_typed_and_exact() {
        let jsx=r#"state include=false;state zero=0;state note='';<Form title='F' submitLabel='Send' fields={[{name:'base',value:1},{name:'note',value:note,when:include,required:true},{name:'ratio',value:1/zero,when:include,label:concat('Ratio ',1/zero),checks:[{valid:1/zero>0,message:'Invalid'}]}]}/>"#;
        let Node::Document{state,children,..}=parse(jsx).unwrap()else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};
        let projection=form_projection(fields,&state,"F").unwrap();assert_eq!(projection.fields.len(),1);assert_eq!(projection.fields[0].name,"base");
        assert_eq!(serde_json::from_str::<serde_json::Value>(projection.payload.split_once('\n').unwrap().1).unwrap()["values"],serde_json::json!({"base":1.}));
        let mut next=state.clone();next.insert("include".into(),RuntimeValue::Bool(true));let report=form_report(fields,&next,"F");assert_eq!(report.fields.len(),3);assert_eq!(report.fields[1].issues,["note is required"]);assert!(report.fields[2].value.is_none());assert!(report.into_projection().is_err());
        next.insert("zero".into(),RuntimeValue::Num(2.));next.insert("note".into(),RuntimeValue::Text("reviewed".into()));let included=form_projection(fields,&next,"F").unwrap();assert_eq!(included.fields.len(),3);assert_ne!(included,projection);
        next.insert("include".into(),RuntimeValue::Bool(false));assert_eq!(form_projection(fields,&next,"F").unwrap(),projection);
        let simple_jsx="state enabled=false;<Form title='F' submitLabel='Send' fields={[{name:'a',value:1,when:enabled}]}/>";
        let simple_json=r#"{"type":"document","state":{"enabled":false},"children":[{"type":"form","title":"F","submit_label":"Send","fields":[{"name":"a","value":1,"when":{"var":"enabled"}}]}]}"#;
        let root=parse(simple_jsx).unwrap();assert_eq!(format!("{root:?}"),format!("{:?}",parse(simple_json).unwrap()));
        let Node::Document{state,children,..}=root else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};let report=form_report(fields,&state,"F");assert!(report.fields.is_empty());assert_eq!(report.payload.unwrap_err(),"Form has no active fields");
        for field in ["{name:'a',value:1,when:3}","{name:'a',value:1,when:unknown}","{name:'a',value:unknown,when:false}","{name:'a',value:1,when:false,checks:[{valid:2,message:'x'}]}"]{assert!(parse(&format!("<Form title='F' submitLabel='Send' fields={{[{field}]}}/>")).is_err(),"{field}");}
        let source="state zero=0;<Form title='F' submitLabel='Send' fields={[{name:'a',value:1,when:1/zero>0}]}/>";
        let Node::Document{state,children,..}=parse(source).unwrap()else{panic!()};let Node::Form{fields,..}=&children[0]else{panic!()};let report=form_report(fields,&state,"F");assert!(report.fields[0].issues[0].contains("inclusion unavailable"));assert!(report.into_projection().is_err());
    }
    #[test]
    fn form_inclusion_tracks_dataset_dependencies_and_component_scope() {
        let source=r#"collection pools={schema:{enabled:'boolean'},capacity:2,rows:[{id:'a',values:{enabled:false}}]};<Form title='F' submitLabel='Send' fields={[{name:'base',value:1},{name:'conditional',value:2,when:length(filter(pools,p=>p.enabled))>0}]}/>"#;
        let Node::Document{state,datasets,dataset_reads,children,..}=parse(source).unwrap()else{panic!()};assert!(dataset_reads.get().unwrap().contains("pools"));let Node::Form{fields,..}=&children[0]else{panic!()};let mut vars=state.clone();vars.insert("pools".into(),datasets["pools"].expression_snapshot(datasets["pools"].initial()).unwrap());assert_eq!(form_projection(fields,&vars,"F").unwrap().fields.len(),1);
        let component=r#"component Review(){state enabled=false;<Form title='F' submitLabel='Send' fields={[{name:'base',value:1},{name:'extra',value:2,when:enabled}]}/> }<Review key='review'/>"#;assert!(parse(component).is_ok());
        assert!(parse(include_str!("../../../tests/fixtures/v80_conditional/allocation.jsx")).is_ok());
    }
    #[test]
    fn invalid_form_sources_and_duplicate_output_names_are_rejected() {
        for fields in [
            "[{name:'same',var:'n'},{name:'same',value:n+1}]",
            "[{value:n}]",
            "[{name:'missing'}]",
            "[{name:'both',var:'n',value:n}]",
            "[{name:'bad key',value:n}]",
            "[{name:'bad',value:unknown}]",
            "[{name:'bad',value:'text',min:0}]",
            "[{name:'bad',value:n,label:n}]",
            "[{name:'bad',value:n,label:' '}]",
        ] {
            let source=format!("state n=2;<Form title='Review' submitLabel='Send' fields={{{fields}}}/>");
            assert!(parse(&source).is_err(),"Accepted {source}");
        }
        assert!(parse("state n=2;<Form title='Review' submitLabel='Send' fields={[{var:'n'},{name:'alias',var:'n'}]}/>").is_ok());
        assert!(parse(include_str!("../../../tests/fixtures/v78_forms/review.jsx")).is_ok());
    }
    #[test]
    fn lazy_condition_and_nested_validation() {
        let e:Expr=serde_json::from_str(r#"{"op":"if","args":[false,{"op":"div","args":[1,0]},7]}"#).unwrap();
        assert_eq!(e.eval(&Vars::new()).unwrap(),RuntimeValue::Num(7.));
        assert!(parse(r#"{"type":"tabs","var":"t","tabs":[{"label":"a","value":"a","children":[{"type":"grid","columns":0,"children":[]}]}]}"#).is_err());
        assert!(parse(r#"{"type":"tabs","var":"t","tabs":[{"label":"a","value":"a","children":[]},{"label":"b","value":"a","children":[]}]}"#).is_err());
    }
    #[test]
    fn composition_validates_hidden_children_and_scope() {
        let base=serde_json::json!({"type":"document","state":{"page":"a","open":true,"n":1},"children":[{"type":"carousel","var":"page","slides":[{"label":"A","value":"a","children":[{"type":"popover","label":"Settings","children":[{"type":"slider","var":"n","label":"N","min":0,"max":5}]}]},{"label":"B","value":"b","children":[{"type":"tooltip","text":"Explanation","children":[{"type":"disclosure","var":"open","title":"Branch","indent":true,"children":[{"type":"value","label":"N","value":{"var":"n"}}]}]}]}]}]});
        assert!(parse(&base.to_string()).is_ok());
        let mut bad=base.clone();bad["children"][0]["slides"][1]["children"][0]["children"][0]["children"][0]["value"]=serde_json::json!({"var":"missing"});assert!(parse(&bad.to_string()).unwrap_err().contains("missing"));
        let mut bad=base.clone();bad["state"]["page"]=serde_json::json!("absent");assert!(parse(&bad.to_string()).is_err());
        let mut bad=base.clone();bad["children"][0]["slides"][1]["value"]=serde_json::json!("a");assert!(parse(&bad.to_string()).is_err());
        let mut bad=base.clone();bad["children"][0]["slides"][0]["children"][0]["children"]=serde_json::json!([{"type":"column","children":[{"type":"popover","label":"Nested","children":[{"type":"text","text":"Hidden"}]}]}]);assert!(parse(&bad.to_string()).unwrap_err().contains("Nested popovers"));
        let mut bad=base.clone();bad["children"][0]["slides"][0]["children"][0]["placement"]=serde_json::json!("unknown");assert!(parse(&bad.to_string()).is_err());
    }
    #[test]
    fn composition_charges_hidden_children_to_expansion_budget() {
        let text=serde_json::json!({"type":"text","text":"x"});
        let root=serde_json::json!({"type":"popover","label":"Open","children":vec![text;128]});
        assert!(parse(&root.to_string()).is_err());
        let root=serde_json::json!({"type":"document","datasets":{"rows":{"schema":{"value":"text"},"capacity":12,"rows":[]}},"children":[{"type":"repeat","dataset":"rows","children":[{"type":"popover","label":"Open","children":vec![serde_json::json!({"type":"text","text":"x"});24]}]}]});
        assert!(parse(&root.to_string()).unwrap_err().contains("Expanded layout limit"));
    }
    #[test]
    fn bounds() {
        assert!(parse(r#"{"type":"grid","columns":0,"children":[]}"#).is_err());
        assert!(parse(r#"{"type":"document","state":{"x":1},"children":[{"type":"slider","var":"x","label":"X","min":0,"max":10}]}"#).is_ok());
    }
}

#[cfg(test)]
mod vector_tests {
    use super::*;
    use crate::data_ui::{DerivedCache, DerivedPlan, batch};

    fn expr(s: &str) -> Expr { serde_json::from_str(s).unwrap() }
    fn v(numbers: &[f64]) -> RuntimeValue { RuntimeValue::Vector(NumberVector::new(numbers.to_vec()).unwrap()) }

    #[test]
    fn bounded_numeric_values_and_operations() {
        let vars=Vars::from([("samples".into(),v(&[2.,4.,6.])),("n".into(),RuntimeValue::Num(3.))]);
        for (src,want) in [
            (r#"[1,{"var":"n"}]"#,v(&[1.,3.])),
            (r#"{"op":"length","args":[{"var":"samples"}]}"#,RuntimeValue::Num(3.)),
            (r#"{"op":"at","args":[{"var":"samples"},1]}"#,RuntimeValue::Num(4.)),
            (r#"{"op":"sum","args":[{"var":"samples"}]}"#,RuntimeValue::Num(12.)),
            (r#"{"op":"mean","args":[{"var":"samples"}]}"#,RuntimeValue::Num(4.)),
            (r#"{"op":"dot","args":[{"var":"samples"},[1,2,3]]}"#,RuntimeValue::Num(28.)),
            (r#"{"op":"append","args":[[],7]}"#,v(&[7.])),
            (r#"{"op":"replace_at","args":[{"var":"samples"},0,7]}"#,v(&[7.,4.,6.])),
            (r#"{"op":"remove_at","args":[{"var":"samples"},1]}"#,v(&[2.,6.])),
            (r#"{"op":"slice","args":[{"var":"samples"},1,3]}"#,v(&[4.,6.])),
        ] {assert_eq!(expr(src).eval(&vars).unwrap(),want, "{src}");}
        for src in [r#"{"op":"at","args":[{"var":"samples"},3]}"#,r#"{"op":"at","args":[{"var":"samples"},-1]}"#,r#"{"op":"at","args":[{"var":"samples"},0.5]}"#,r#"{"op":"mean","args":[[]]}"#,r#"{"op":"dot","args":[[],[1]]}"#,r#"{"op":"slice","args":[[1,2],2,1]}"#,r#"[1,true]"#] {assert!(expr(src).eval(&vars).is_err(),"{src}");}
        let mut full=vars.clone();full.insert("samples".into(),v(&[0.;MAX_VECTOR_LEN]));
        assert!(expr(r#"{"op":"append","args":[{"var":"samples"},1]}"#).eval(&full).is_err());
        assert!(NumberVector::new(vec![f64::NAN]).is_err());
        assert!(NumberVector::new(vec![0.;MAX_VECTOR_LEN+1]).is_err());
        assert!(serde_json::from_str::<RuntimeValue>("[1e16]").is_err());
    }

    #[test]
    fn frontend_parity_and_incremental_vector_dependencies() {
        let jsx=include_str!("../../../tests/fixtures/v49_vectors.jsx");
        let json=include_str!("../../../tests/fixtures/v49_vectors.json");
        let a=parse(jsx).unwrap();let b=parse(json).unwrap();
        assert_eq!(format!("{a:?}"),format!("{b:?}"));
        let Node::Document{state,derived,children,..}=a else{panic!()};
        let plan=DerivedPlan::compile(&state,&derived).unwrap();let mut cache=DerivedCache::default();
        let (before,errors)=cache.evaluate(state.clone(),&plan);assert!(errors.is_empty());
        assert_eq!(before["average"].num(),Some(4.));assert_eq!(before["weighted"].num(),Some(28.));
        let Node::Card{children,..}=&children[0]else{panic!()};
        let Node::Row{children:buttons,..}=&children[3]else{panic!()};
        let Node::Button{action:Action::Set{var,value},..}=&buttons[0]else{panic!()};
        let changed=batch(&state,&before,&BTreeMap::from([(var.clone(),value.clone())])).unwrap();
        let mut next=state.clone();next.extend(changed);
        let (after,errors)=cache.evaluate(next.clone(),&plan);assert!(errors.is_empty());
        assert_eq!(after["samples"],v(&[2.,6.,6.]));assert_eq!(after["weighted"].num(),Some(32.));
        let evaluated=cache.evaluations;
        let _=cache.evaluate(next,&plan);assert_eq!(cache.evaluations,evaluated);
        let (restore,errors)=cache.evaluate(state.clone(),&plan);assert!(errors.is_empty());assert_eq!(restore["weighted"].num(),Some(28.));
        let bad=BTreeMap::from([("samples".into(),expr(r#"{"op":"replace_at","args":[{"var":"samples"},99,0]}"#)),("index".into(),Expr::Lit(RuntimeValue::Num(2.)))]);
        assert!(batch(&state,&before,&bad).is_err());assert_eq!(state["samples"],v(&[2.,4.,6.]));
    }

    #[test]
    fn static_validation_and_compound_component_props() {
        for src in ["state a=[1,true];<Text>{a}</Text>","state a=[1];<Slider bind={a} min={0} max={1}/>","state a=[1];<Text>{a+1}</Text>","state a=[1];<Button onClick={()=>setA(2)}>Bad</Button>","ui;<LineChart title='bad' labels={['a','b']} series={[{name:'bad',values:[1]}]}/>","ui;<Text>{sum([1,false])}</Text>"]{assert!(parse(src).is_err(),"{src}");}
        assert!(parse("state a=[];<Text>{length(a)}</Text>").is_ok());
        let src="state a=[1,2];component Meter(samples){<Value label='Mean' value={mean(samples)}/>}<Meter key='m' samples={a}/>";
        assert!(parse(src).is_ok(),"{src}");
        let src=r#"{"type":"document","datasets":{"runs":{"schema":{"data":"number_vector"},"capacity":2,"rows":[{"id":"a","values":{"data":[1,2]}}]}},"children":[{"type":"repeat","dataset":"runs","children":[{"type":"value","label":"Mean","value":{"op":"mean","args":[{"var":"item_data"}]}}]}]}"#;
        assert!(parse(src).is_ok());
        let invalid=src.replace("[1,2]","[1,true]");assert!(parse(&invalid).is_err());
    }
}
