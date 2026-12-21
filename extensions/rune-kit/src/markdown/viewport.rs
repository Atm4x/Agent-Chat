//! Read-only Markdown virtualization: one parse, stable absolute block IDs, and one
//! shared ancestor scrollport. Only a small row of blocks is built at each boundary.
use super::*;
use render::BlockCursor;

const BLOCKS_PER_ROW: usize = 4;
#[derive(Clone, Copy)]
struct Cursor {
    visual: BlockCursor,
    source: usize,
    diff: usize,
    task: usize,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build(
    cfg:Markdown, style:MarkdownStyle, src:String, blocks:Rc<Vec<Block>>,
    sources:Rc<Vec<Source>>, tasks:Rc<Vec<Option<(TaskState,usize)>>>,
    starts:Rc<Vec<usize>>, maps:Rc<Vec<BlockMap>>, meta:Rc<Vec<Rc<memo::PreBlock>>>,
    root_dir:Option<rune::Direction>, code_frame:Option<CodeWire>,
)->El {
    let count=blocks.len();
    let mut cursor=Cursor {visual:BlockCursor {prev_mb:0.,after_heading:false,last_dir:cfg.tentative},
        source:0,diff:0,task:0};
    let mut cursors=Vec::with_capacity(count.div_ceil(BLOCKS_PER_ROW));
    let mut heights=Vec::with_capacity(cursors.capacity());
    let mut estimated=0.;
    let wrap_columns=(style.text_width.unwrap_or(520.)/7.).max(20.) as usize;
    for (i,(block,info)) in blocks.iter().zip(meta.iter()).enumerate() {
        if i%BLOCKS_PER_ROW==0 {cursors.push(cursor);}
        let from=starts.get(i).copied().unwrap_or(src.len());
        let to=starts.get(i+1).copied().unwrap_or(src.len());
        let snippet=src.get(from..to).unwrap_or_default().trim_end();
        let visual_lines=snippet.lines().map(|line|line.chars().count().max(1).div_ceil(wrap_columns)).sum::<usize>();
        estimated+=(visual_lines.max(1)*20) as f32 + 8. +
            if matches!(block,Block::Code(_)){28.}else{0.};
        if i%BLOCKS_PER_ROW==BLOCKS_PER_ROW-1 || i+1==count {
            heights.push(estimated);
            estimated=0.;
        }
        cursor.visual.prev_mb=render::collapsed_bottom(block,&style,i,false);
        cursor.visual.after_heading=matches!(block,Block::Heading(..));
        cursor.visual.last_dir=info.dir.or(cursor.visual.last_dir);
        cursor.source+=info.src_n as usize;
        cursor.diff+=info.diff_n as usize;
        cursor.task+=info.task_n as usize;
    }
    let selectable=cfg.selectable;
    let copy_source=cfg.copy_source;
    // The full source remains the copy authority. The native virtual selection machinery
    // can materialize offscreen selection endpoints on demand; steady scroll never does.
    let src:Rc<str>=Rc::from(src);
    let render_src=src.clone();
    let names:Vec<_>=(0..count).map(|i|format!("v{}/b{i}",i/BLOCKS_PER_ROW)).collect();
    let version=rune::memo::digest(&(src.as_ref(),&style,&cfg.code_frame_key,&cfg.code_wrap_key));
    let root=col().key("markdown-viewport").w_full().growth(rune::GrowthSpec::default())
        .virtual_rows_erased(cursors.len(), 112.,
            |_,i| std::borrow::Cow::Owned(format!("v{i}")),
            move |_,i| {
                let Some(at)=cursors.get(i).copied() else {return col()};
                let range=i*BLOCKS_PER_ROW..((i+1)*BLOCKS_PER_ROW).min(count);
                let r=Renderer{cfg:&cfg,src:&render_src,s:&style,sources:sources.clone(),
                    next_source:Cell::new(at.source),next_diff:Cell::new(at.diff),
                    tasks:tasks.clone(),next_task:Cell::new(at.task),current_block_key:RefCell::new("b0".into()),
                    code_frame:code_frame.clone(),trailing_last_line:RefCell::new(None),flow:Cell::default()};
                memo::with_renderer(&r,||r.render_viewport_range(&blocks,&meta,&maps,range,at.visual))
            })
        .virtual_row_estimates_erased(move |_,i| heights.get(i).copied())
        .virtual_rows_version(version).virtual_overscan(0.55,0.)
        .virtual_selection_skip_eager(true)
        .selection_group(selectable);
    let root=bidi::directed(root,root_dir);
    if selectable&&copy_source {
        root.selection_copy(move |sel|source_copy(&src,&starts,&names,false,sel))
    } else {root}
}
