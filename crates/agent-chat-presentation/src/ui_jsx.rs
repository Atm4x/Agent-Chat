//! Bounded authoring frontend. Semantic checks and rendering remain in the common DSL.
use crate::ui_source::{Record as Map, Source as Value};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, String>;

// Dense literal point arrays consume several parser steps per coordinate.
// This is separate from the byte, nesting, and scene geometry limits.
const MAX_MARKUP_STEPS: usize = 50_000;

/// Decode one complete, semicolon-terminated JSX character reference. Only isolated
/// alphanumeric names are passed to the existing CommonMark HTML entity table: no
/// surrounding text, tags, Markdown syntax or secondary decoding is involved.
fn entity_at(s: &str) -> Option<(usize, String)> {
    let body = s.strip_prefix('&')?;
    // The longest standard HTML named entity is 31 ASCII characters. A bounded
    // lookahead also prevents quadratic scanning of malformed ampersands.
    let end = body.as_bytes().iter().take(40).position(|&b| b == b';')?;
    let name = &body[..end];
    let value = if let Some(number) = name.strip_prefix('#') {
        let (radix, digits) = number.strip_prefix(['x', 'X']).map_or((10, number), |s| (16, s));
        if digits.is_empty() || !digits.bytes().all(|b| if radix == 16 { b.is_ascii_hexdigit() } else { b.is_ascii_digit() }) {
            return None;
        }
        // Invalid Unicode scalar values are the replacement character, as in
        // CommonMark/HTML numeric references, never a NUL or a surrogate.
        let ch = u32::from_str_radix(digits, radix).ok().and_then(char::from_u32)
            .filter(|&ch| ch != '\0').unwrap_or('\u{fffd}');
        ch.to_string()
    } else {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric()) { return None; }
        match name {
            "amp" | "AMP" => "&".into(), "lt" | "LT" => "<".into(), "gt" | "GT" => ">".into(),
            "quot" | "QUOT" => "\"".into(), "apos" => "'".into(), "nbsp" => "\u{a0}".into(),
            _ => {
                let encoded = &s[..end + 2];
                let mut value = String::new();
                for event in pulldown_cmark::Parser::new(encoded) {
                    if let pulldown_cmark::Event::Text(text) = event { value.push_str(&text); }
                }
                if value == encoded || value.is_empty() { return None; }
                value
            }
        }
    };
    Some((end + 2, value))
}

fn decode_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((n, value)) = entity_at(rest) {
            out.push_str(&value);
            rest = &rest[n..]; // Never scan the replacement again.
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Legacy {{name}} interpolation is syntax in this DSL. An entity must not
/// manufacture a new interpolation or change a template's identifier.
fn template_tokens(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(at) = rest.find("{{") {
        rest = &rest[at + 2..];
        if let Some(end) = rest.find("}}") {
            out.push(&rest[..end]); rest = &rest[end + 2..];
        } else { break; }
    }
    out
}

pub fn recognizes(source: &str) -> bool {
    let source = source.trim_start();
    source.starts_with('<')
        || ["ui", "state", "derive", "collection", "component"]
            .into_iter()
            .any(|name| {
                source.strip_prefix(name).is_some_and(|tail| {
                    !tail
                        .as_bytes()
                        .first()
                        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                })
            })
}
pub fn lower(source: &str) -> Result<Value> {
    if source.len() > 65536 {
        return Err("Markup byte limit".into());
    }
    let mut p = Parser {
        source,
        at: 0,
        steps: 0,
        modern: false,
        event_names: BTreeMap::new(),
        lambda_names: Vec::new(),
        definitions: BTreeSet::new(),
        local_names: BTreeSet::new(),
        parameter_names: BTreeSet::new(),
        component_body: false,
        view_boundary: false,
    };
    p.ws();
    let prelude = p.declarations()?;
    let mut root = match p.node(0, "")? {
        Value::Array(children)=>Value::record([("type","document".into()),("children",Value::Array(children))]),
        root=>root,
    };
    if prelude.iter().any(|(_, v)| !v.is_empty()) {
        if root["type"] != "document" {
            root = Value::record([
                ("type", "document".into()),
                ("children", Value::Array(vec![root])),
            ]);
        }
        let fields = root.as_object_mut().ok_or("Expected document")?;
        for (name, declarations) in prelude {
            if declarations.is_empty() {
                continue;
            }
            let dest = fields
                .entry(name.into())
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .ok_or("Invalid document declarations")?;
            for (key, value) in declarations {
                p.put(dest, &key, value)?;
            }
        }
    }
    p.ws();
    if p.at != source.len() {
        return p.fail("Expected end of document");
    }
    resolve_members(&mut root, &BTreeSet::new(), &BTreeSet::new())?;
    Ok(root)
}
struct Parser<'a> {
    source: &'a str,
    at: usize,
    steps: usize,
    modern: bool,
    event_names: BTreeMap<String, String>,
    lambda_names: Vec<String>,
    definitions: BTreeSet<String>,
    local_names: BTreeSet<String>,
    parameter_names: BTreeSet<String>,
    component_body: bool,
    view_boundary: bool,
}
impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.source[self.at..]
    }
    fn ws(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }
    fn eat(&mut self, token: &str) -> bool {
        if self.rest().starts_with(token) {
            self.at += token.len();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        if self.eat(token) {
            Ok(())
        } else {
            self.fail(&format!("Expected {token}"))
        }
    }
    fn fail<T>(&self, message: &str) -> Result<T> {
        let prefix = &self.source[..self.at];
        let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
        let col = prefix.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        Err(format!("Markup {line}:{col}: {message}"))
    }
    fn step(&mut self, depth: usize) -> Result<()> {
        self.steps += 1;
        if depth > 40 {
            self.fail(&format!("Markup complexity limit: parser nesting depth {depth}/40 ({} source bytes)",self.source.len()))
        } else if self.steps > MAX_MARKUP_STEPS {
            self.fail(&format!("Markup complexity limit: parser steps {}/{MAX_MARKUP_STEPS} ({} source bytes)",self.steps,self.source.len()))
        } else {
            Ok(())
        }
    }
    fn ident(&mut self) -> Result<String> {
        let mut b = self.rest().bytes();
        if !b
            .next()
            .is_some_and(|x| x.is_ascii_alphabetic() || x == b'_')
        {
            return self.fail("Expected identifier");
        }
        let n = 1 + b
            .take_while(|x| x.is_ascii_alphanumeric() || *x == b'_')
            .count();
        let s = self.rest()[..n].to_owned();
        self.at += n;
        Ok(s)
    }
    fn quoted(&self) -> bool {
        self.rest().starts_with(['"', '\''])
    }
    fn take_char(&mut self) -> Result<char> {
        let c = self
            .rest()
            .chars()
            .next()
            .ok_or("Unexpected end of markup")?;
        self.at += c.len_utf8();
        Ok(c)
    }
    fn hex_unit(&mut self) -> Result<u16> {
        let mut code = 0_u16;
        for _ in 0..4 {
            let c = self.take_char()?;
            code = code * 16 + c.to_digit(16).ok_or("Invalid Unicode escape")? as u16;
        }
        Ok(code)
    }
    fn string(&mut self) -> Result<String> {
        let quote = self.take_char()?;
        if !matches!(quote, '\'' | '"') {
            return self.fail("Expected quoted string");
        }
        let mut out = String::new();
        loop {
            let c = self.take_char()?;
            if c == quote {
                return Ok(out);
            }
            if c.is_control() && (c as u32) < 32 {
                return self.fail("Unescaped control in string");
            }
            if c != '\\' {
                out.push(c);
                continue;
            }
            let c = match self.take_char()? {
                '"' => '"',
                '\'' if quote == '\'' => '\'',
                '\\' => '\\',
                '/' => '/',
                'b' => '\x08',
                'f' => '\x0c',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'u' => {
                    let high = self.hex_unit()?;
                    let code = if (0xd800..=0xdbff).contains(&high) {
                        self.expect("\\u")?;
                        let low = self.hex_unit()?;
                        if !(0xdc00..=0xdfff).contains(&low) {
                            return self.fail("Invalid Unicode surrogate");
                        }
                        0x10000 + ((high as u32 - 0xd800) << 10) + (low as u32 - 0xdc00)
                    } else {
                        high as u32
                    };
                    char::from_u32(code).ok_or("Invalid Unicode scalar")?
                }
                _ => return self.fail("Invalid string escape"),
            };
            out.push(c);
        }
    }
    fn keyword(&mut self, word: &str) -> bool {
        if self.rest().strip_prefix(word).is_some_and(|tail| {
            !tail
                .as_bytes()
                .first()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        }) {
            self.at += word.len();
            true
        } else {
            false
        }
    }
    fn state_declaration(
        &mut self,
        is_state: bool,
        state: &mut Map,
        derived: &mut Map,
    ) -> Result<()> {
        self.ws();
        let name = self.ident()?;
        self.ws();
        self.expect("=")?;
        self.ws();
        if state.contains_key(&name)
            || derived.contains_key(&name)
            || self.parameter_names.contains(&name)
            || reserved_name(&name)
        {
            return self.fail("Duplicate or reserved declaration");
        }
        if self.component_body {
            self.local_names.insert(name.clone());
        }
        let value = self.expr(0, 0)?;
        self.ws();
        self.expect(";")?;
        self.ws();
        if is_state && value.clone().decode::<crate::dsl::RuntimeValue>().is_err() {
            return self.fail("State initializer must be a bounded typed literal");
        }
        self.put(if is_state { state } else { derived }, &name, value)
    }
    fn declarations(&mut self) -> Result<[(&'static str, Map); 4]> {
        let (mut state, mut derived, mut datasets, mut components) =
            (Map::new(), Map::new(), Map::new(), Map::new());
        if self.keyword("ui") {
            self.modern = true;
            self.ws();
            self.expect(";")?;
            self.ws();
        }
        loop {
            if self.keyword("state") {
                self.modern = true;
                self.state_declaration(true, &mut state, &mut derived)?;
            } else if self.keyword("derive") {
                self.modern = true;
                self.state_declaration(false, &mut state, &mut derived)?;
            } else if self.keyword("collection") {
                self.modern = true;
                self.ws();
                let name = self.ident()?;
                self.ws();
                self.expect("=")?;
                self.ws();
                let value = self.expr(0, 0)?;
                self.ws();
                self.expect(";")?;
                self.ws();
                self.put(&mut datasets, &name, value)?;
            } else if self.keyword("component") {
                self.modern = true;
                let (name, definition) = self.component_declaration()?;
                self.put(&mut components, &name, definition)?;
                self.ws();
            } else {
                break;
            }
        }
        Ok([
            ("state", state),
            ("derived", derived),
            ("datasets", datasets),
            ("components", components),
        ])
    }
    fn component_declaration(&mut self) -> Result<(String, Value)> {
        self.ws();
        let name = self.ident()?;
        if builtin_name(&name) || !self.definitions.insert(name.clone()) {
            return self.fail("Duplicate component or built-in tag name");
        }
        self.ws();
        self.expect("(")?;
        self.ws();
        let mut params = Vec::new();
        if !self.eat(")") {
            loop {
                let p = self.ident()?;
                if params.len() >= 8
                    || reserved_name(&p)
                    || matches!(p.as_str(), "key" | "id" | "type")
                    || !self.parameter_names.insert(p.clone())
                {
                    return self.fail("Invalid component parameter");
                }
                params.push(p.into());
                self.ws();
                if self.eat(")") {
                    break;
                }
                self.expect(",")?;
                self.ws();
            }
        }
        self.ws();
        self.expect("{")?;
        self.ws();
        self.component_body = true;
        let mut state = Map::new();
        let mut derived = Map::new();
        loop {
            if self.keyword("state") {
                self.state_declaration(true, &mut state, &mut derived)?;
            } else if self.keyword("derive") {
                self.state_declaration(false, &mut state, &mut derived)?;
            } else {
                break;
            }
        }
        for expr in derived.values_mut() {
            resolve_forward_locals(expr, &self.local_names);
        }
        let mut children = Vec::new();
        while !self.eat("}") {
            let child = if self.rest().starts_with('{') {
                self.conditional_child(1, "define")?
            } else {
                self.node(1, "define")?
            };
            self.push_view(&mut children, child)?;
            self.ws();
        }
        if children.is_empty() {
            return self.fail("Component body requires a view");
        }
        self.component_body = false;
        self.local_names.clear();
        self.parameter_names.clear();
        Ok((
            name,
            Value::record([
                ("parameters", Value::Array(params)),
                ("state", Value::Object(state)),
                ("derived", Value::Object(derived)),
                ("children", Value::Array(children)),
            ]),
        ))
    }
    fn target_name(&self, name: String) -> String {
        if self.local_names.contains(&name) {
            format!("local.{name}")
        } else {
            name
        }
    }
    fn conditional_child(&mut self, depth: usize, parent: &str) -> Result<Value> {
        self.step(depth)?;
        self.expect("{")?;
        self.ws();
        self.view_boundary = true;
        let condition = self.expr(0, depth + 1)?;
        self.view_boundary = false;
        self.ws();
        let ternary = if self.eat("&&") {
            false
        } else if self.eat("?") {
            true
        } else {
            return self.fail("Expected condition && <View/> or condition ? <View/> : <View/>");
        };
        self.ws();
        let mut yes=Vec::new();
        let branch=self.node(depth + 1, parent)?;
        self.push_view(&mut yes,branch)?;
        self.ws();
        let no = if ternary {
            self.expect(":")?;
            self.ws();
            let n = self.node(depth + 1, parent)?;
            self.ws();
            let mut branch=Vec::new();self.push_view(&mut branch,n)?;branch
        } else {
            vec![]
        };
        self.expect("}")?;
        Ok(Value::record([
            ("type", "if".into()),
            ("condition", condition),
            ("then", Value::Array(yes)),
            ("otherwise", Value::Array(no)),
        ]))
    }
    fn binding_target(&self, value: Value) -> Result<Value> {
        if let Some(name) = value
            .get("var")
            .or_else(|| value.get("global"))
            .and_then(Value::as_str)
        {
            return Ok(name.into());
        }
        if let Some(name) = value.get("local").and_then(Value::as_str) {
            return Ok(Value::record([("local_name", name.into())]));
        }
        self.fail("Binding requires a writable state name or local.name")
    }
    fn handler(&mut self, change: bool, depth: usize) -> Result<Value> {
        self.step(depth)?;
        self.ws();
        let mut params = Vec::new();
        if self.eat("(") {
            self.ws();
            if !self.eat(")") {
                loop {
                    params.push(self.ident()?);
                    self.ws();
                    if self.eat(")") {
                        break;
                    }
                    self.expect(",")?;
                    self.ws();
                    if params.len() >= 2 {
                        return self.fail("At most two event parameters");
                    }
                }
            }
        } else if change {
            params.push(self.ident()?);
        } else {
            return self.fail("Click handler requires () =>");
        }
        if (!change && !params.is_empty())
            || params.len() > 2
            || params.iter().collect::<BTreeSet<_>>().len() != params.len()
            || params.iter().any(|p| reserved_name(p))
        {
            return self.fail("Invalid event parameters");
        }
        self.ws();
        self.expect("=>")?;
        self.ws();
        self.event_names = params
            .into_iter()
            .zip(["event_value", "event_previous"].map(str::to_owned))
            .collect();
        let block = self.eat("{");
        self.ws();
        let mut assignments = Map::new();
        let mut exclusive = None;
        let mut edits = Vec::new();
        loop {
            self.step(depth + 1)?;
            let setter = self.ident()?;
            self.ws();
            self.expect("(")?;
            self.ws();
            if setter == "reset" {
                if change || !assignments.is_empty() || !edits.is_empty() || exclusive.is_some() {
                    return self.fail("Reset must be a single click action");
                }
                self.expect(")")?;
                exclusive = Some(Value::record([("kind", "reset".into())]));
            } else if matches!(setter.as_str(), "insert" | "update" | "remove" | "move" | "clear") {
                if exclusive.is_some() || assignments.len() + edits.len() >= 16 {
                    return self.fail("Collection edits require a bounded event transaction");
                }
                let action = self.collection_action(&setter, depth + 1)?;
                edits.push(Value::record([("dataset", action["dataset"].clone()), ("edit", action["edit"].clone())]));
            } else {
                if exclusive.is_some() {
                    return self.fail("Cannot combine reset with assignments");
                }
                let target = if setter == "set" {
                    let name = self.ident()?;
                    let target = if matches!(name.as_str(), "local" | "global") && self.eat(".") {
                        let field = self.ident()?;
                        if name == "local" {
                            format!("local.{field}")
                        } else {
                            field
                        }
                    } else {
                        if self.event_names.contains_key(&name)
                            || self.parameter_names.contains(&name)
                        {
                            return self.fail("Event parameters and component props are read-only");
                        }
                        self.target_name(name)
                    };
                    self.ws();
                    self.expect(",")?;
                    self.ws();
                    target
                } else if let Some(name) = setter
                    .strip_prefix("set")
                    .filter(|s| s.as_bytes().first().is_some_and(u8::is_ascii_uppercase))
                {
                    let name = format!("{}{}", name[..1].to_ascii_lowercase(), &name[1..]);
                    if self.parameter_names.contains(&name) {
                        return self.fail("Component props are read-only");
                    }
                    self.target_name(name)
                } else {
                    return self.fail("Unsupported handler action");
                };
                let value = self.expr(0, depth + 1)?;
                self.ws();
                self.expect(")")?;
                if assignments.len() + edits.len() >= 16 {
                    return self.fail("Event assignment limit");
                }
                self.put(&mut assignments, &target, value)?;
            }
            self.ws();
            if !block {
                break;
            }
            if self.eat("}") {
                break;
            }
            self.expect(";")?;
            self.ws();
            if self.eat("}") {
                break;
            }
        }
        self.event_names.clear();
        if change {
            if edits.is_empty() { return Ok(Value::Object(assignments)); }
            return Ok(Value::record([("kind", "transaction".into()), ("values", Value::Object(assignments)), ("edits", Value::Array(edits))]));
        }
        if let Some(action) = exclusive {
            return Ok(action);
        }
        if !edits.is_empty() {
            if assignments.is_empty() && edits.len() == 1 {
                let edit = edits.pop().unwrap();
                return Ok(Value::record([("kind", "edit_collection".into()), ("dataset", edit["dataset"].clone()), ("edit", edit["edit"].clone())]));
            }
            return Ok(Value::record([("kind", "transaction".into()), ("values", Value::Object(assignments)), ("edits", Value::Array(edits))]));
        }
        if assignments.len() == 1 {
            let (name, value) = assignments.into_iter().next().unwrap();
            let target = if let Some(local) = name.strip_prefix("local.") {
                Value::record([("local_name", local.into())])
            } else {
                name.into()
            };
            Ok(Value::record([
                ("kind", "set".into()),
                ("var", target),
                ("value", value),
            ]))
        } else {
            Ok(Value::record([
                ("kind", "batch".into()),
                ("values", Value::Object(assignments)),
            ]))
        }
    }
    fn collection_action(&mut self, op: &str, depth: usize) -> Result<Value> {
        let dataset = if self.quoted() {
            self.string()?
        } else {
            self.ident()?
        };
        self.ws();
        let mut edit = Map::from([("op".into(), op.into())]);
        if op != "clear" {
            self.expect(",")?;
            let id = self.expr(0, depth + 1)?;
            self.put(&mut edit, "id", id)?;
            self.ws();
            if matches!(op, "insert" | "update") {
                self.expect(",")?;
                let values = self.expr(0, depth + 1)?;
                self.put(&mut edit, "values", values)?;
                self.ws();
            } else if op == "move" && self.eat(",") {
                let before = self.expr(0, depth + 1)?;
                self.put(&mut edit, "before", before)?;
                self.ws();
            }
        }
        self.expect(")")?;
        Ok(Value::record([
            ("kind", "edit_collection".into()),
            ("dataset", dataset.into()),
            ("edit", Value::Object(edit)),
        ]))
    }
    fn computed_text(&mut self, depth: usize) -> Result<(String, Option<Value>)> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut has_expr = false;
        let mut has_legacy = false;
        while !self.rest().starts_with('<') {
            if self.rest().is_empty() {
                return self.fail("Missing closing tag");
            }
            if self.eat("{{") {
                has_legacy = true;
                let end = self
                    .rest()
                    .find("}}")
                    .ok_or("Unclosed legacy interpolation")?;
                literal.push_str("{{");
                literal.push_str(&self.rest()[..end + 2]);
                self.at += end + 2;
                continue;
            }
            if self.eat("{") {
                if !literal.is_empty() {
                    self.push(&mut parts, Value::from(decode_entities(&std::mem::take(&mut literal))))?;
                }
                let expr = self.expr(0, depth + 1)?;
                self.ws();
                self.expect("}")?;
                self.push(&mut parts, expr)?;
                has_expr = true;
                if parts.len() > 32 {
                    return self.fail("Text expression limit");
                }
            } else {
                literal.push(self.take_char()?);
            }
        }
        let literal = literal.trim_end();
        let decoded = decode_entities(literal);
        if !has_expr {
            if template_tokens(literal) != template_tokens(&decoded) {
                if !has_legacy { return Ok((String::new(), Some(decoded.into()))); }
                return self.fail("Entity cannot introduce or alter a legacy text template");
            }
            return Ok((decoded, None));
        }
        if !decoded.is_empty() {
            parts.push(decoded.into());
        }
        if has_legacy {
            return self.fail("Use either expression text or legacy interpolation, not both");
        }
        fn join(parts: &[Value]) -> Value {
            if parts.len() == 1 {
                parts[0].clone()
            } else {
                let mid = parts.len() / 2;
                call("concat", vec![join(&parts[..mid]), join(&parts[mid..])])
            }
        }
        Ok((String::new(), Some(join(&parts))))
    }
    fn put(&self, m: &mut Map, k: &str, v: Value) -> Result<()> {
        if m.contains_key(k) {
            return self.fail(&format!("Duplicate field {k}"));
        }
        if m.len() >= 64 {
            return self.fail("Object limit");
        }
        m.insert(k.into(), v);
        Ok(())
    }
    fn push(&self, a: &mut Vec<Value>, v: Value) -> Result<()> {
        if a.len() >= 512 {
            return self.fail("Array limit");
        }
        a.push(v);
        Ok(())
    }
    fn push_view(&self, children:&mut Vec<Value>, value:Value)->Result<()> {
        match value {
            Value::Array(nodes)=>{for node in nodes{self.push(children,node)?;}Ok(())},
            value=>self.push(children,value),
        }
    }
    fn scene_children(&self, fields:&mut Map, mut children:Vec<Value>)->Result<()> {
        if children.is_empty(){return Ok(());}
        if ["nodes","shapes","labels","groups"].iter().any(|key|fields.contains_key(*key)){
            return self.fail("Use scene child tags or explicit node arrays, not both");
        }
        for child in &mut children {
            let fields=child.as_object_mut().ok_or("Invalid graphics child")?;
            let kind=match fields.get("type").and_then(Value::as_str){
                Some("scene_shape")=>"shape",
                Some("scene_label")=>"label",
                Some("scene_group")=>"group",
                Some("scene_block")=>"block",
                Some("scene_rect")=>"rect",
                Some("scene_circle")=>"circle",
                Some("scene_line")=>"line",
                Some("scene_curve")=>"curve",
                Some("scene_polyline")=>"polyline",
                Some("scene_polygon")=>"polygon",
                Some("scene_layer")=>"layer",
                Some("scene_connect")=>"connect",
                _=>return self.fail("Graphics accepts scene geometry, label and group children"),
            };
            fields.insert("type".into(),kind.into());
        }
        self.put(fields,"nodes",Value::Array(children))
    }
    fn finish_graphics(&self, mut fields:Map, children:Vec<Value>)->Result<Value>{
        fields.remove("type");
        let spec=if let Some(spec)=fields.remove("spec"){
            if !fields.is_empty()||!children.is_empty(){return self.fail("Use either Graphics spec or direct scene properties and children");}
            spec
        }else{
            self.scene_children(&mut fields,children)?;
            Value::Object(fields)
        };
        Ok(Value::record([("type","graphics".into()),("spec",spec)]))
    }
    fn wrap_spec(&self,mut fields:Map,kind:&str)->Result<Value>{
        fields.remove("type");
        let spec=if let Some(spec)=fields.remove("spec"){
            if !fields.is_empty(){return self.fail("Use either spec or direct properties");}spec
        }else{Value::Object(fields)};
        Ok(Value::record([("type",kind.into()),("spec",spec)]))
    }
    fn scene_click(&self, action:Value)->Result<Value>{
        match action.get("kind").and_then(Value::as_str){
            Some("batch")=>Ok(action["values"].clone()),
            Some("set")=>{
                let target=&action["var"];
                let name=if let Some(n)=target.as_str(){n.to_owned()}
                    else if let Some(n)=target.get("local_name").and_then(Value::as_str){format!("local.{n}")}
                    else{return self.fail("Invalid scene click assignment");};
                Ok(Value::Object(Map::from([(name,action["value"].clone())])))
            },
            Some("transaction")=>Ok(action),
            Some("edit_collection")=>Ok(Value::record([("kind","transaction".into()),("values",Value::Object(Map::new())),("edits",Value::Array(vec![Value::record([("dataset",action["dataset"].clone()),("edit",action["edit"].clone())])]))])),
            _=>self.fail("SceneShape onClick accepts state assignments and collection edits only"),
        }
    }
    fn node(&mut self, depth: usize, parent: &str) -> Result<Value> {
        self.step(depth)?;
        self.expect("<")?;
        if self.eat(">") {
            let mut children=Vec::new();
            loop {
                self.ws();
                if self.eat("</>"){break;}
                let child=if self.rest().starts_with('{') {
                    self.conditional_child(depth+1,parent)?
                }else{self.node(depth+1,parent)?};
                self.push_view(&mut children,child)?;
            }
            return Ok(Value::Array(children));
        }
        let tag = self.ident()?;
        let direct_component = self.modern
            && self.definitions.contains(&tag)
            && !matches!(tag.as_str(), "Document" | "Define" | "Component");
        let kind = if direct_component {
            "component".to_owned()
        } else {
            match tag.as_str() {
                "For" => "repeat".to_owned(),
                _ => snake(&tag),
            }
        };
        if matches!(
            kind.as_str(),
            "define" | "then" | "otherwise" | "tab" | "slide"
        ) && !matches!(
            (kind.as_str(), parent),
            ("define", "document")
                | ("then" | "otherwise", "if")
                | ("tab", "tabs")
                | ("slide", "carousel")
        ) {
            return self.fail("Structural tag in the wrong container");
        }
        if matches!(kind.as_str(),"scene_group"|"scene_shape"|"scene_label"|"scene_block"|"scene_rect"|"scene_circle"|"scene_line"|"scene_curve"|"scene_polyline"|"scene_polygon"|"scene_layer"|"scene_connect")&&!matches!(parent,"graphics"|"scene_group"|"scene_layer"){
            return self.fail("Scene tags must be direct children of Graphics or SceneGroup");
        }
        let mut m = Map::new();
        self.put(&mut m, "type", Value::from(kind.as_str()))?;
        let closed = loop {
            let before = self.at;
            self.ws();
            if self.eat("/>") {
                break true;
            }
            if self.eat(">") {
                break false;
            }
            if before == self.at {
                return self.fail("Separate attributes with whitespace");
            }
            let raw = self.ident()?;
            let handler = matches!(raw.as_str(), "onClick" | "onChange") && !direct_component;
            let mut k = if direct_component {
                raw.clone()
            } else {
                snake(&raw)
            };
            k = match (kind.as_str(), raw.as_str()) {
                ("button", "onClick") => "action".into(),
                ("if", "when") => "condition".into(),
                ("repeat" | "data_table", "each") => "source".into(),
                ("repeat" | "scene_group", "as") => "alias".into(),
                ("scene_group", "indexAs") => "index_alias".into(),
                ("component", "key") => "id".into(),
                (_, "bind") if !direct_component => "var".into(),
                _ => k,
            };
            self.ws();
            self.expect("=")?;
            self.ws();
            let mut v = if handler {
                if (raw == "onClick" && !matches!(kind.as_str(),"button"|"scene_shape"|"scene_block"|"scene_rect"|"scene_circle"|"scene_line"|"scene_curve"|"scene_polyline"|"scene_polygon"))
                    || (raw == "onChange"
                        && !matches!(
                            kind.as_str(),
                            "slider" | "checkbox" | "switch" | "select" | "radio" | "input" | "tabs" | "carousel" | "disclosure"
                        ))
                {
                    return self.fail("Unsupported handler for this component");
                }
                self.expect("{")?;
                let v = self.handler(raw == "onChange", depth + 1)?;
                self.ws();
                self.expect("}")?;
                if kind.starts_with("scene_"){self.scene_click(v)?}else{v}
            } else if self.quoted() {
                let literal = self.string()?;
                if matches!((kind.as_str(), k.as_str()), ("markdown", "text") | ("math", "tex")) {
                    Value::from(literal) // Embedded languages own their escaping.
                } else {
                    let decoded = decode_entities(&literal);
                    if template_tokens(&literal) != template_tokens(&decoded) {
                        if kind == "text" && k == "text" && template_tokens(&literal).is_empty() {
                            k = "value".into();
                            Value::from(decoded) // ComputedText literal; no interpolation.
                        } else if kind == "button" && k == "label" && template_tokens(&literal).is_empty() {
                            call("concat", vec![decoded.into(), "".into()])
                        } else {
                            return self.fail("Entity cannot introduce or alter a legacy attribute template");
                        }
                    } else { Value::from(decoded) }
                }
            } else {
                self.expect("{")?;
                let v = self.expr(0, depth + 1)?;
                self.ws();
                self.expect("}")?;
                v
            };
            if raw == "bind" && !direct_component {
                v = self.binding_target(v)?;
            }

            self.put(&mut m, &k, v)?;
        };
        if kind=="scene_group"&&(m.contains_key("each")||m.contains_key("repeat")) {
            for (field,default) in [("alias","scene_item"),("index_alias","scene_index")] {
                let name=m.get(field).and_then(Value::as_str).unwrap_or(default);
                if self.local_names.contains(name)||self.parameter_names.contains(name){return self.fail("Scene group aliases must not shadow component locals or parameters");}
            }
        }
        if matches!(kind.as_str(), "repeat" | "data_table") {
            if let Some(capacity)=m.remove("capacity") {
                let items=m.remove("source").ok_or("Expression row capacity requires each or source")?;
                if m.contains_key("dataset") {return self.fail("Use one row source");}
                let mut spec=Map::from([("items".into(),items),("capacity".into(),capacity)]);
                if let Some(key)=m.remove("key_field"){spec.insert("key_field".into(),key);}
                m.insert("source".into(),Value::Object(spec));
            } else if let Some(source)=m.get_mut("source") {
                if let Some(name)=source.get("var").and_then(Value::as_str){*source=name.into();}
            }
        }
        if tag == "For" && m.get("alias").and_then(Value::as_str)==Some("item") {
            m.remove("alias");
        }
        if direct_component {
            let id = m.remove("id").ok_or("Component requires a stable key")?;
            m.remove("type");
            let mut instance=Value::record([
                ("type", "component".into()),
                ("name", tag.clone().into()),
                ("id", id),
                ("args", Value::Object(m)),
            ]);
            if !closed {
                let mut children=Vec::new();
                loop {
                    self.ws();
                    if self.eat("</") {
                        if self.ident()?!=tag {return self.fail(&format!("Expected </{tag}>"));}
                        self.ws(); self.expect(">")?; break;
                    }
                    let child=if self.rest().starts_with('{') {
                        self.conditional_child(depth+1,"component")?
                    } else {self.node(depth+1,"component")?};
                    self.push_view(&mut children,child)?;
                }
                self.put(instance.as_object_mut().unwrap(),"children",Value::Array(children))?;
            }
            return Ok(instance);
        }
        if kind == "box" && self.modern {
            let keys=m.keys().filter(|key|matches!(key.as_str(),"direction"|"align"|"justify"|"gap"|"padding"|"radius"|"background"|"border"|"width"|"width_px"|"min_width"|"max_width"|"height"|"flex"|"columns"|"min_column_width"|"wrap"|"clip"|"opacity"|"offset"|"transition")).cloned().collect::<Vec<_>>();
            if !keys.is_empty() && m.contains_key("style") {
                return self.fail("Use either Box style or direct layout properties, not both");
            }
            if !m.contains_key("style") {
                let mut style=Map::new();
                for key in keys {
                    let mut value=m.remove(&key).expect("collected key");
                    if key=="transition" {
                        if let Some(fields)=value.as_object_mut() {
                            for (from,to) in [("durationMs","duration_ms"),("paintSpringMs","paint_spring_ms")] {
                                if let Some(v)=fields.remove(from) { self.put(fields,to,v)?; }
                            }
                        }
                    }
                    self.put(&mut style,&key,value)?;
                }
                self.put(&mut m,"style",Value::Object(style))?;
            }
            if closed && !m.contains_key("children") {self.put(&mut m,"children",Value::Array(vec![]))?;}
        }
        if kind == "define" && self.modern {
            let name = m
                .get("name")
                .and_then(Value::as_str)
                .ok_or("Define requires a name")?;
            if builtin_name(name) {
                return self.fail("Component name conflicts with a built-in tag");
            }
            if !self.definitions.insert(name.to_owned()) {
                return self.fail("Duplicate component definition");
            }
        }
        if closed {
            if kind=="graphics"{return self.finish_graphics(m,vec![]);}
            if matches!(kind.as_str(),"typography"|"segment_bar"){return self.wrap_spec(m,&kind);}
            if kind == "text" && m.contains_key("value") {
                m.insert("type".into(), "computed_text".into());
            }
            return Ok(Value::Object(m));
        }
        if kind == "math" {
            if m.contains_key("tex") {
                return self.fail("Use either a literal Math body or the tex attribute, not both");
            }
            const END: &str = "</Math>";
            let Some(end) = self.rest().find(END) else {
                return self.fail("Expected </Math> after literal TeX");
            };
            let tex = self.rest()[..end].trim().replace("\r\n", "\n");
            if tex.is_empty() {
                return self.fail("Math body must contain TeX");
            }
            self.at += end + END.len();
            self.put(&mut m, "tex", Value::from(tex))?;
            return Ok(Value::Object(m));
        }
        let mut children = Vec::new();
        let mut body = None;
        let mut text_expr = None;
        loop {
            self.ws();
            if self.eat("</") {
                if self.ident()? != tag {
                    return self.fail(&format!("Expected </{tag}>"));
                }
                self.ws();
                self.expect(">")?;
                break;
            }
            if self.rest().starts_with('<') {
                if body.is_some()
                    || matches!(kind.as_str(), "text" | "markdown" | "button" | "scene_label" | "scene_block" | "typography")
                {
                    return self.fail("Literal text tags cannot have children");
                }
                let c = self.node(depth + 1, &kind)?;
                self.push_view(&mut children, c)?;
            } else if self.modern
                && self.rest().starts_with('{')
                && !matches!(kind.as_str(), "text" | "markdown" | "button" | "scene_label" | "scene_block" | "typography")
            {
                let c = self.conditional_child(depth + 1, &kind)?;
                self.push_view(&mut children, c)?;
            } else if matches!(kind.as_str(), "text" | "markdown" | "button" | "scene_label" | "scene_block" | "typography")
                && body.is_none()
                && text_expr.is_none()
            {
                if matches!(kind.as_str(),"text"|"scene_label"|"scene_block"|"button") && self.modern {
                    let (text, expr) = self.computed_text(depth + 1)?;
                    body = Some(text);
                    text_expr = expr;
                    continue;
                }
                let Some(end) = self.rest().find('<') else {
                    return self.fail("Missing closing tag");
                };
                let literal = self.rest()[..end].trim_end();
                if kind == "markdown" {
                    body = Some(literal.to_owned());
                } else {
                    let decoded = decode_entities(literal);
                    if template_tokens(literal) != template_tokens(&decoded) {
                        if matches!(kind.as_str(), "text" | "button") && template_tokens(literal).is_empty() {
                            text_expr = Some(if kind == "button" { call("concat", vec![decoded.into(), "".into()]) } else { decoded.into() });
                        } else { return self.fail("Entity cannot introduce or alter a legacy text template"); }
                    } else { body = Some(decoded); }
                }
                self.at += end;
            } else {
                return self.fail("Expected child tag or closing tag");
            }
        }
        if let Some(expr) = text_expr {
            if kind=="text"{m.insert("type".into(), "computed_text".into());}
            let expr = if kind == "button" && expr.as_str().is_some() { call("concat", vec![expr, "".into()]) } else { expr };
            self.put(&mut m, if kind=="button"{"label"}else{"value"}, expr)?;
        } else if let Some(text) = body {
            self.put(
                &mut m,
                match kind.as_str() {
                    "button" => "label",
                    _ => "text",
                },
                text.into(),
            )?;
        }
        if kind == "text" && m.contains_key("value") {
            m.insert("type".into(), "computed_text".into());
        }
        match kind.as_str() {
            "graphics"=>return self.finish_graphics(m,children),
            "typography"|"segment_bar"=>{if !children.is_empty(){return self.fail("This tag does not accept children");}return self.wrap_spec(m,&kind);},
            "scene_group"|"scene_layer"=>self.scene_children(&mut m,children)?,
            "document" => {
                let mut defs = Map::new();
                let mut content = Vec::new();
                for mut c in children {
                    if c["type"] == "define" {
                        let o = c.as_object_mut().unwrap();
                        o.remove("type");
                        let name = o
                            .remove("name")
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .ok_or("Define requires a string name")?;
                        self.put(&mut defs, &name, c)?;
                    } else {
                        content.push(c);
                    }
                }
                if !defs.is_empty() {
                    self.put(&mut m, "components", Value::Object(defs))?;
                }
                self.put(&mut m, "children", Value::Array(content))?;
            }
            "if" => {
                if children
                    .iter()
                    .any(|c| matches!(c["type"].as_str(), Some("then" | "otherwise")))
                {
                    for mut c in children {
                        let o = c.as_object_mut().unwrap();
                        let t = o.remove("type").unwrap();
                        let Some(k @ ("then" | "otherwise")) = t.as_str() else {
                            return self.fail("Use Then/Otherwise consistently");
                        };
                        let v = o.remove("children").unwrap_or(Value::Array(vec![]));
                        if !o.is_empty() {
                            return self.fail("Branch tags only accept children");
                        }
                        self.put(&mut m, k, v)?;
                    }
                } else {
                    self.put(&mut m, "then", Value::Array(children))?;
                }
            }
            "tabs" | "carousel" => {
                let (t, k) = if kind == "tabs" {
                    ("tab", "tabs")
                } else {
                    ("slide", "slides")
                };
                for c in &mut children {
                    if c.as_object_mut().unwrap().remove("type") != Some(Value::from(t)) {
                        return self.fail("Wrong page tag");
                    }
                }
                self.put(&mut m, k, Value::Array(children))?;
            }
            _ => {
                if !children.is_empty()
                    || matches!(
                        kind.as_str(),
                        "define" | "then" | "otherwise" | "tab" | "slide" | "box"
                    )
                {
                    self.put(&mut m, "children", Value::Array(children))?;
                }
            }
        }
        Ok(Value::Object(m))
    }
    fn expr(&mut self, min: u8, depth: usize) -> Result<Value> {
        self.step(depth)?;
        self.ws();
        let mut left = self.primary(depth + 1)?;
        let mut chain = 0;
        loop {
            self.ws();
            let Some((token, op, prec, right)) = binary(self.rest()) else {
                break;
            };
            if prec < min
                || self.view_boundary
                    && token == "&&"
                    && self.rest()[token.len()..].trim_start().starts_with('<')
            {
                break;
            }
            chain += 1;
            if chain > 32 {
                return self.fail("Expression chain limit");
            }
            self.at += token.len();
            let rhs = self.expr(if right { prec } else { prec + 1 }, depth + 1)?;
            left = if op == "ne" {
                call("not", vec![call("eq", vec![left, rhs])])
            } else {
                call(op, vec![left, rhs])
            };
        }
        if min == 0
            && !(self.view_boundary
                && self
                    .rest()
                    .strip_prefix('?')
                    .is_some_and(|tail| tail.trim_start().starts_with('<')))
            && self.eat("?")
        {
            let yes = self.expr(0, depth + 1)?;
            self.ws();
            self.expect(":")?;
            let no = self.expr(0, depth + 1)?;
            left = call("if", vec![left, yes, no]);
        }
        Ok(left)
    }
    fn primary(&mut self, depth: usize) -> Result<Value> {
        let mut value=self.atom(depth)?;
        let mut count=0;
        loop {
            self.ws();
            if self.eat("["){
                let index=self.expr(0,depth+1)?;
                self.ws();self.expect("]")?;
                value=call("at",vec![value,index]);
            }else if self.eat("."){
                let field=self.ident()?;
                value=call("field",vec![value,field.into()]);
            }else{break;}
            count+=1;
            if count>16{return self.fail("Index or field access limit");}
        }
        Ok(value)
    }
    fn higher_order(&mut self,name:&str,depth:usize)->Result<Value>{
        self.step(depth)?;
        let input=self.expr(0,depth+1)?;self.ws();self.expect(",")?;self.ws();
        let seed=if name=="reduce"{let seed=self.expr(0,depth+1)?;self.ws();self.expect(",")?;self.ws();Some(seed)}else{None};
        let parenthesized=self.eat("(");self.ws();
        let first=self.ident()?;let mut params=vec![first];self.ws();
        if parenthesized && self.eat(","){self.ws();params.push(self.ident()?);self.ws();}
        if parenthesized{self.expect(")")?;self.ws();}
        if params.len()!=if seed.is_some(){2}else{1} || params.iter().any(|name|reserved_name(name)||!crate::higher_order::valid_parameter(name)) || params.iter().collect::<BTreeSet<_>>().len()!=params.len(){return self.fail("Invalid lambda parameter list");}
        self.expect("=>")?;self.ws();
        let prior=self.lambda_names.len();self.lambda_names.extend(params.iter().cloned());
        let body=self.expr(0,depth+1);self.lambda_names.truncate(prior);let body=body?;
        self.ws();self.expect(")")?;
        let mut fields=Map::from([("each".into(),name.into()),("input".into(),input),("params".into(),Value::Array(params.into_iter().map(Value::from).collect())),("body".into(),body)]);
        if let Some(seed)=seed{fields.insert("seed".into(),seed);}
        Ok(Value::Object(fields))
    }
    fn atom(&mut self, depth: usize) -> Result<Value> {
        self.step(depth)?;
        self.ws();
        if self.quoted() {
            return Ok(Value::from(self.string()?));
        }
        if self.eat("(") {
            let v = self.expr(0, depth + 1)?;
            self.ws();
            self.expect(")")?;
            return Ok(v);
        }
        if self.eat("!") {
            return Ok(call("not", vec![self.primary(depth + 1)?]));
        }
        if self.eat("-") {
            let v = self.primary(depth + 1)?;
            if let Some(n) = v.as_i64().and_then(i64::checked_neg) {
                return Ok(Value::from(n));
            }
            if let Some(n) = v.as_f64() {
                return Ok(Value::from(-n));
            }
            return Ok(call("sub", vec![Value::from(0_i64), v]));
        }
        if self.eat("[") {
            return Ok(Value::Array(self.list("]", depth + 1)?));
        }
        if self.eat("{") {
            let mut m = Map::new();
            self.ws();
            if self.eat("}") {
                return Ok(Value::Object(m));
            }
            loop {
                self.ws();
                let k = if self.quoted() {
                    self.string()?
                } else {
                    self.ident()?
                };
                self.ws();
                self.expect(":")?;
                let v = self.expr(0, depth + 1)?;
                self.put(&mut m, &k, v)?;
                self.ws();
                if self.eat("}") {
                    break;
                }
                self.expect(",")?;
                self.ws();
                if self.eat("}") {
                    break;
                }
            }
            return Ok(Value::Object(m));
        }
        if self
            .rest()
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_digit)
        {
            let start = self.at;
            self.at += self.rest().bytes().take_while(u8::is_ascii_digit).count();
            if self.eat(".") {
                let digits = self.rest().bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return self.fail("Expected fractional digits");
                }
                self.at += digits;
            }
            if self.eat("e") || self.eat("E") {
                if !self.eat("+") {
                    self.eat("-");
                }
                let digits = self.rest().bytes().take_while(u8::is_ascii_digit).count();
                if digits == 0 {
                    return self.fail("Expected exponent digits");
                }
                self.at += digits;
            }
            return parse_number(&self.source[start..self.at]);
        }
        let n = self.ident()?;
        match n.as_str() {
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "null" => return Ok(Value::Null),
            _ => {}
        }
        if self.lambda_names.iter().rev().any(|name|name==&n){return Ok(Value::record([("bound",n.into())]));}
        if self.eat(".") {
            let k = self.ident()?;
            if matches!(n.as_str(), "local" | "param") {
                return Ok(Value::Object(Map::from([(n, k.into())])));
            }
            if n == "global" {
                return Ok(Value::record([(
                    if self.component_body { "global" } else { "var" },
                    k.into(),
                )]));
            }
            if let Some(alias)=self.event_names.get(&n){return Ok(call("field",vec![Value::record([("var",alias.as_str().into())]),k.into()]));}
            if self.local_names.contains(&n)||self.parameter_names.contains(&n){
                let reference=if self.local_names.contains(&n){"local"}else{"param"};
                return Ok(call("field",vec![Value::record([(reference,n.into())]),k.into()]));
            }
            return Ok(Value::record([("__jsx_member", Value::Array(vec![
                Value::record([("var", n.into())]), k.into(),
            ]))]));
        }
        self.ws();
        if self.eat("(") {
            if matches!(n.as_str(),"map"|"filter"|"reduce"|"sort_by"){return self.higher_order(&n,depth+1);}
            let args = self.list(")", depth + 1)?;
            if n == "record" {
                if args.len()!=1 || args[0].as_object().is_none(){return self.fail("record requires one field object");}
                return Ok(Value::record([("record",args.into_iter().next().unwrap())]));
            }
            if n == "typed_array" {
                if args.len()!=2 || !matches!(&args[1],Value::Array(_)){return self.fail("typed_array requires element type and array literal");}
                let mut args=args.into_iter();let element=args.next().unwrap();
                element.clone().decode::<crate::runtime_value::ValueType>()?;
                return Ok(Value::record([("array_type",element),("items",args.next().unwrap())]));
            }
            if n == "bind" {
                if args.len() != 1 || !args[0].is_string() {
                    return self.fail("bind requires one quoted local name");
                }
                return Ok(Value::record([("local_name", args[0].clone())]));
            }
            if Value::from(n.as_str()).decode::<crate::dsl::Op>().is_err() {
                return self.fail("Unknown expression function");
            }
            return Ok(call(&n, args));
        }
        if let Some(alias) = self.event_names.get(&n) {
            return Ok(Value::record([("var", alias.as_str().into())]));
        }
        let key = if self.local_names.contains(&n) {
            "local"
        } else if self.parameter_names.contains(&n) {
            "param"
        } else {
            "var"
        };
        Ok(Value::record([(key, n.into())]))
    }
    fn list(&mut self, end: &str, depth: usize) -> Result<Vec<Value>> {
        self.ws();
        let mut a = Vec::new();
        if self.eat(end) {
            return Ok(a);
        }
        loop {
            let v = self.expr(0, depth + 1)?;
            self.push(&mut a, v)?;
            self.ws();
            if self.eat(end) {
                break;
            }
            self.expect(",")?;
            self.ws();
            if self.eat(end) {
                break;
            }
        }
        Ok(a)
    }
}
fn reserved_name(s: &str) -> bool {
    matches!(
        s,
        "local" | "param" | "global" | "true" | "false" | "null" | "event_value" | "event_previous"
    )
}
fn resolve_members(value: &mut Value, names: &BTreeSet<String>, aliases: &BTreeSet<String>) -> Result<()> {
    match value {
        Value::Object(o) if o.len() == 1 && o.contains_key("__jsx_member") => {
            let Some(Value::Array(parts)) = o.remove("__jsx_member") else { return Err("Invalid member access".into()); };
            let [base, field]: [Value; 2] = parts.try_into().map_err(|_| "Invalid member access")?;
            let key = field.as_str().ok_or("Invalid member field")?;
            *value = match base.get("var").and_then(Value::as_str) {
                Some(name) if aliases.contains(name) || !names.contains(name) => {
                    let prefix = if name == "item" { "item_".into() } else { format!("item_{name}_") };
                    Value::record([("var", format!("{prefix}{key}").into())])
                }
                _ => call("field", vec![base, field]),
            };
        }
        Value::Object(o) if o.len() == 1 && o.contains_key("record") => {
            if let Some(fields) = o.get_mut("record").and_then(Value::as_object_mut) {
                for field in fields.values_mut() { resolve_members(field, names, aliases)?; }
            }
        }
        Value::Object(o) if o.len() == 2 && o.contains_key("array_type") && o.contains_key("items") => {
            resolve_members(o.get_mut("items").unwrap(), names, aliases)?;
        }
        Value::Object(o) => {
            let kind = o.get("type").and_then(Value::as_str).map(str::to_owned);
            let mut scoped_names = names.clone();
            if matches!(kind.as_deref(), Some("document" | "local_scope")) {
                for field in ["state", "derived", "datasets"] {
                    if let Some(values) = o.get(field).and_then(Value::as_object) {
                        scoped_names.extend(values.keys().cloned());
                    }
                }
            }
            let mut scoped_aliases = aliases.clone();
            if kind.as_deref() == Some("repeat") {
                scoped_aliases.insert(o.get("alias").and_then(Value::as_str).unwrap_or("item").to_owned());
            }
            let scene_group=matches!(kind.as_deref(),Some("group"|"scene_group"))&&(o.contains_key("each")||o.contains_key("repeat"));
            if scene_group{
                for (field,default) in [("alias","scene_item"),("index_alias","scene_index")]{
                    let name=o.get(field).and_then(Value::as_str).unwrap_or(default).to_owned();
                    scoped_aliases.remove(&name);scoped_names.insert(name);
                }
            }
            for (key, child) in o {
                if kind.as_deref()==Some("form") && key=="fields" {
                    if let Value::Array(fields)=child {
                        for field in fields {
                            if let Value::Object(props)=field {
                                for (name,value) in props {
                                    if name=="row_checks" {
                                        let mut local=scoped_names.clone();local.insert("form_row".into());
                                        let mut local_aliases=aliases.clone();local_aliases.remove("form_row");
                                        resolve_members(value,&local,&local_aliases)?;
                                    }else{resolve_members(value,&scoped_names,aliases)?;}
                                }
                            }else{resolve_members(field,&scoped_names,aliases)?;}
                        }
                        continue;
                    }
                }
                if scene_group && matches!(key.as_str(),"each"|"repeat"){resolve_members(child,names,aliases)?;continue;}
                let a = if scene_group || kind.as_deref() == Some("repeat") && matches!(key.as_str(), "children" | "filter") {
                    &scoped_aliases
                } else { aliases };
                resolve_members(child, &scoped_names, a)?;
            }
        }
        Value::Array(items) => for item in items { resolve_members(item, names, aliases)?; },
        _ => {}
    }
    Ok(())
}
fn resolve_forward_locals(value: &mut Value, names: &BTreeSet<String>) {
    match value {
        Value::Object(o) if o.len()==1 && o.contains_key("record") => {
            if let Some(fields)=o.get_mut("record").and_then(Value::as_object_mut){for v in fields.values_mut(){resolve_forward_locals(v,names);}}
        }
        Value::Object(o) if o.len()==2&&o.contains_key("array_type")&&o.contains_key("items") => {
            resolve_forward_locals(o.get_mut("items").unwrap(),names);
        }
        Value::Object(o)
            if o.len() == 1
                && o.get("var")
                    .and_then(Value::as_str)
                    .is_some_and(|n| names.contains(n)) =>
        {
            let v = o.remove("var").unwrap();
            o.insert("local".into(), v);
        }
        Value::Object(o) => {
            for v in o.values_mut() {
                resolve_forward_locals(v, names);
            }
        }
        Value::Array(a) => {
            for v in a {
                resolve_forward_locals(v, names);
            }
        }
        _ => {}
    }
}
fn builtin_name(s: &str) -> bool {
    matches!(
        s,
        "Document"
            | "LocalScope"
            | "Box"
            | "Typography"
            | "SegmentBar"
            | "FileTree"
            | "Diff"
            | "DiffRef"
            | "ImageComparison"
            | "ArtifactImage"
            | "Icon"
            | "Benchmark"
            | "Column"
            | "Row"
            | "Grid"
            | "Card"
            | "Text"
            | "RichText"
            | "Markdown"
            | "Math"
            | "Divider"
            | "Badge"
            | "Callout"
            | "Repeat"
            | "DataTable"
            | "Waterfall"
            | "Section"
            | "Tabs"
            | "Carousel"
            | "Popover"
            | "Tooltip"
            | "Disclosure"
            | "Graphics"
            | "SceneGroup"
            | "SceneShape"
            | "SceneLabel"
            | "SceneBlock"
            | "SceneRect"
            | "SceneCircle"
            | "SceneLine"
            | "SceneCurve"
            | "ScenePolyline"
            | "ScenePolygon"
            | "SceneLayer"
            | "SceneConnect"
            | "Flowchart"
            | "Surface3d"
            | "ChoiceCards"
            | "Quiz"
            | "Radio"
            | "Switch"
            | "Form"
            | "FieldFeedback"
            | "Donut"
            | "Parametric"
            | "Value"
            | "Metrics"
            | "Bars"
            | "LineChart"
            | "Table"
            | "Progress"
            | "Slider"
            | "Checkbox"
            | "Select"
            | "Input"
            | "Button"
            | "If"
            | "Plot"
            | "Heatmap"
            | "Image"
            | "Scene"
            | "ComputedText"
            | "Define"
            | "Component"
            | "Then"
            | "Otherwise"
            | "Tab"
            | "Slide"
            | "For"
            | "Slot"
            | "Fill"
    )
}
fn parse_number(s: &str) -> Result<Value> {
    if s.starts_with('0') && s.as_bytes().get(1).is_some_and(u8::is_ascii_digit) {
        return Err("Leading zero".into());
    }
    if let Ok(n) = s.parse::<u64>() {
        return Ok(Value::Unsigned(n));
    }
    if let Ok(n) = s.parse::<f64>() {
        if n.is_finite() && !s.ends_with('.') {
            return Ok(Value::Float(n));
        }
    }
    Err("Invalid number".into())
}
fn call(op: &str, args: Vec<Value>) -> Value {
    Value::Object(Map::from_iter([
        ("op".into(), Value::from(op)),
        ("args".into(), Value::Array(args)),
    ]))
}
fn binary(s: &str) -> Option<(&'static str, &'static str, u8, bool)> {
    [
        ("||", "or", 1, false),
        ("&&", "and", 2, false),
        ("==", "eq", 3, false),
        ("!=", "ne", 3, false),
        ("<=", "le", 4, false),
        (">=", "ge", 4, false),
        ("<", "lt", 4, false),
        (">", "gt", 4, false),
        ("+", "add", 5, false),
        ("-", "sub", 5, false),
        ("**", "pow", 7, true),
        ("*", "mul", 6, false),
        ("/", "div", 6, false),
        ("%", "rem", 6, false),
    ]
    .into_iter()
    .find(|(t, _, _, _)| s.starts_with(t))
}
fn snake(name: &str) -> String {
    let mut s = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                s.push('_');
            }
            s.push(c.to_ascii_lowercase());
        } else {
            s.push(c);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jsx_entities_are_single_pass_unicode_literals() {
        let raw="R&amp;D R&D &lt;Tag&gt; &quot;hi&quot; &apos;x&apos; &nbsp; &#65; &#x1F600; &copy; &NotEqualTilde; &unknown; &amp;amp; &#0; &#xD800; &#1114112; &unterminated";
        let expected="R&D R&D <Tag> \"hi\" 'x' \u{a0} A 😀 © ≂\u{338} &unknown; &amp; � � � &unterminated";
        assert_eq!(decode_entities(raw),expected);
        assert_eq!(decode_entities("a&\u{0436}; &#xGG; &#; &#x; &#123456789012345678901234567890;"),"a&\u{0436}; &#xGG; &#; &#x; �");
        let doc=format!("<Document><Section title='R&amp;D'><Text>{raw}</Text><Text text='R&amp;D'/><Text text={{'R&amp;D'}}/><Markdown text='&amp;amp;'/><Math tex='x&amp;y'/></Section></Document>");
        let lowered=lower(&doc).unwrap();let section=&lowered["children"][0];
        assert_eq!(section["title"],"R&D");
        assert_eq!(section["children"][0]["text"],expected);
        assert_eq!(section["children"][1]["text"],"R&D");
        assert_eq!(section["children"][2]["text"],"R&amp;D"); // expression string is not JSX text
        assert_eq!(section["children"][3]["text"],"&amp;amp;"); // embedded Markdown owns decoding
        assert_eq!(section["children"][4]["tex"],"x&amp;y");
        let copy=crate::message_format::jsx_flow_copy_text(&crate::message_format::frame_jsx_flow("ui;<Document><Text>R&amp;D &lt;Tag&gt; &amp;amp;</Text><Text>R&D</Text><Text>{'R&amp;D'}</Text><Markdown text='&amp;amp;'/></Document>").unwrap()).unwrap();
        assert_eq!(copy,"R&D <Tag> &amp;\n\nR&D\n\nR&amp;D\n\n&amp;");
        let brace="ui;state n=9;<Document><Text>&#123;&#123;n&#125;&#125;</Text><Text text='&#123;&#123;n&#125;&#125;'/><Text>R&amp;D {n} &amp;amp;</Text></Document>";
        let copy=crate::message_format::jsx_flow_copy_text(&crate::message_format::frame_jsx_flow(brace).unwrap()).unwrap();
        assert_eq!(copy,"{{n}}\n\n{{n}}\n\nR&D 9 &amp;");
        assert!(lower("ui;state n=9;<Text>{{n}} &#123;&#123;n&#125;&#125;</Text>").is_err());
        assert_eq!(lower("ui;<Markdown>&lt;Tag&gt; &amp;amp;</Markdown>").unwrap()["text"],"&lt;Tag&gt; &amp;amp;");
    }

    #[test]
    fn native_jsx_accepts_dense_motherboard_scene_without_raising_other_limits() {
        use std::fmt::Write as _;
        let mut scene = String::from("ui; <Document><Graphics width={880} height={535}>");
        for shape in 0..61 {
            scene.push_str("<ScenePolygon fill='#668499' points={[");
            // 61 shapes, 2,640 points, 5,280 coordinates, like the reported scene.
            for point in 0..43 + usize::from(shape < 17) {
                if point != 0 { scene.push(','); }
                write!(scene, "[{}, {}]", 110 + (shape * 11 + point * 7) % 650,
                       100 + (shape * 13 + point * point) % 400).unwrap();
            }
            scene.push_str("]}/>");
        }
        scene.push_str("</Graphics></Document>");
        assert!((29_000..32_768).contains(&scene.len()), "{}", scene.len());
        let started = std::time::Instant::now();
        let framed = crate::message_format::frame_jsx_flow(&scene).unwrap();
        eprintln!("Dense native JSX: {} bytes, {:?} for framing and compilation",scene.len(),started.elapsed());
        let parts = crate::parse(&framed);
        let [crate::Part::Visual { source, .. }] = parts.as_slice() else {
            panic!("expected exactly one visual document");
        };
        let crate::dsl::Node::Document { children, .. } = crate::dsl::parse(source).unwrap() else { panic!("expected Document"); };
        let [crate::dsl::Node::Graphics { spec }] = children.as_slice() else { panic!("expected Graphics"); };
        assert_eq!(spec.all_shapes().count(), 61);

        let deep = format!("ui; {}<Text>leaf</Text>{}", "<Column>".repeat(48), "</Column>".repeat(48));
        assert!(lower(&deep).unwrap_err().contains("Markup complexity limit"));
        let large = format!("ui; <Document><Text>{}</Text></Document>", "x".repeat(32_768));
        assert!(crate::message_format::frame_jsx_flow(&large).unwrap_err().contains("32768 bytes"));
    }

    #[test]
    fn independent_program_nested_parity() {
        let program = include_str!("../../../tests/fixtures/v47_nested.jsx");
        let legacy = include_str!("../../../tests/fixtures/v46_nested.json");
        let a = crate::dsl::parse(program).unwrap();
        let b = crate::dsl::parse(legacy).unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
    }
    #[test]
    fn program_bindings_callbacks_and_conditional_text() {
        use crate::dsl::{Action, Node, RuntimeValue};
        let Node::Document {
            state,
            derived,
            children,
            ..
        } = crate::dsl::parse(include_str!("../../../tests/fixtures/v47_events.jsx")).unwrap()
        else {
            panic!()
        };
        let Node::Card { children, .. } = &children[0] else {
            panic!()
        };
        let mut env = state.clone();
        env.insert("squared".into(), derived["squared"].eval(&env).unwrap());
        let Node::ComputedText { value, .. } = &children[0] else {
            panic!()
        };
        assert_eq!(value.eval(&env).unwrap().display(), "Count: 2 · squared: 4");
        let Node::Slider { var, on_change, .. } = &children[1] else {
            panic!()
        };
        let updates =
            crate::data_ui::control_updates(&state, &env, var, RuntimeValue::Num(7.), &on_change.values).unwrap();
        assert_eq!(updates["total"].num(), Some(5.));
        assert_eq!(updates["count"].num(), Some(7.));
        let Node::Row {
            children: buttons, ..
        } = &children[3]
        else {
            panic!()
        };
        let Node::Button {
            action: Action::Set { var, value },
            ..
        } = &buttons[0]
        else {
            panic!()
        };
        assert_eq!(var, "count");
        assert_eq!(value.eval(&env).unwrap().num(), Some(3.));
        let Node::Button {
            action: Action::Batch { values },
            ..
        } = &buttons[1]
        else {
            panic!()
        };
        assert_eq!(
            crate::data_ui::batch(&state, &env, values).unwrap()["total"].num(),
            Some(0.)
        );
        let Node::If {
            condition,
            then,
            otherwise,
        } = &children[5]
        else {
            panic!()
        };
        assert_eq!(condition.eval(&env).unwrap().boolean(), Some(true));
        assert_eq!(then.len(), 1);
        assert_eq!(otherwise.len(), 1);
        assert!(matches!(&children[6],Node::If{otherwise,..} if otherwise.is_empty()));
        let Node::Document {
            state, children, ..
        } = crate::dsl::parse(
            r#"state a=1;state b=2;<Button onClick={()=>{setA(b);setB(a);}}>Swap</Button>"#,
        )
        .unwrap()
        else {
            panic!()
        };
        let Node::Button {
            action: Action::Batch { values },
            ..
        } = &children[0]
        else {
            panic!()
        };
        let swap = crate::data_ui::batch(&state, &state, values).unwrap();
        assert_eq!(swap["a"].num(), Some(2.));
        assert_eq!(swap["b"].num(), Some(1.));
    }
    #[test]
    fn component_lexical_props_and_forward_derived() {
        use crate::dsl::Node;
        let src = r#"state count=9;
            component Counter(title) {
                state count=2;
                derive twice=next*2;
                derive next=count+global.count;
                <Card title={title}>
                    <Text>{twice}</Text>
                    <Button onClick={()=>setCount(count+1)}>Add</Button>
                </Card>
            }
            <Row><Counter key='a' title='A'/><Counter key='b' title='B'/></Row>"#;
        let Node::Document { state, .. } = crate::dsl::parse(src).unwrap() else {
            panic!()
        };
        assert_eq!(state["count"].num(), Some(9.));
        assert_eq!(state["__cmp_a_count"].num(), Some(2.));
        assert_eq!(state["__cmp_b_count"].num(), Some(2.));
    }
    #[test]
    fn input_events_share_typed_semantics_across_frontends() {
        let jsx=crate::dsl::parse(include_str!("../../../tests/fixtures/v50_input.jsx")).unwrap();
        let json=crate::dsl::parse(include_str!("../../../tests/fixtures/v50_input.json")).unwrap();
        assert_eq!(format!("{jsx:?}"),format!("{json:?}"));
        for source in [
            r#"state note="";<Input bind={note} label="Note" onChange={v=>setNote(v)}/>"#,
            r#"state note="";state n=0;<Input bind={note} label="Note" onChange={v=>setN(v)}/>"#,
        ] {assert!(crate::dsl::parse(source).is_err(),"{source}");}
    }
    #[test]
    fn document_members_and_forward_component_members() {
        let source = r#"derive n=cfg.nested.n;
            state cfg=record({nested:record({n:4})});
            component Panel(){derive k=local_cfg.n; state local_cfg=record({n:3});<Text>{k+cfg.nested.n}</Text>}
            <Row><Text>{n}</Text><Panel key='p'/></Row>"#;
        let explicit = source.replace("cfg.nested.n", "field(field(cfg,'nested'),'n')")
            .replace("local_cfg.n", "field(local_cfg,'n')");
        let a = crate::dsl::parse(source).unwrap();
        let b = crate::dsl::parse(&explicit).unwrap();
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
        assert!(crate::dsl::parse(r#"state cfg=record({n:2});<Text>{cfg.missing}</Text>"#).is_err());
        assert!(crate::dsl::parse(r#"<Document state={{cfg:record({n:2})}}><Value label='n' value={cfg.n}/></Document>"#).is_ok());
    }
    #[test]
    fn row_alias_shadows_document_member_only_inside_row_scope() {
        let source = r#"state run=record({n:9});state rows=[record({id:'a',n:2})];
          <Row><Text>{run.n}</Text><For each={rows} capacity={1} as='run' filter={run.n>0}>
          <Text>{run.n+global.run.n}</Text></For><Text>{run.n}</Text></Row>"#;
        let explicit = r#"state run=record({n:9});state rows=[record({id:'a',n:2})];
          <Row><Text>{field(run,'n')}</Text><For each={rows} capacity={1} as='run' filter={item_run_n>0}>
          <Text>{item_run_n+field(run,'n')}</Text></For><Text>{field(run,'n')}</Text></Row>"#;
        let a=crate::dsl::parse(source).unwrap();let b=crate::dsl::parse(explicit).unwrap();
        assert_eq!(format!("{a:?}"),format!("{b:?}"));
    }
    #[test]
    fn fragments_are_flattened_without_layout_nodes(){
        for (a,b) in [
            ("<Row><><Text>A</Text><><Text>B</Text></></><Text>C</Text></Row>","<Row><Text>A</Text><Text>B</Text><Text>C</Text></Row>"),
            ("state show=true;<Row>{show ? <><Text>A</Text><Text>B</Text></> : <></>}</Row>","state show=true;<Row><If when={show}><Text>A</Text><Text>B</Text></If></Row>"),
            ("<><Text>A</Text><Text>B</Text></>","<Document><Text>A</Text><Text>B</Text></Document>"),
            ("component C(){<><Text>A</Text><Text>B</Text></>}<C key='c'/>","component C(){<Text>A</Text><Text>B</Text>}<C key='c'/>"),
        ]{let a=crate::dsl::parse(a).unwrap();let b=crate::dsl::parse(b).unwrap();assert_eq!(format!("{a:?}"),format!("{b:?}"));}
        assert!(crate::dsl::parse("<Row><><Text>A</Text></Row>").is_err());
    }
    #[test]
    fn modern_frontend_rejects_bad_actions_and_views() {
        for source in [
            "state x=1;state x=2;<Text>bad</Text>",
            "state x=1;derive y=x+1;<Button onClick={()=>setY(2)}>bad</Button>",
            "state x=1;<Button onClick={()=>fetch('url')}>bad</Button>",
            "state x=1;<Button onClick={()=>{setX(1);setX(2);}}>bad</Button>",
            "state x=1;<Button onClick={()=>{setX(1);reset();}}>bad</Button>",
            "state x=1;<Slider bind={x} min={0} max={5} label='x' onChange={v=>setX(v)}/>",
            "state x=1;<Slider bind={x+1} min={0} max={5} label='x'/>",
            "ui;<Row>{true ? <Text>ok</Text> : <Value label='x' value={missing}/>}</Row>",
            "component Counter(title){<Button onClick={()=>setTitle('x')}>bad</Button>}<Counter key='a' title='A'/>",
            "component Counter(){state x=0;derive a=b;derive b=a;<Text>{a}</Text>}<Counter key='a'/>",
            "component Counter(){<Counter key='a'/>}<Counter key='b'/>",
            "component Text(){<Text>bad</Text>}<Text>bad</Text>",
            "state x=1;<Text>{x} {{x}}</Text>",
            "<Text value={1.e2}/>",
            "<Text value={1e+}/>",
            "<Text value={01}/>",
            r#"<Text text="\uD800"/>"#,
            r#"<Text text="\uDC00"/>"#,
            r#"{"type":"text","text":"a","text":"b"}"#,
        ] {
            assert!(crate::dsl::parse(source).is_err(), "Accepted {source}");
        }
        assert!(crate::dsl::parse(r#"ui;<Text>Привет {2+3}</Text>"#).is_ok());
        let src = lower(r#"<Text text='\uD83D\uDE00 \u0410 \n'/>"#).unwrap();
        assert_eq!(src["text"].as_str(), Some("😀 А \n"));
        assert!(crate::dsl::parse(r#"<Text>literal {not_an_expression}</Text>"#).is_ok());
        assert_eq!(crate::message_format::attachment_references("```agent-ui\nui; <ImageComparison spec={{before_message_id:1,after_message_id:2}}/>\n```").len(),1);
    }
    #[test]
    fn full_fixture_parity() {
        for (markup, legacy) in [
            (
                include_str!("../../../tests/fixtures/v46_nested.ui"),
                include_str!("../../../tests/fixtures/v46_nested.json"),
            ),
            (
                include_str!("../../../tests/fixtures/v45_scoped.ui"),
                include_str!("../../../tests/fixtures/v45_scoped.json"),
            ),
            (
                include_str!("../../../tests/fixtures/v45_composition.ui"),
                include_str!("../../../tests/fixtures/v45_composition.json"),
            ),
        ] {
            assert_eq!(
                lower(markup).unwrap(),
                serde_json::from_str::<Value>(legacy).unwrap()
            );
            assert_eq!(
                format!("{:?}", crate::dsl::parse(markup).unwrap()),
                format!("{:?}", crate::dsl::parse(legacy).unwrap())
            );
        }
    }
    #[test]
    fn expression_precedence_and_ternary() {
        let source = r#"<Document state={{n:4,enabled:true}}><If condition={enabled}><Then><Value label="N" value={n + 2 * 3 ** 2}/></Then><Otherwise><Value label="N" value={enabled ? 1 : -2}/></Otherwise></If></Document>"#;
        let root = lower(source).unwrap();
        let e: crate::dsl::Expr = root["children"][0]["then"][0]["value"]
            .clone()
            .decode()
            .unwrap();
        let vars: crate::dsl::Vars = root["state"].clone().decode().unwrap();
        assert_eq!(e.eval(&vars).unwrap().num(), Some(22.));
        assert!(crate::dsl::parse(source).is_ok());
        let e: crate::dsl::Expr =
            lower(r#"<Value label="X" value={false ? 1/0 : 7}/>"#).unwrap()["value"]
                .clone()
                .decode()
                .unwrap();
        assert_eq!(e.eval(&crate::dsl::Vars::new()).unwrap().num(), Some(7.));
    }
    #[test]
    fn malformed_and_unsupported_rejected() {
        for source in [
            r#"<Text>Привет</Row>"#,
            r#"<Text text="a" text="b"/>"#,
            r#"<Text text="a">b</Text>"#,
            r#"<Text text="a"/><Text text="b"/>"#,
            r#"<Value label="X" value={fetch("url")}/>"#,
            r#"<Button label="X" action={() => 1}/>"#,
            r#"<Row><Slide label="X" value="x"/></Row>"#,
            r#"<Document state={{a:1,a:2}}><Text>Hi</Text></Document>"#,
            r#"<If condition={true}><Then bad={1}/></If>"#,
            r#"<Text text="a" extra={false}/>"#,
            r#"<Value label="X" value={unknown}/>"#,
            r#"<Value label="X" value={sqrt(1,2)}/>"#,
        ] {
            assert!(crate::dsl::parse(source).is_err(), "accepted {source}");
        }
        assert!(
            lower(&format!(
                "{}<Text>ok</Text>{}",
                "<Row>".repeat(60),
                "</Row>".repeat(60)
            ))
            .is_err()
        );
        assert!(
            lower(&format!(
                "<Value label=\"x\" value={{{}1}}/>",
                "1+".repeat(100)
            ))
            .is_err()
        );
        assert!(
            lower(&format!(
                "<Value label=\"x\" value={{{}true}}/>",
                "!".repeat(100)
            ))
            .is_err()
        );
    }
    #[test]
    fn framing_and_references() {
        let v = "```agent-ui\n<Text>Привет {{name}}</Text>\n```";
        assert_eq!(
            crate::message_format::validate(v).valid,
            crate::message_format::validate(
                "```agent-ui\n{\"type\":\"text\",\"text\":\"Привет {{name}}\"}\n```"
            )
            .valid
        );
        assert!(crate::message_format::validate("```agent-ui\n<Text>Привет</Text>\n```").valid);
        assert!(!crate::message_format::validate("> ```agent-ui\n> <Text>Hi</Text>\n> ```").valid);
        assert_eq!(
            crate::message_format::validate("````text\n```agent-ui\n<Text>Hi</Text>\n```\n````")
                .visual_blocks,
            0
        );
        let image =
            "```agent-ui\n<ImageComparison spec={{before_message_id:1,after_message_id:2}}/>\n```";
        assert_eq!(crate::message_format::attachment_references(image).len(), 1);
        assert!(!crate::message_format::validate("```agent-ui\n<Row><ImageComparison spec={{before_message_id:1,after_message_id:2}}/></Row>\n```").valid);
    }
}

#[cfg(test)]
mod text_property_tests {
    use crate::dsl::parse;
    #[test]
    fn text_properties_share_typed_ast_and_reject_nontext(){
        let jsx="state cfg=record({name:'Trial'});state n=2;state note='';<Card title={cfg.name}><Value label={concat(cfg.name,' result')} value={n}/><Input label={cfg.name} placeholder={cfg.name} bind={note}/><Button onClick={()=>setN(3)}>{cfg.name}</Button></Card>";
        let json=r#"{"type":"document","state":{"cfg":{"record":{"name":"Trial"}},"n":2,"note":""},"children":[{"type":"card","title":{"op":"field","args":[{"var":"cfg"},"name"]},"children":[{"type":"value","label":{"op":"concat","args":[{"op":"field","args":[{"var":"cfg"},"name"]}," result"]},"value":{"var":"n"}},{"type":"input","label":{"op":"field","args":[{"var":"cfg"},"name"]},"placeholder":{"op":"field","args":[{"var":"cfg"},"name"]},"var":"note"},{"type":"button","label":{"op":"field","args":[{"var":"cfg"},"name"]},"action":{"kind":"set","var":"n","value":3}}]}]}"#;
        assert_eq!(format!("{:?}",parse(jsx).unwrap()),format!("{:?}",parse(json).unwrap()));
        for bad in ["state n=2;<Card title={n}/>","state n=2;<Value label={missing} value={n}/>","state n=2;<Slider bind={n} min={0} max={5} label={true}/>","state cfg=record({name:'Trial'});<Card title={cfg.missing}/>"] {assert!(parse(bad).is_err(),"accepted {bad}");}
        assert!(parse("state n=2;<Card title='{{n}}'><Button label='Change' onClick={()=>setN(3)}/></Card>").is_ok());
    }
    #[test]
    fn design_fixture_is_valid(){
        parse(include_str!("../../../tests/fixtures/v56_style.jsx")).unwrap();
    }
}
