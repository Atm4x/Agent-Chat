//! A conservative, read-only text projection of retained process bytes.
//! The transport/storage contract remains byte-based. UTF-16 without a BOM
//! is intrinsically ambiguous: require repeated ASCII code units in a
//! consistent byte order; do not guess arbitrary binary or legacy codepages.
use std::ops::Range;

pub(crate) const LOOKAHEAD:usize=64;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Mode{Utf8,Le,Be}
#[derive(Debug,PartialEq,Eq)]
pub(crate) struct Projection{pub(crate) text:String,pub(crate) end:usize,pub(crate) transcoded:bool}

fn acceptable(c:char)->bool{!c.is_control()||matches!(c,'\t'|'\r'|'\n'|'\x08'|'\x07'|'\x0b'|'\x0c'|'\x1b')}
pub(crate) fn utf8_text(bytes:&[u8])->Option<&str>{std::str::from_utf8(bytes).ok().filter(|s|s.chars().all(acceptable))}
fn unit(b:&[u8],mode:Mode)->Option<u16>{let a=[*b.first()?,*b.get(1)?];Some(if mode==Mode::Le{u16::from_le_bytes(a)}else{u16::from_be_bytes(a)})}
fn wide(b:&[u8],m:Mode)->Option<(char,usize)>{
    let a=unit(b,m)?;
    if (0xd800..=0xdbff).contains(&a){let z=unit(b.get(2..)?,m)?;if !(0xdc00..=0xdfff).contains(&z){return None;}return char::from_u32(0x10000+(((a-0xd800) as u32)<<10)+(z-0xdc00) as u32).map(|c|(c,4));}
    char::from_u32(a as u32).map(|c|(c,2))
}
fn narrow(b:&[u8])->Option<(char,usize)>{
    let n=match *b.first()?{0..=0x7f=>1,0xc2..=0xdf=>2,0xe0..=0xef=>3,0xf0..=0xf4=>4,_=>return None};
    let ch=std::str::from_utf8(b.get(..n)?).ok()?.chars().next()?;Some((ch,n))
}
fn bom(b:&[u8])->Option<(Mode,usize)>{if b.starts_with(&[0xff,0xfe]){Some((Mode::Le,2))}else if b.starts_with(&[0xfe,0xff]){Some((Mode::Be,2))}else if b.starts_with(&[0xef,0xbb,0xbf]){Some((Mode::Utf8,3))}else{None}}
fn wide_probe(b:&[u8])->Option<Mode>{
    let evidence=|m|{let mut p=0;let mut zeros=0;let mut count=0;while p<b.len().min(LOOKAHEAD)&&count<16{let Some((c,n))=wide(&b[p..],m)else{break};if !acceptable(c)||c=='\0'{break;}if c.is_ascii()&&n==2{zeros+=1;}count+=1;p+=n;}if count>=4&&zeros>=3&&zeros*4>=count{zeros}else{0}};
    let le=evidence(Mode::Le);let be=evidence(Mode::Be);if le>be{Some(Mode::Le)}else if be>le{Some(Mode::Be)}else{None}
}
fn narrow_line_start(b:&[u8])->bool{
    // At a decoded line boundary in a wide stream, a convincing narrow
    // sequence can begin (e.g. a native launcher followed by a UTF-8 child).
    // Do not switch on a few plausible bytes or on a wide-text marker.
    if wide_probe(b).is_some(){return false;}
    let mut pos=0;let mut count=0;let mut ascii=0;
    while pos<b.len().min(LOOKAHEAD)&&count<16{let Some((c,n))=narrow(&b[pos..])else{break};if c=='\0'||!acceptable(c){break;}if c.is_ascii(){ascii+=1;}pos+=n;count+=1;}
    count>=8&&ascii>=4
}

/// Decode the requested byte window using its contiguous prefix as context.
/// A cursor in the middle of a character is not silently repaired. The end
/// may retreat to a complete character boundary; callers keep the raw bytes
/// independently and must not advance past an unrepresented byte by guess.
pub(crate) fn project(bytes:&[u8],range:Range<usize>)->Option<Projection>{
    if range.start>range.end||range.end>bytes.len(){return None;}
    if let Some(s)=utf8_text(&bytes[..range.end]){if !s.starts_with('\u{feff}'){
        return Some(Projection{text:s.get(range.clone())?.to_owned(),end:range.end,transcoded:false});
    }}
    let mut mode=Mode::Utf8;let mut p=0;let mut out=String::new();let mut transcoded=false;let mut boundary=true;
    while p<range.end{
        let b=&bytes[p..];
        if let Some((m,n))=bom(b){if p+n>range.end{break;}if p<range.start&&p+n>range.start{return None;}mode=m;p+=n;boundary=false;transcoded=true;continue;}
        if mode==Mode::Utf8&&(b.first()==Some(&0)||b.get(1)==Some(&0)||narrow(b).is_none()||narrow(b).is_some_and(|(c,_)|!acceptable(c))){
            // A narrow newline directly before a BOM-less BE run is not
            // the first byte of a fictitious shifted LE code unit.
            let before_be=p>0&&matches!(b.first(),Some(b'\n'|b'\r'))&&b.get(1)==Some(&0)&&wide_probe(&b[1..])==Some(Mode::Be);
            if !before_be{if let Some(m)=wide_probe(b){mode=m;transcoded=true;}}
        }
        if mode!=Mode::Utf8&&boundary&&narrow_line_start(b){mode=Mode::Utf8;}
        let decoded=if mode==Mode::Utf8{narrow(b)}else{wide(b,mode)};
        let Some((c,n))=decoded else{return None};
        if c=='\0'||!acceptable(c){return None;}
        if p<range.start&&p+n>range.start{return None;}
        if p+n>range.end{break;}
        if p>=range.start{out.push(c);}
        if mode!=Mode::Utf8{transcoded=true;}
        boundary=matches!(c,'\r'|'\n');p+=n;
    }
    if p<range.start{return None;}
    Some(Projection{text:out,end:p,transcoded})
}

#[cfg(test)]
pub(crate) fn test_mixed_capture()->(Vec<u8>,String){
    if let Some(p)=std::env::var_os("AGENT_CHAT_MIXED_OUTPUT_FIXTURE"){
        let b=std::fs::read(p).unwrap();assert_eq!(b.len(),947);
        let expected=String::from_utf16(&b[..274].chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect::<Vec<_>>()).unwrap()+std::str::from_utf8(&b[274..]).unwrap();
        return (b,expected);
    }
    let a="wsl: Пример предупреждения от запускающего процесса.\r\n";let b="error: Cargo edition2024 unsupported\n";
    let mut raw:Vec<u8>=a.encode_utf16().flat_map(u16::to_le_bytes).collect();raw.extend(b.as_bytes());(raw,format!("{a}{b}"))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn wide_bytes(s:&str,be:bool)->Vec<u8>{s.encode_utf16().flat_map(|u|if be{u.to_be_bytes()}else{u.to_le_bytes()}).collect()}
    #[test]fn mixed_and_boundaries(){
        let a="wsl: Кириллица 😀\r\r\n";let b="error: Cargo edition2024\n";let mut raw=wide_bytes(a,false);raw.extend(b.as_bytes());let p=project(&raw,0..raw.len()).unwrap();assert_eq!(p.text,format!("{a}{b}"));assert!(p.transcoded);
        for limit in 4..=19{let mut p=0;let mut text=String::new();while p<raw.len(){let end=(p+limit).min(raw.len());let x=project(&raw,p..end).unwrap();assert!(x.end>p);text.push_str(&x.text);p=x.end;}assert_eq!(text,format!("{a}{b}"),"limit {limit}");}
    }
    #[test]fn bom_big_endian_and_binary(){for be in [true,false]{let mut raw=if be{vec![0xfe,0xff]}else{vec![0xff,0xfe]};raw.extend(wide_bytes("界面 😀\n",be));assert_eq!(project(&raw,0..raw.len()).unwrap().text,"界面 😀\n");}
        assert!(project(&[0xff,0x55,0,1,2],0..5).is_none());assert!(project(&[0,1,0,2,0,3,0,4],0..8).is_none());assert!(project(b"a\0b",0..3).is_none());assert!(project(&[0xe2,0x82],0..2).is_none());assert!(utf8_text(&[1,2,3]).is_none());assert_eq!(utf8_text(b"\x1b[31mred\x1b[0m\n"),Some("\x1b[31mred\x1b[0m\n"));
        let mut raw=b"utf8 first\n".to_vec();raw.extend(wide_bytes("next wide line\n",true));assert_eq!(project(&raw,0..raw.len()).unwrap().text,"utf8 first\nnext wide line\n");
    }
    #[test]fn pages_keep_bom_state_and_do_not_split_surrogate_pairs(){
        for be in [true,false]{let expected="界面😀".repeat(5000);let mut raw=if be{vec![0xfe,0xff]}else{vec![0xff,0xfe]};raw.extend(wide_bytes(&expected,be));let mut off=0;let mut rebuilt=String::new();while off<raw.len(){let p=project(&raw,off..(off+8191).min(raw.len())).unwrap();assert!(p.end>off);rebuilt.push_str(&p.text);off=p.end;}assert_eq!(rebuilt,expected);assert!(project(&raw,3..40).is_none());}
        assert!(project(&[0xff,0xfe,0x00,0xd8],0..4).is_none());
    }
    #[test]fn optional_actual_1887_fixture(){let Some(p)=std::env::var_os("AGENT_CHAT_MIXED_OUTPUT_FIXTURE")else{return};let b=std::fs::read(p).unwrap();assert_eq!(b.len(),947);let expected=String::from_utf16(&b[..274].chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect::<Vec<_>>()).unwrap()+std::str::from_utf8(&b[274..]).unwrap();let decoded=project(&b,0..b.len()).unwrap();assert_eq!(decoded.text,expected);assert_eq!(decoded.end,b.len());}
}
