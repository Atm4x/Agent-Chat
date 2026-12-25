use rune::{El, TextStyle, col, row, text};
use rune_kit::{Kit, Markdown, MarkdownStyle, PaletteSeed};
use crate::{CodeFile, Host};

pub fn c(hex: &str) -> rune::Color {
    rune::color::hex(hex).unwrap()
}
// Neutral graphite chrome. Hue is reserved for actual status and content.
pub const BG: &str = "#191919";
pub const SURFACE: &str = "#111111";
pub const PANEL: &str = "#232323";
pub const EDGE: &str = "#373737";
pub const INK: &str = "#ededed";
pub const MUTED: &str = "#bcbcbc";
pub const ACCENT: &str = "#d8d8d8";
pub fn kit() -> Kit {
    let mut k = Kit::from_palette(PaletteSeed {
        bg: c(BG),
        fg: c(INK),
        accent: c(ACCENT),
    });
    k.c.bg_contrast = c(ACCENT);
    k.c.text_contrast = c(BG);
    k.c.bg_button_neutral = c(PANEL);
    k.c.bg_icon_button_contrast = c(ACCENT);
    k.c.border_base = c(EDGE);
    k.c.border_muted = c(EDGE);
    k.c.layer_01 = c(SURFACE);
    k.c.layer_02 = c(PANEL);
    k.radius.sm = 7.;
    k.radius.md = 10.;
    k
}
pub fn label(s: impl Into<String>, size: f32, weight: f32, ink: &str) -> El {
    text(s.into())
        .font(TextStyle::new(size, weight).lh(size * 1.45))
        .color(c(ink))
        .wrap()
}
/// Message prose has deliberate breathing room, independent of application chrome.
/// Keep its vertical advance at 26 points, independent of chrome, headings and code.
pub const MESSAGE_PROSE_SIZE:f32=16.;
pub const MESSAGE_PROSE_LINE_HEIGHT:f32=26.;
pub fn message_prose_font(weight:f32)->TextStyle {
    TextStyle::new(MESSAGE_PROSE_SIZE,weight).family(rune::Family::Named("Segoe UI, sans-serif")).lh(MESSAGE_PROSE_LINE_HEIGHT)
}
pub fn message_prose(s:impl Into<String>,weight:f32,ink:&str)->El {
    text(s.into()).font(message_prose_font(weight)).color(c(ink)).wrap()
}
/// Render logical source lines with independent gutters; copy actions preserve the original bytes.
fn numbered_rows(source:&str,lang:&str)->El{
    use rune_kit::syntax::{self,Syntax,SyntaxTheme};
    let theme=SyntaxTheme::from_kit(&kit()).with(Syntax::Keyword,c("#a7b9f1")).with(Syntax::String,c("#90cfa8")).with(Syntax::Number,c("#e4bc85")).with(Syntax::Function,c("#89c6ee")).with(Syntax::Type,c("#88d0ca"));
    let highlights=syntax::Highlighter::builtin().highlight(Some(lang),source);
    let font=TextStyle::new(12.,400.).mono().lh(18.);
    let line_count=source.lines().count();let gutter=(line_count.max(1).to_string().len() as f32)*8.+14.;
    let mut result=col().w_full().gap(0.).py(7.).fill(c("#0d1218"));let mut offset=0;
    for (i,raw) in source.split_terminator('\n').enumerate(){
        let line=raw.strip_suffix('\r').unwrap_or(raw);let end=offset+line.len();
        let start=highlights.partition_point(|(range,_)|range.end<=offset);
        let spans=highlights[start..].iter().take_while(|(range,_)|range.start<end).filter_map(|(range,paint)|{let a=range.start.max(offset);let b=range.end.min(end);(a<b).then(||rune::Span::new(a-offset,b-offset).color(theme.paint(*paint)))}).collect();
        let body=rune::rich(if line.is_empty(){" "}else{line},spans).font(font).color(c(INK)).wrap_anywhere().wrap_greedy().selectable(true).grow(1.).min_w(0.);
        result=result.child(row().key(format!("code-line-{i}")).w_full().items_start().gap(9.).px(9.).child(text((i+1).to_string()).font(font).color(c(MUTED)).align(rune::Align::End).w(gutter).shrink()).child(body));offset+=raw.len()+1;
    }
    result
}
fn numbered_code(source:&str,lang:&str,scope:u64,index:usize,group:usize)->El{
    // For ordinary snippets the direct layout is faster on first show: the row count is small
    // and no gutter-width observation is needed. The compact path handles large bodies.
    const DIRECT_CODE_LINES:usize=64;
    if source.lines().take(DIRECT_CODE_LINES+1).count()<=DIRECT_CODE_LINES{return numbered_rows(source,lang);}
    use rune_kit::syntax::{Syntax,SyntaxTheme};
    // One retained text layout and one native gutter, rather than a materialized widget pair
    // for every logical line. by_line keeps wrapping/shaping reuse and native selection can span
    // the whole block (including lines past the old 1,000-row cap).
    let mut k=kit();
    k.c.layer_01=c("#0d1218");
    k.c.text_faint=c(MUTED);
    let theme=SyntaxTheme::from_kit(&k).with(Syntax::Keyword,c("#a7b9f1"))
        .with(Syntax::String,c("#90cfa8")).with(Syntax::Number,c("#e4bc85"))
        .with(Syntax::Function,c("#89c6ee")).with(Syntax::Type,c("#88d0ca"));
    let font=TextStyle::new(12.,400.).mono().lh(18.);
    let gutter=(source.lines().count().max(1).to_string().len() as f32)*8.+23.;
    rune_kit::CodeView::new(source).language(lang).syntax_theme(theme).style(font)
        .wrap_measure_key((scope,index,group))
        .plain().gutter_width(gutter).wrap_anywhere(true).by_line(true).padding(9.,7.)
        .build(&k).key("numbered-code").min_w(0.).fill(c("#0d1218"))
}
// The by-value Rune-kit style is large. Stage the fluent builders outside the
// recursive renderer and borrow one result per visual block (including quiz text).
#[inline(never)]
pub fn prepare_markdown_style(k: &Kit) -> MarkdownStyle {
    let typography = markdown_typography(k);
    let highlighted = markdown_colors(typography);
    markdown_spacing(highlighted)
}
#[inline(never)]
fn markdown_typography(k: &Kit) -> MarkdownStyle {
    MarkdownStyle::from_kit(k)
        .text(c(INK))
        .muted(c(MUTED))
        .link(c(ACCENT))
        .body_font(message_prose_font(400.))
        .table_font(TextStyle::new(14.,400.).lh(23.))
        .inline_code_font(12.6 / 15.,400.)
        .body_inline_code_scale(12.6 / MESSAGE_PROSE_SIZE)
        .heading_font(1, TextStyle::new(20., 650.).lh(27.))
        .heading_font(2, TextStyle::new(18., 650.).lh(24.))
        .heading_font(3, TextStyle::new(16., 600.).lh(23.))
}
#[inline(never)]
fn markdown_colors(style: MarkdownStyle) -> MarkdownStyle {
    use rune_kit::syntax::Syntax;
    style
        .code_block(c("#0d1218"), c(EDGE))
        .inline_code_bg(c(PANEL))
        .inline_code_text(c("#c4d9f1"))
        .syntax_highlight(true)
        .syntax(Syntax::Keyword, c("#a7b9f1"))
        .syntax(Syntax::String, c("#90cfa8"))
        .syntax(Syntax::Number, c("#e4bc85"))
        .syntax(Syntax::Function, c("#89c6ee"))
        .syntax(Syntax::Type, c("#88d0ca"))
}
#[inline(never)]
fn markdown_spacing(style: MarkdownStyle) -> MarkdownStyle {
    style.code_block_radius(8.).math_scale(1.35).paragraph_margin(0., 9.)
}
#[inline(never)]
fn markdown_links<H: Host>(src: &str) -> Markdown {
    Markdown::new(crate::navigation::link_prose(src))
        .on_link_tx(|s: &mut H, url, tx| s.navigate(url,tx))
        .code_link(c(ACCENT), crate::navigation::inline_target)
        .link_help(|url| match crate::navigation::target(url) { Some(crate::navigation::Target::Reveal(p))=>Some(format!("Reveal in file manager: {p}")),Some(crate::navigation::Target::Web(u))=>Some(u),Some(crate::navigation::Target::Relative(p))=>Some(format!("Reveal relative to current conversation: {p}")),Some(crate::navigation::Target::Artifact(_))=>Some("Preview stored chat artifact".into()),None=>Some("Unsupported destination".into()) })
}
#[inline(never)]
fn markdown_controls(markdown: Markdown) -> Markdown {
    markdown.selectable(true)
        .copy_source(true)
        .scroll_wide(true)
        .wrap_code(true)
        .tasks_read_only()
}
#[inline(never)]
pub fn render_markdown<H: Host>(src: &str, style: &MarkdownStyle) -> El {
    render_markdown_with_images::<H>(src, style, crate::inline_image::load)
}
#[inline(never)]
pub fn render_markdown_with_images<H: Host>(
    src: &str, style: &MarkdownStyle, resolve: impl Fn(&str) -> Option<rune::Image> + 'static,
) -> El {
    render_markdown_flow::<H>(src,style,resolve,false)
}

/// The same native formatter, with top-level block windowing in a timeline scrollport.
pub fn render_markdown_flow<H:Host>(
    src:&str, style:&MarkdownStyle, resolve:impl Fn(&str)->Option<rune::Image>+'static, windowed:bool,
)->El {
    use std::hash::{Hash,Hasher};
    let mut hash=std::collections::hash_map::DefaultHasher::new();
    src.hash(&mut hash);
    let scope=hash.finish();
    let markdown=markdown_controls(markdown_links::<H>(src)).images(resolve).virtual_blocks(windowed);
    let replacement=move |frame:&rune_kit::markdown::CodeFrame<'_>| {
            let code=frame.source.to_owned();
            let language=frame.language.unwrap_or("text").chars().take(40).collect::<String>();
            let lines=code.lines().count();
            let body=numbered_code(&code,&language,scope,frame.index,0);
            col().w_full().gap(0.).radius(10.).fill(c(SURFACE)).border(1.,c(EDGE))
                .child(row().w_full().items_center().justify_between().px(10.).py(5.)
                    .child(label(format!("{language} · {lines} lines"),11.,550.,MUTED))
                    .child(row().padding(6.).radius(6.).hover(c(PANEL)).role("button").label("Copy code").child(label("Copy",12.,550.,ACCENT)).on_press(move |s:&mut H,tx: &mut rune::Tx|s.copy(tx,&code))))
                .child(body)
        };
    markdown.replace_code_frame(replacement).code_frame_key("agent-chat-code-v22").render(style)
}
pub fn md<H: Host>(src: &str, k: &Kit) -> El {
    let style = prepare_markdown_style(k);
    render_markdown::<H>(src, &style)
}
pub fn code_fence(file:&CodeFile)->String {
    let n=file.source.split(|c|c!='`').map(str::len).max().unwrap_or(0).max(2)+1;
    let fence="`".repeat(n);
    let lang=file.language.chars().filter(|c|c.is_ascii_alphanumeric()||matches!(c,'_'|'+'|'-'|'#')).take(40).collect::<String>();
    format!("{fence}{lang}\n{}{sep}{fence}",file.source,sep=if file.source.ends_with('\n'){""}else{"\n"})
}
pub fn code_stack<H:Host>(files:&[CodeFile],message:i64,block:usize,s:&H,k:&Kit)->El{
    if files.len()==1&&files[0].name.is_none(){return md::<H>(&code_fence(&files[0]),k);}
    let mut stack=col().key(format!("file-stack-{block}")).w_full().gap(0.).radius(10.).fill(c(SURFACE)).border(1.,c(EDGE));
    if files.len()>1{stack=stack.child(row().w_full().px(12.).py(7.).justify_between().child(label(format!("{} files",files.len()),12.,600.,INK)).child(label("Expand to view code",11.,400.,MUTED)));}
    for (idx,file) in files.iter().enumerate(){
        let key=(message,block,idx);let open=s.code_open(key);let name=file.name.clone().unwrap_or_else(||format!("Snippet {}",idx+1));
        let mut header=row().key(format!("file-{idx}")).w_full().items_center().gap(6.).padding(6.);
        header=header.child(row().grow(1.).min_w(0.).items_center().gap(7.).padding(6.).radius(6.).hover(c(PANEL)).role("button").focusable(true).label(format!("{} {name}",if open{"Collapse"}else{"Expand"})).child(label(if open{"⌄"}else{"›"},16.,600.,MUTED)).child(col().grow(1.).min_w(0.).gap(2.).child(label(name,13.,550.,INK)).child(label(format!("{} · {} lines",if file.language.is_empty(){"text"}else{&file.language},file.source.lines().count()),10.5,400.,MUTED))).on_press(move|s:&mut H|s.toggle_code(key)));
        if let Some(path)=file.name.as_ref().and_then(|p|crate::navigation::code_target(p).or_else(||crate::navigation::relative_target(p))){header=header.child(row().padding(6.).radius(6.).hover(c(PANEL)).help("Reveal in file manager").role("button").child(label("Reveal",12.,550.,ACCENT)).on_press(move|s:&mut H,tx: &mut rune::Tx|s.navigate(&path,tx)));}
        let source=file.source.clone();header=header.child(row().padding(8.).radius(6.).hover(c(PANEL)).role("button").focusable(true).help("Copy complete file").child(label("Copy",12.,550.,ACCENT)).on_press(move|s:&mut H,tx: &mut rune::Tx|s.copy(tx,&source)));
        if idx>0||files.len()>1{stack=stack.child(col().w_full().h(1.).fill(c(EDGE)));}
        stack=stack.child(header);if open{stack=stack.child(col().w_full().px(6.).pb(6.).child(numbered_code(&file.source,&file.language,message as u64,idx,block)));}
    }stack
}
