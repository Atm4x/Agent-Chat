//! Agent Chat aligns independent display rows without a patched RaTeX guest.
//! Explicit alignment environments and nested groups remain authored TeX.
use super::wire::{DisplayItem, DisplayList};

pub(super) fn has_independent_rows(tex: &str) -> bool {
    // A conservative scan of TeX control tokens; only top-level hard line breaks
    // (not breaks in a matrix, aligned environment, group, or delimiter) qualify.
    let b=tex.as_bytes();let mut i=0;let mut groups=0usize;let mut environments=0usize;let mut delimiters=0usize;let mut found=false;
    while i<b.len(){
        match b[i] {
            b'%' => {while i<b.len()&&b[i]!=b'\n'{i+=1;}},
            b'{' => {groups+=1;i+=1;},
            b'}' => {let Some(g)=groups.checked_sub(1)else{return false};groups=g;i+=1;},
            b'\\' => {
                i+=1;if i==b.len(){return false;}
                if b[i].is_ascii_alphabetic(){let start=i;while i<b.len()&&b[i].is_ascii_alphabetic(){i+=1;}
                    match &b[start..i] {
                        b"begin"=>environments+=1,
                        b"end"=>{let Some(n)=environments.checked_sub(1)else{return false};environments=n;},
                        b"left"=>delimiters+=1,
                        b"right"=>{let Some(n)=delimiters.checked_sub(1)else{return false};delimiters=n;},
                        b"newline" if groups==0&&environments==0&&delimiters==0=>found=true,
                        b"def"|b"gdef"|b"newcommand"|b"renewcommand"|b"verb"|b"textstyle"=>return false,
                        _=>{}
                    }
                }else{if b[i]==b'\\'&&groups==0&&environments==0&&delimiters==0{found=true;}i+=1;}
            }
            _=>i+=1,
        }
    }
    found&&groups==0&&environments==0&&delimiters==0
}

/// Transfer only horizontal positions if gathered emits the same glyph/shape primitives.
/// Preserve exact original width, height, depth and all vertical offsets. Otherwise the
/// validated gathered list remains the single standard rendering, never an approximate merge.
pub(super) fn adopt_centered_x(raw:&mut DisplayList<'_>, centered:&DisplayList<'_>)->bool {
    if (raw.width-centered.width).abs()>0.0001||raw.items.len()!=centered.items.len(){return false;}
    let same=|a:&DisplayItem<'_>,b:&DisplayItem<'_>|match(a,b){
        (DisplayItem::Glyph{scale:as_,char_code:ac,color:ai,font:af,..},DisplayItem::Glyph{scale:bs,char_code:bc,color:bi,font:bf,..})=>as_==bs&&ac==bc&&ai==bi&&af==bf,
        (DisplayItem::Line{width:aw,thickness:at,color:ac,dashed:ad,..},DisplayItem::Line{width:bw,thickness:bt,color:bc,dashed:bd,..})=>aw==bw&&at==bt&&ac==bc&&ad==bd,
        (DisplayItem::Rect{width:aw,height:ah,color:ac,..},DisplayItem::Rect{width:bw,height:bh,color:bc,..})=>aw==bw&&ah==bh&&ac==bc,
        (DisplayItem::Path{fill:af,color:ac,commands:ap,..},DisplayItem::Path{fill:bf,color:bc,commands:bp,..})=>af==bf&&ac==bc&&ap==bp,
        _=>false,
    };
    if !raw.items.iter().zip(&centered.items).all(|(a,b)|same(a,b)){return false;}
    for (a,b) in raw.items.iter_mut().zip(&centered.items){match(a,b){
        (DisplayItem::Glyph{x:a,..},DisplayItem::Glyph{x:b,..})|
        (DisplayItem::Line{x:a,..},DisplayItem::Line{x:b,..})|
        (DisplayItem::Rect{x:a,..},DisplayItem::Rect{x:b,..})|
        (DisplayItem::Path{x:a,..},DisplayItem::Path{x:b,..})=>*a=*b,
        _=>unreachable!("checked primitive identity"),
    }}true
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn distinguishes_independent_rows_from_authored_alignment(){
        assert!(has_independent_rows(r"a+b\\c"));assert!(has_independent_rows(r"a\newline b"));
        assert!(!has_independent_rows(r"\begin{aligned}a&=b\\c&=d\end{aligned}"));
        assert!(!has_independent_rows(r"\frac{a\\b}{c}"));
        assert!(!has_independent_rows(r"\left(a\\b\right)"));
        assert!(!has_independent_rows(r"\textstyle a\\b"));
    }
}
