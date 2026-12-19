use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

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
pub(crate) const JSX_FLOW_INFO: &str = "agent-ui jsx-flow-v1";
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
                        let top_level=f.depth==0&&matches!(f.info.trim(),"agent-ui"|JSX_FLOW_INFO);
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
/// Parsed message components, parameterized by the host's visual compiler.
/// Visual framing is validated before invoking it, for both admission and display.
pub enum CompiledPart<V> {
    Markdown(String),
    Code(Vec<CodeFile>),
    Visual {
        result: Result<V, String>,
        source: String,
        legacy_block: usize,
    },
}

pub fn compile_visual<V>(
    source: &str,
    closed: bool,
    top_level: bool,
    compiler: impl FnOnce(&str) -> Result<V, String>,
) -> Result<V, String> {
    if !top_level {
        return Err("agent-ui must be a top-level fence with no additional info".into());
    }
    if !closed {
        return Err("Missing closing agent-ui fence".into());
    }
    compiler(source)
}

pub fn compile<V>(
    source: &str,
    compiler: impl Fn(&str) -> Result<V, String>,
) -> Vec<CompiledPart<V>> {
    parse(source)
        .into_iter()
        .map(|part| match part {
            Part::Markdown(text) => CompiledPart::Markdown(text),
            Part::Code(files) => CompiledPart::Code(files),
            Part::Visual { source, closed, top_level, legacy_block, .. } => {
                let result = compile_visual(&source, closed, top_level, &compiler);
                CompiledPart::Visual { result, source, legacy_block }
            }
        })
        .collect()
}
