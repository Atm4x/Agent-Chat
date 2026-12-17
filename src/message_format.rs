use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde::Serialize;

#[derive(Clone, Debug)]
pub struct CodeFile {
    pub language: String,
    pub name: Option<String>,
    pub source: String,
}
#[derive(Clone, Debug)]
pub enum Part {
    Markdown(String),
    Code(Vec<CodeFile>),
    Visual { source: String, line: usize, closed: bool, top_level: bool, legacy_block: usize },
}
struct Fence { start: usize, info: String, source: String, depth: usize }
fn split_info(info: &str) -> (String, Option<String>) {
    let (language, rest) = info.trim().split_once(char::is_whitespace).unwrap_or((info.trim(), ""));
    let name = rest.trim().strip_prefix("file=").unwrap_or(rest.trim());
    let name = name.strip_prefix('"').and_then(|n| n.strip_suffix('"')).unwrap_or(name);
    let name = (!name.is_empty() && name.len()<=512 && !name.chars().any(char::is_control)).then(||name.to_owned());
    (language.to_owned(),name)
}
fn closed_fence(raw: &str) -> bool {
    let mut lines=raw.lines();
    let Some(open)=lines.next() else{return false};
    let open=open.trim_start();
    let Some(ch)=open.chars().next().filter(|c|matches!(c,'`'|'~')) else{return false};
    let n=open.chars().take_while(|c|*c==ch).count();
    lines.last().is_some_and(|last|{let last=last.trim();last.len()>=n&&last.chars().all(|c|c==ch)})
}
fn push_markdown(parts: &mut Vec<Part>, text: &str) {
    if !text.trim().is_empty(){parts.push(Part::Markdown(text.to_owned()));}
}
/// Shared framing for the renderer and admission checks. Only top-level fences are interactive.
pub fn parse(src: &str) -> Vec<Part> {
    let mut parts=Vec::new();let mut cursor=0;let mut fence=None::<Fence>;let mut depth=0usize;let mut legacy_cursor=0;let mut legacy_block=0;
    for (ev,range) in Parser::new_ext(src,Options::ENABLE_TABLES|Options::ENABLE_MATH|Options::ENABLE_STRIKETHROUGH).into_offset_iter(){
        match ev {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info)))=>{
                let (lang,_)=split_info(&info);
                if depth==0||lang=="agent-ui" {fence=Some(Fence{start:range.start,info:info.to_string(),source:String::new(),depth});}
                depth+=1;
            }
            Event::Start(_)=>depth+=1,
            Event::End(TagEnd::CodeBlock)=>{
                depth=depth.saturating_sub(1);
                if let Some(f)=fence.take(){
                    let end=range.end;if f.start<cursor||end>src.len(){continue;}
                    let (language,name)=split_info(&f.info);
                    let gap=&src[cursor..f.start];
                    if language=="agent-ui" {
                        push_markdown(&mut parts,gap);
                        let top_level=f.depth==0&&f.info.trim()=="agent-ui";
                        if top_level&&f.start>legacy_cursor {legacy_block+=1;}
                        parts.push(Part::Visual{source:f.source,line:src[..f.start].bytes().filter(|b|*b==b'\n').count()+1,closed:closed_fence(&src[f.start..end]),top_level,legacy_block});
                        if top_level{legacy_cursor=end;legacy_block+=1;}
                    }else if matches!(language.as_str(),"math"|"latex"|"tex"|"mermaid") {
                        continue;
                    }else{
                        let file=CodeFile{language,name,source:f.source};
                        if gap.trim().is_empty()&&let Some(Part::Code(files))=parts.last_mut(){files.push(file);}else{push_markdown(&mut parts,gap);parts.push(Part::Code(vec![file]));}
                    }
                    cursor=end;
                }
            }
            Event::End(_)=>depth=depth.saturating_sub(1),
            Event::Text(t) if fence.is_some()=>fence.as_mut().unwrap().source.push_str(&t),
            _=>{}
        }
    }
    if cursor<src.len(){push_markdown(&mut parts,&src[cursor..]);}parts
}
#[derive(Debug,Serialize)]
pub struct Diagnostic {pub line:usize,pub message:String}
#[derive(Debug,Serialize)]
pub struct Validation {pub valid:bool,pub visual_blocks:usize,pub diagnostics:Vec<Diagnostic>}
pub fn compile_visual(source:&str,closed:bool,top_level:bool)->Result<crate::dsl::Node,String>{
    if !top_level{return Err("agent-ui must be a top-level fence with no additional info".into());}
    if !closed{return Err("Missing closing agent-ui fence".into());}
    crate::dsl::parse(source)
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
#[cfg(test)]mod tests{
use super::*;

#[test]
fn rich_ui_guide_examples_pass_message_admission() {
    // Test the user-copyable examples in the actual embedded Markdown, not separate replicas.
    let guide = include_str!("../skill_sections/rich_ui.md");
    let report = validate(guide);
    assert_eq!(report.visual_blocks, 6, "Expected every guide example to be an interactive top-level fence");
    assert!(report.valid, "Guide example rejected: {:?}", report.diagnostics);
}

#[test]fn groups_and_names(){let p=parse("hello\n\n```rust file=\"src/a b.rs\"\nfn a() {}\n```\n\n```python file=tool.py\nprint(1)\n```\n\nDone");assert_eq!(p.len(),3);let Part::Code(f)=&p[1] else{panic!()};assert_eq!(f.len(),2);assert_eq!(f[0].name.as_deref(),Some("src/a b.rs"));assert_eq!(f[1].source,"print(1)\n");}
#[test]fn rejects_invalid_ui(){assert!(validate("```agent-ui\n{\"type\":\"text\",\"text\":\"ok\"}\n```").valid);let r=validate("Hi\n\n```agent-ui\n{\"type\":\"invalid\"}\n```");assert!(!r.valid);assert_eq!(r.diagnostics[0].line,3);assert!(!validate("```agent-ui\n{\"type\":\"text\",\"text\":\"ok\"}").valid);assert!(!validate("> ```agent-ui\n> {}\n> ```").valid);assert!(validate("```rust\nlet x = 1;\n```").valid);}
#[test]fn quoted_code_not_executed(){assert_eq!(validate("````text\n```agent-ui\n{}\n```\n````").visual_blocks,0);}
#[test]fn stable_visual_scope_after_code_group(){let src="```rust file=a.rs\nfn a() {}\n```\n\n```rust file=b.rs\nfn b() {}\n```\n\n```agent-ui\n{}\n```\n\n```agent-ui\n{}\n```";let ids:Vec<_>=parse(src).into_iter().filter_map(|p|match p{Part::Visual{legacy_block,..}=>Some(legacy_block),_=>None}).collect();assert_eq!(ids,vec![1,3]);}

}
