use ratex_types::{
    color::Color,
    display_item::{DisplayItem, DisplayList},
    path_command::PathCommand,
};
use std::io::{Read, Write};
fn floats(out: &mut Vec<u8>, values: &[f64]) {
    for &v in values {
        out.extend_from_slice(&(v as f32).to_le_bytes());
    }
}
fn number(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn color(out: &mut Vec<u8>, c: Color) {
    out.extend([c.r, c.g, c.b, c.a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
}
fn encode(list: DisplayList) -> Result<Vec<u8>, String> {
    if list.items.is_empty() || list.items.len() > 4096 {
        return Err("math item limit".into());
    }
    let mut out = b"RM01".to_vec();
    floats(&mut out, &[list.width, list.height, list.depth]);
    number(&mut out, list.items.len() as u32);
    let mut commands_total = 0;
    for item in list.items {
        match item {
            DisplayItem::GlyphPath {
                x,
                y,
                scale,
                font,
                char_code,
                color: c,
            } => {
                if font.is_empty() || font.len() > 64 {
                    return Err("font name".into());
                }
                out.push(0);
                floats(&mut out, &[x, y, scale]);
                number(&mut out, char_code);
                color(&mut out, c);
                out.push(font.len() as u8);
                out.extend(font.bytes());
            }
            DisplayItem::Line {
                x,
                y,
                width,
                thickness,
                color: c,
                dashed,
            } => {
                out.push(1);
                floats(&mut out, &[x, y, width, thickness]);
                color(&mut out, c);
                out.push(dashed as u8);
            }
            DisplayItem::Rect {
                x,
                y,
                width,
                height,
                color: c,
            } => {
                out.push(2);
                floats(&mut out, &[x, y, width, height]);
                color(&mut out, c);
            }
            DisplayItem::Path {
                x,
                y,
                commands,
                fill,
                color: c,
            } => {
                commands_total += commands.len();
                if commands_total > 16384 {
                    return Err("path limit".into());
                }
                out.push(3);
                floats(&mut out, &[x, y]);
                out.push(fill as u8);
                color(&mut out, c);
                number(&mut out, commands.len() as u32);
                for cmd in commands {
                    match cmd {
                        PathCommand::MoveTo { x, y } => {
                            out.push(0);
                            floats(&mut out, &[x, y]);
                        }
                        PathCommand::LineTo { x, y } => {
                            out.push(1);
                            floats(&mut out, &[x, y]);
                        }
                        PathCommand::QuadTo { x1, y1, x, y } => {
                            out.push(2);
                            floats(&mut out, &[x1, y1, x, y]);
                        }
                        PathCommand::CubicTo {
                            x1,
                            y1,
                            x2,
                            y2,
                            x,
                            y,
                        } => {
                            out.push(3);
                            floats(&mut out, &[x1, y1, x2, y2, x, y]);
                        }
                        PathCommand::Close => out.push(4),
                    }
                }
            }
        }
        if out.len() > 1024 * 1024 {
            return Err("wire limit".into());
        }
    }
    Ok(out)
}
pub fn typeset(src: &str) -> Result<Vec<u8>, String> {
    if src.is_empty() || src.len() > 16384 {
        return Err("math source limit".into());
    }
    let nodes = ratex_parser::parse(src).map_err(|e| format!("{e}"))?;
    let layout = ratex_layout::layout(&nodes, &ratex_layout::LayoutOptions::default());
    ratex_layout::validate_layout(&layout)?;
    encode(ratex_layout::to_display_list(&layout))
}
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        let lim = libc::rlimit {
            rlim_cur: 256 * 1024 * 1024,
            rlim_max: 256 * 1024 * 1024,
        };
        if unsafe { libc::setrlimit(libc::RLIMIT_AS, &lim) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    let mut tex = String::new();
    std::io::stdin().take(16385).read_to_string(&mut tex)?;
    let bytes = typeset(&tex).map_err(std::io::Error::other)?;
    std::io::stdout().write_all(&bytes)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formulas() {
        for s in [
            r"\frac{a}{b}",
            r"\int_0^\infty e^{-x^2}\,dx",
            r"\begin{pmatrix}1&2\\3&4\end{pmatrix}",
            r"\sqrt{x^2+y^2}",
            r"\boxed{D_t\leq\sum_i 2^{\rho_i(t)} w_i^{2c_i(t)}}",
            r"\begin{aligned}a(u+b)&=0,\\a(v+c)&=0\end{aligned}",
        ] {
            assert!(typeset(s).unwrap().starts_with(b"RM01"));
        }
        assert!(typeset(&"x".repeat(16385)).is_err());
    }

    #[test]
    fn literal_math_document_reaches_ratex_unchanged() {
        let tex=r"\begin{aligned}
\frac{1}{n}\sum_{i=1}^{n} x_i &< 5 \\
\mathrm{SE}(\bar{x}) &= \frac{s}{\sqrt{n}}
\end{aligned}";
        let source=format!("ui;\r\n<Document><Text>Before</Text><Math>\r\n{}\r\n</Math><Text>After</Text></Document>",tex.replace('\n',"\r\n"));
        let framed=crate::message_format::frame_jsx_flow_with_budget(&source).unwrap().0;
        let plain=crate::message_format::jsx_flow_copy_text(&framed).unwrap();
        assert!(plain.contains(tex),"{plain}");
        assert!(typeset(tex).unwrap().starts_with(b"RM01"));
    }

    #[test]
    fn independent_display_rows_center_but_explicit_alignment_keeps_equals_columns() {
        let glyphs=|tex:&str,ch:char|{
            let nodes=ratex_parser::parse(tex).unwrap();
            let layout=ratex_layout::layout(&nodes,&ratex_layout::LayoutOptions::default());
            ratex_layout::to_display_list(&layout).items.into_iter().filter_map(|item|match item {
                DisplayItem::GlyphPath{x,char_code,..} if char_code==u32::from(ch)=>Some(x),
                _=>None,
            }).collect::<Vec<_>>()
        };
        let centered=glyphs(r"aaaaaaaaaaaa \\ a",'a');
        assert_eq!(centered.len(),13);
        assert!((centered[12]-(centered[0]+centered[11])/2.).abs()<0.1);
        let aligned=glyphs(r"\begin{aligned}aaaa &= bbbb \\ a &= b\end{aligned}",'=');
        assert_eq!(aligned.len(),2);
        assert!((aligned[0]-aligned[1]).abs()<0.01);
    }
}
