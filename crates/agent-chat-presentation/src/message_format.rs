use serde::Serialize;
pub use crate::{parse, CodeFile, Part};

#[derive(Debug,Serialize)]
pub struct Diagnostic {pub line:usize,pub message:String}
#[derive(Debug,Serialize)]
pub struct Validation {pub valid:bool,pub visual_blocks:usize,pub diagnostics:Vec<Diagnostic>}
pub fn compile_visual(source:&str,closed:bool,top_level:bool)->Result<crate::dsl::Node,String>{
    crate::compile_visual(source,closed,top_level,crate::dsl::parse)
}
/// Extract only successfully compiled, standalone references. Invalid visual blocks never render.
pub fn diff_references(src:&str)->Vec<(usize,String)>{
    if src.len()>65536{return vec![];}
    parse(src).into_iter().filter_map(|p|match p{
        Part::Visual{source,line,closed,top_level,..} if closed&&top_level&&crate::dsl::authoring_source(&source).ok().is_some_and(|v|v.get("type").and_then(crate::ui_source::Source::as_str)==Some("diff_ref"))=>match compile_visual(&source,closed,top_level){Ok(crate::dsl::Node::DiffRef{snapshot_id})=>Some((line,snapshot_id)),_=>None},_=>None
    }).collect()
}
pub fn attachment_references(src:&str)->Vec<(usize,crate::image_comparison::ComparisonSpec)> {
    if src.len()>65536{return vec![];}
    parse(src).into_iter().filter_map(|p|match p {
        Part::Visual{source,line,closed,top_level,..} if closed&&top_level&&crate::dsl::authoring_source(&source).ok().is_some_and(|v|v.get("type").and_then(crate::ui_source::Source::as_str)==Some("image_comparison"))=>match compile_visual(&source,closed,top_level){Ok(crate::dsl::Node::ImageComparison{spec})=>Some((line,spec)),_=>None},_=>None
    }).collect()
}
pub fn validate(src:&str)->Validation{
    let mut out=Validation{valid:true,visual_blocks:0,diagnostics:vec![]};
    if src.trim().is_empty()||src.len()>65536{out.diagnostics.push(Diagnostic{line:1,message:"Message must contain 1–65536 bytes of text".into()});}
    else{for part in parse(src){if let Part::Visual{source,line,closed,top_level,..}=part{out.visual_blocks+=1;if let Err(message)=compile_visual(&source,closed,top_level){out.diagnostics.push(Diagnostic{line,message});}}}}
    out.valid=out.diagnostics.is_empty();out
}
/// Collect exactly the static artifact image references the chat can render.
/// The source is the stored reply (after framing/validating raw JSX).
pub fn artifact_image_references(src:&str)->Result<Vec<String>,String>{
    use crate::dsl::Node;
    use std::collections::BTreeSet;
    fn walk(node:&Node,out:&mut BTreeSet<String>){
        use Node::*;
        let kids=match node{
            ArtifactImage{artifact_id,..}=>{out.insert(artifact_id.clone());return;},
            Document{children,..}|Column{children,..}|Row{children,..}|Grid{children,..}|
            Card{children,..}|Section{children,..}|Callout{children,..}|Popover{children,..}|
            Tooltip{children,..}|Box{children,..}|Form{children,..}|FieldFeedback{children,..}|
            Disclosure{children,..}|LocalScope{children,..}|Repeat{children,..}=>children,
            If{then,otherwise,..}=>{
                for child in then.iter().chain(otherwise){walk(child,out);}
                return;
            }
            Tabs{tabs,..}|Carousel{slides:tabs,..}=>{
                for child in tabs.iter().flat_map(|tab| &tab.children){walk(child,out);}
                return;
            }
            _=>return,
        };
        for child in kids{walk(child,out);}
    }
    let mut ids=BTreeSet::new();
    for part in parse(src){
        match part{
            Part::Markdown(markdown)=>{
                use pulldown_cmark::{Event,Options,Parser,Tag};
                for event in Parser::new_ext(&markdown,Options::ENABLE_TABLES|Options::ENABLE_MATH|Options::ENABLE_STRIKETHROUGH){
                    if let Event::Start(Tag::Image{dest_url,..})=event
                        && let Some(id)=dest_url.strip_prefix("artifact:"){
                        if !crate::dsl::valid_artifact_image_id(id){
                            return Err("Supply a canonical artifact UUID in the image reference".into());
                        }
                        ids.insert(id.to_owned());
                    }
                }
            }
            Part::Visual{source,closed,top_level,..}=>walk(&compile_visual(&source,closed,top_level)?,&mut ids),
            _=>{}
        }
    }
    if ids.len()>8{return Err("Reference at most 8 distinct artifact images per reply".into());}
    Ok(ids.into_iter().collect())
}
pub fn frame_jsx_flow(src: &str) -> Result<String, String> {
    frame_jsx_flow_with_budget(src).map(|(framed,_)|framed)
}

pub fn frame_jsx_flow_with_budget(src: &str) -> Result<(String,crate::dsl::VisualBudget), String> {
    use crate::{dsl, framing::JSX_FLOW_INFO};
    let src = src.trim();
    if src.is_empty() || src.len() > 32768 || !crate::ui_jsx::recognizes(src) {
        return Err("jsx expects 1–32768 bytes of raw Agent Chat JSX, without fences".into());
    }
    // A longer outer fence preserves Markdown literals containing their own fences.
    let width = src.split(|c| c != '`').map(str::len).max().unwrap_or(0) + 1;
    let fence = "`".repeat(width.max(3));
    let stored = format!("{fence}{JSX_FLOW_INFO}\n{src}\n{fence}");
    let parts = parse(&stored);
    let [Part::Visual { source, closed: true, top_level: true, .. }] = parts.as_slice() else {
        return Err("Could not frame one JSX document".into());
    };
    let (node,budget)=dsl::validated_node_with_budget(source)?;
    if !matches!(node, dsl::Node::Document { .. }) {
        return Err("jsx expects a Document root".into());
    }
    if stored.len() > 65536 {
        return Err("Framed JSX exceeds the message byte limit".into());
    }
    Ok((stored,budget))
}

/// Plain readable projection of the native flow, not a reconstruction of its
/// source or a capture of mutable widget state. Older messages keep their copy format.
pub fn jsx_flow_copy_text(stored: &str) -> Option<String> {
    use crate::dsl::{self, Node};
    let header = stored.lines().next()?;
    let marker = header.trim_start_matches('`');
    if marker != crate::framing::JSX_FLOW_INFO || header.len() - marker.len() < 3 {
        return None;
    }
    let parts = parse(stored);
    let [Part::Visual { source, closed: true, top_level: true, .. }] = parts.as_slice() else {
        return None;
    };
    let root = dsl::parse(source).ok()?;
    let Node::Document { state, children, .. } = root else { return None };
    fn push(out: &mut Vec<String>, text: String) {
        if !text.trim().is_empty() {
            out.push(text);
        }
    }
    fn markdown(text: &str) -> String {
        use pulldown_cmark::{Event, Options, Parser, TagEnd};
        let mut out = String::new();
        for event in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_MATH) {
            match event {
                Event::Text(s) | Event::Code(s) | Event::InlineMath(s) | Event::DisplayMath(s) => out.push_str(&s),
                Event::SoftBreak | Event::HardBreak | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::TableRow | TagEnd::CodeBlock) => out.push('\n'),
                Event::End(TagEnd::TableCell) => out.push('\t'),
                _ => {}
            }
        }
        out.trim().into()
    }
    fn visit(nodes: &[Node], vars: &dyn crate::environment::VarRead, out: &mut Vec<String>) {
        use crate::dsl::TextProp;
        let prop = |p: &TextProp| p.resolve(vars).unwrap_or_default();
        let val = |expr: &dsl::Expr| expr.eval(vars).ok().map(|v| v.display()).unwrap_or_default();
        for node in nodes {
            match node {
                Node::Text { text, .. } => push(out, dsl::interpolate(text, vars)),
                Node::ComputedText { value, .. } => push(out, val(value)),
                Node::Markdown { text } => push(out, markdown(&dsl::interpolate(text, vars))),
                Node::Typography { spec } => push(out, dsl::interpolate(&spec.text,vars)),
                Node::RichText { runs } => push(out,runs.iter().map(|r| r.text.as_str()).collect()),
                Node::Section { title, description, children } => {
                    push(out, prop(title)); push(out, prop(description)); visit(children, vars, out);
                }
                Node::Box { children, .. } | Node::Row { children, .. } | Node::Column { children, .. } | Node::Grid { children, .. } => visit(children, vars, out),
                Node::Card { title, children } | Node::Callout { title, children, .. } => {
                    push(out, prop(title)); visit(children, vars, out);
                }
                Node::Metrics { items } => {
                    for item in items.literal() {
                        push(out,format!("{}: {}{}",prop(&item.label),val(&item.value),item.unit));
                    }
                }
                Node::Bars { title, items } | Node::Donut { title, items } => {
                    push(out, prop(title));
                    for item in items.literal() {
                        push(out,format!("{}: {}",prop(&item.label),val(&item.value)));
                    }
                }
                Node::Table { columns, rows, .. } => {
                    push(out, columns.iter().map(prop).collect::<Vec<_>>().join("\t"));
                    for row in rows { push(out, row.iter().map(val).collect::<Vec<_>>().join("\t")); }
                }
                Node::Math { tex } => push(out, tex.clone()),
                Node::ArtifactImage { alt, caption, .. } => {
                    push(out,alt.clone());
                    if caption!=alt{push(out,caption.clone());}
                }
                _ => {}
            }
        }
    }
    let mut paragraphs=Vec::new();
    visit(&children,&state,&mut paragraphs);
    Some(paragraphs.join("\n\n"))
}

#[cfg(test)]mod tests{
use super::*;

#[test]
fn artifact_references_are_typed_and_static(){
    let id="f11de9f0-768c-41d9-9128-dfadb6691443";
    let body=format!("<Document><Column><ArtifactImage artifactId='{id}' alt='Fixture'/></Column></Document>");
    let stored=frame_jsx_flow(&body).unwrap();
    assert_eq!(artifact_image_references(&stored).unwrap(),[id]);
    let md=format!("![one](artifact:{id})\n\n![two](artifact:{id})");
    assert_eq!(artifact_image_references(&md).unwrap(),[id]);
    let no_images=format!("[a link](artifact:{id})\n\n    ![code](artifact:{id})");
    assert!(artifact_image_references(&no_images).unwrap().is_empty());
    assert!(artifact_image_references("![not canonical](artifact:../file.png)").is_err());
    assert!(frame_jsx_flow("<Document><ArtifactImage artifactId='../file.png'/></Document>").is_err());
}

#[test]
fn rich_ui_guide_examples_pass_message_admission() {
    // Test the user-copyable examples in the actual embedded Markdown, not separate replicas.
    let guide = include_str!("../../../skill_sections/rich_ui.md");
    let report = validate(guide);
    assert_eq!(report.visual_blocks, 7, "Expected the legacy interactive examples");
    let mut native = 0;
    for part in parse(guide) {
        let Part::Code(files) = part else { continue; };
        for file in files.iter().filter(|file| file.language == "json") {
            let Ok(payload) = serde_json::from_str::<serde_json::Value>(&file.source) else { continue; };
            let Some(source) = payload["jsx"].as_str() else { continue; };
            let framed = frame_jsx_flow(source).expect("Guide's raw JSX payload must pass tool admission");
            assert!(validate(&framed).valid);
            native += 1;
        }
    }
    assert_eq!(native, 1, "Expected one copyable native JSX tool payload");
    assert!(report.valid, "Guide example rejected: {:?}", report.diagnostics);
}

#[test]fn groups_and_names(){let p=parse("hello\n\n```rust file=\"src/a b.rs\"\nfn a() {}\n```\n\n```python file=tool.py\nprint(1)\n```\n\nDone");assert_eq!(p.len(),3);let Part::Code(f)=&p[1] else{panic!()};assert_eq!(f.len(),2);assert_eq!(f[0].name.as_deref(),Some("src/a b.rs"));assert_eq!(f[1].source,"print(1)\n");}
#[test]fn rejects_invalid_ui(){assert!(validate("```agent-ui\n{\"type\":\"text\",\"text\":\"ok\"}\n```").valid);let r=validate("Hi\n\n```agent-ui\n{\"type\":\"invalid\"}\n```");assert!(!r.valid);assert_eq!(r.diagnostics[0].line,3);assert!(!validate("```agent-ui\n{\"type\":\"text\",\"text\":\"ok\"}").valid);assert!(!validate("> ```agent-ui\n> {}\n> ```").valid);assert!(validate("```rust\nlet x = 1;\n```").valid);}
#[test]fn quoted_code_not_executed(){assert_eq!(validate("````text\n```agent-ui\n{}\n```\n````").visual_blocks,0);}
#[test]fn stable_visual_scope_after_code_group(){let src="```rust file=a.rs\nfn a() {}\n```\n\n```rust file=b.rs\nfn b() {}\n```\n\n```agent-ui\n{}\n```\n\n```agent-ui\n{}\n```";let ids:Vec<_>=parse(src).into_iter().filter_map(|p|match p{Part::Visual{legacy_block,..}=>Some(legacy_block),_=>None}).collect();assert_eq!(ids,vec![1,3]);}

}
