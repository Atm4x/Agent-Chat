use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
#[derive(Debug,PartialEq,Eq)]
pub enum Target { Web(String), Reveal(String), Relative(String), Artifact(String) }
fn local_absolute(s:&str)->bool{
    if s.len()>4096 || s.chars().any(|c|c.is_control()) || s.starts_with("//") || s.starts_with("\\\\") {return false;}
    let b=s.as_bytes();
    let windows=b.len()>=3 && b[0].is_ascii_alphabetic() && b[1]==b':' && matches!(b[2],b'/'|b'\\');
    if windows {return !s[2..].contains(':') && !s[2..].contains(['<','>','|','?','*','"']);}
    s.starts_with('/') && !s.starts_with("/\\") && !s.contains('\\')
}
fn encode(s:&str)->String{let mut out=String::new();for b in s.bytes(){if b.is_ascii_alphanumeric()||matches!(b,b'/'|b':'|b'-'|b'_'|b'.'){out.push(b as char)}else{use std::fmt::Write;let _=write!(out,"%{b:02X}");}}out}
fn decode(s:&str)->Option<String>{let mut out=Vec::new();let mut b=s.as_bytes().iter().copied();while let Some(x)=b.next(){if x==b'%'{let hi=(b.next()? as char).to_digit(16)?;let lo=(b.next()? as char).to_digit(16)?;out.push((hi*16+lo)as u8);}else{out.push(x)}}String::from_utf8(out).ok()}
pub fn code_target(s:&str)->Option<String>{local_absolute(s).then(||format!("agent-path:{}",encode(s)))}
/// A portable relative path, not a command, URL, drive-relative or network path.
pub fn relative_path(s:&str)->Option<String>{
    if s.is_empty() || s.len()>4096 || s.chars().any(char::is_control) || s.contains([':', '<','>','|','?','*','"']) {return None;}
    let normalized=s.replace('\\',"/");
    let p=normalized.strip_prefix("./").unwrap_or(&normalized);
    if p.split('/').any(|part| {
        let stem=part.split('.').next().unwrap_or_default().to_ascii_uppercase();
        part.is_empty()||part=="."||part==".."||part.ends_with(['.',' '])||matches!(stem.as_str(),"CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$")||((stem.starts_with("COM")||stem.starts_with("LPT"))&&stem.len()==4&&stem.as_bytes()[3].is_ascii_digit())
    }) {return None;}
    Some(p.to_owned())
}
pub fn relative_target(s:&str)->Option<String>{relative_path(s).map(|p|format!("agent-relative:{}",encode(&p)))}
/// Inline code can be code, not just paths. Require a path-like shape before linking.
pub fn inline_target(s:&str)->Option<String>{
    code_target(s).or_else(||{
        let path=relative_path(s)?;
        let leaf=path.rsplit('/').next()?;
        if (path.contains('/') && !s.contains(['(',')','{','}','=']) && path.split('/').all(|part|part.trim()==part) && (s.starts_with("./")||leaf.contains('.'))) || leaf.rsplit_once('.').is_some_and(|(stem,ext)|!stem.is_empty()&&matches!(ext.to_ascii_lowercase().as_str(),"rs"|"py"|"md"|"txt"|"toml"|"json"|"yaml"|"yml"|"cs"|"cpp"|"h"|"c"|"hpp"|"js"|"ts"|"tsx"|"jsx"|"go"|"java"|"html"|"css"|"png"|"jpg"|"jpeg"|"webp"|"svg"|"zip"|"log"|"lock"|"sql"|"xml"|"ps1"|"sh"|"sln"|"csproj")) {relative_target(&path)}else{None}
    })
}
fn artifact_id(s:&str)->bool {
    crate::dsl::valid_artifact_image_id(s) ||
        ["reply-document:","message-image:"].iter().any(|prefix|
            s.strip_prefix(*prefix).is_some_and(|id| id.parse::<i64>().ok().is_some_and(|n| n>0 && n.to_string()==id)))
}
pub fn target(s:&str)->Option<Target>{
    if s.len()>8192||s.chars().any(char::is_control){return None;}
    if let Some(id)=s.strip_prefix("artifact:").or_else(||s.strip_prefix("agent-chat-artifact://")) {return artifact_id(id).then(||Target::Artifact(id.to_owned()));}
    if s.starts_with("https://")||s.starts_with("http://"){return Some(Target::Web(s.to_owned()));}
    if let Some(p)=s.strip_prefix("agent-relative:"){return relative_path(&decode(p)?).map(Target::Relative);}
    let path=if let Some(p)=s.strip_prefix("agent-path:"){decode(p)?}else if let Some(p)=s.strip_prefix("file:///"){
        let p=decode(p)?;if p.as_bytes().get(1)==Some(&b':'){p}else{format!("/{p}")}
    }else if s.contains('%') {
        // Markdown destinations can carry ordinary percent escapes. A generated
        // agent-path: destination above is decoded exactly once, preserving
        // literal percent characters in real filenames.
        decode(s).filter(|p|local_absolute(p)).unwrap_or_else(||s.to_owned())
    }else{s.to_owned()};
    if local_absolute(&path){return Some(Target::Reveal(path));}
    // Explicit Markdown destinations may be relative, unlike file:// or another URI scheme.
    if s.starts_with("agent-path:")||s.starts_with("file:")||s.starts_with('#'){return None;}
    let decoded=decode(s)?;
    relative_path(&decoded).map(Target::Relative)
}
pub fn link_prose(src:&str)->String{
    let mut edits=Vec::new();let mut blocked=0usize;
    for (ev,range) in Parser::new_ext(src,Options::ENABLE_TABLES|Options::ENABLE_MATH|Options::ENABLE_STRIKETHROUGH).into_offset_iter(){
        match ev{
            Event::Start(Tag::CodeBlock(_)|Tag::Link{..}|Tag::Image{..})=>blocked+=1,
            Event::End(TagEnd::CodeBlock|TagEnd::Link|TagEnd::Image)=>blocked=blocked.saturating_sub(1),
            Event::Text(_) if blocked==0=>{
                let raw=&src[range.clone()];let mut pos=0;
                for token in raw.split_inclusive(char::is_whitespace){
                    let t=token.trim();let inner=t.trim_start_matches(['(','[','"','\'']).trim_end_matches([',',';',')',']','"','\'','.']);
                    if inner.len()>3 && let Some(dest)=code_target(inner).or_else(||if inner.contains(['/','\\'])&&inner.rsplit(['/','\\']).next().is_some_and(|p|p.contains('.')){inline_target(inner)}else{None}){
                        let offset=t.find(inner).unwrap();let start=range.start+pos+offset;let end=start+inner.len();
                        let label=inner.replace('\\',"\\\\").replace('[',"\\[").replace(']',"\\]").replace('*',"\\*").replace('_',"\\_").replace('`',"\\`");
                        edits.push((start,end,format!("[{label}](<{dest}>)")));
                    }
                    pos+=token.len();
                }
            },_=>{}
        }
    }
    if edits.is_empty(){return src.to_owned();}let mut out=src.to_owned();for (a,b,replacement) in edits.into_iter().rev(){out.replace_range(a..b,&replacement);}out
}
#[cfg(test)]mod tests{use super::*;
#[test]fn safe_targets(){assert_eq!(target("C:/Work/a%20b.rs"),Some(Target::Reveal("C:/Work/a b.rs".into())));assert_eq!(target(&code_target("C:/Work/a%20b.rs").unwrap()),Some(Target::Reveal("C:/Work/a%20b.rs".into())));assert_eq!(target("file:///C:/Work/a%20b.rs"),Some(Target::Reveal("C:/Work/a b.rs".into())));assert_eq!(target(&code_target(r"D:\Work\файл.rs").unwrap()),Some(Target::Reveal(r"D:\Work\файл.rs".into())));for s in ["javascript:alert(1)","file://host/a","agent-path:%00","agent-path:%2F%2Fhost%2Fx",r"\\?\C:\foo",r"C:\foo:stream","../x","agent-relative:%2e%2e/x","C:foo","agent-relative:src/NUL"]{assert!(target(s).is_none(),"{s}");}}
#[test]fn relative_targets(){assert_eq!(target("src/main.rs"),Some(Target::Relative("src/main.rs".into())));assert_eq!(target(&inline_target(r"src\a b.rs").unwrap()),Some(Target::Relative("src/a b.rs".into())));assert_eq!(target("a%20b.rs"),Some(Target::Relative("a b.rs".into())));assert!(inline_target("f32.sqrt").is_none());assert!(inline_target("foo()").is_none());assert!(inline_target("a / b").is_none());assert!(inline_target("a/b").is_none());assert!(target("#heading").is_none());assert!(target("%2e%2e/secret").is_none());}
#[test]fn scoped_artifact_destinations() {
    let id="11111111-2222-3333-4444-555555555555";
    for uri in [format!("artifact:{id}"),format!("agent-chat-artifact://{id}"),"artifact:reply-document:12".into(),"agent-chat-artifact://message-image:88".into()] {
        assert!(matches!(target(&uri),Some(Target::Artifact(_))),"{uri}");
    }
    for uri in ["artifact:../other","agent-chat-artifact://host/x","artifact:message-image:-1","artifact:reply-document:01","artifact:C:/file"]{assert!(target(uri).is_none(),"{uri}");}
}
#[test]fn prose_only(){let s=link_prose("See D:\\Project\\main.rs and /tmp/log.txt. `D:\\raw.rs`\n\n```rust\nlet p=\"/tmp/no\";\n```\n\n[x](https://example.com)");assert!(s.contains("agent-path:D:%5CProject%5Cmain.rs"),"{s}");assert!(s.contains("agent-path:/tmp/log.txt"));assert!(s.contains("`D:\\raw.rs`"));assert!(s.contains("let p=\"/tmp/no\""));assert!(s.contains("[x](https://example.com)"));}
}
