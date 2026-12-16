use crate::environment::VarRead;
use crate::{layout_model::*,presentation::{c,label,tone_color,INK,MUTED,ACCENT,BG},dsl::TextTone};
#[cfg(test)] use crate::dsl::Vars;
use rune::{El,Color,Align,TextStyle,col,row,text};
use crate::visual_style::{SURFACE,PANEL,EDGE,INFO_SOFT,SUCCESS_SOFT,WARNING_SOFT,DANGER_SOFT};
pub fn ink(s:&str)->Color{match s{"ink"=>c(INK),"muted"=>c(MUTED),"accent"=>c(ACCENT),"success"=>c("#83d6a5"),"danger"=>c("#f28a92"),"warning"=>c("#e4bf87"),"surface"=>c(SURFACE),"panel"=>c(PANEL),"edge"=>c(EDGE),"background"=>c(BG),"info_soft"=>c(INFO_SOFT),"success_soft"=>c(SUCCESS_SOFT),"warning_soft"=>c(WARNING_SOFT),"danger_soft"=>c(DANGER_SOFT),_=>rune::color::hex(s).unwrap_or_else(||c(INK))}}
fn curve(spec:&TransitionSpec)->rune::Curve{
    let easing=match spec.easing{Easing::Linear=>rune::Easing::LINEAR,Easing::EaseIn=>rune::Easing::EASE_IN,Easing::EaseOut=>rune::Easing::EASE_OUT,Easing::EaseInOut=>rune::Easing::EASE_IN_OUT};
    rune::Curve::tween(spec.duration_ms as f32/1000.,easing)
}
pub fn size(mut e:El,resolved:&ResolvedBox<'_>)->El{
    let s=resolved.style;
    e=if let Some(w)=resolved.width_px{e.w(w).shrink()}else{match s.width{Some(Width::Fit)=>e.w_fit().shrink(),_=>e.w_full()}};
    if let Some(w)=resolved.min_width{e=e.min_w(w);}if let Some(w)=resolved.max_width{e=e.max_w(w);}if let Some(h)=resolved.height{e=e.h(h);}
    e=e.opacity(resolved.opacity).offset(resolved.offset[0],resolved.offset[1]);
    if let Some(spec)=&s.transition{let anim=curve(spec);e=e.frame_motion(anim).opacity_motion(anim).offset_motion(anim);}
    e
}
pub fn container(resolved:&ResolvedBox<'_>,children:Vec<El>)->El{
    let s=resolved.style;
    let mut e=match s.direction{Axis::Row=>row(),Axis::Column=>col(),Axis::Grid=>{let e=col();if let Some(w)=resolved.min_column_width{e.auto_fit_columns(w)}else{e.equal_columns(resolved.columns.unwrap_or(2))}}};
    e=e.w_full().gap(resolved.gap).padding(resolved.padding).radius(resolved.radius);
    if resolved.height.is_some(){e=e.h_full();}
    e=match s.align{Alignment::Start=>e.items_start(),Alignment::Center=>e.items_center(),Alignment::End=>e.items_end(),Alignment::Stretch=>e.items_stretch()};
    e=match resolved.justify{Justify::Start=>e.justify_start(),Justify::Center=>e.justify_center(),Justify::End=>e.justify_end(),Justify::Between=>e.justify_between()};
    if let Some(bg)=&resolved.background{e=e.fill(ink(bg));}if let Some((color,width))=&resolved.border{e=e.border(*width,ink(color));}if s.wrap{e=e.flex_wrap();}if s.clip{e=e.clip_rounded(resolved.radius);}
    if let Some(spec)=&s.transition{e=e.frame_motion(curve(spec));if let Some(ms)=spec.paint_spring_ms{e=e.motion(rune::Spring::new(ms as f32/1000.,0.));}}
    e.children(children)
}
pub fn typography(s:&Typography,value:String)->Result<El,String>{
    if value.len()>16384{return Err("Expanded typography size limit".into());}
    let mut f=TextStyle::new(s.size,s.weight).lh(s.size*1.35);if s.mono{f=f.mono();}if s.italic{f=f.italic();}if s.tabular{f=f.features("'tnum' 1");}
    let e=text(&value).font(f).color(s.color.as_deref().map(ink).unwrap_or_else(||c(tone_color(s.tone,&value)))).selectable(true).align(match s.align{Alignment::Center=>Align::Center,Alignment::End=>Align::End,_=>Align::Start});
    Ok(if s.nowrap{e.nowrap()}else{e.wrap()})
}
pub fn segments(s:&SegmentBar,vars:&dyn VarRead)->Result<El,String>{
    let fractions=s.fractions(vars)?;let mut strip=row().w_full().h(s.height).gap(0.).clip_rounded(s.height/2.).fill(c(EDGE));
    for (segment,f) in s.segments.iter().zip(&fractions){if *f>0.{strip=strip.child(col().w(0.).grow(*f as f32).min_w(0.).h_full().fill(ink(&segment.color)));}}
    let mut root=col().w_full().gap(8.).child(strip);
    if s.legend{root=root.child(row().w_full().gap(12.).flex_wrap().children(s.segments.iter().zip(&fractions).map(|(seg,f)|row().w_fit().items_center().gap(5.).child(col().size(8.,8.).radius(4.).fill(ink(&seg.color))).child(label(format!("{} · {:.1}%",crate::dsl::interpolate(&seg.label,vars),f*100.),11.,500.,MUTED)))));}Ok(root)
}
#[derive(Clone,Copy)]
pub(crate) struct TableTrack { numeric:bool, weight:f32 }
impl TableTrack {
    pub(crate) fn new(numeric:bool,weight:Option<f32>)->Self {
        Self{numeric,weight:weight.unwrap_or(if numeric{1.}else{1.6})}
    }
    pub(crate) fn numeric(self)->bool { self.numeric }
    pub(crate) fn cell(self,value:String,header:bool,ink:&str,selectable:bool)->El {
        let mut style=TextStyle::new(13.,if header{600.}else{400.}).lh(18.);
        if self.numeric&&!header{style=style.features("'tnum' 1");}
        col().w(0.).grow(self.weight).min_w(0.).child(text(value).w_full().font(style).color(c(ink)).align(if self.numeric{Align::End}else{Align::Start}).wrap().selectable(selectable))
    }
}
pub(crate) fn table_line(header:bool,plain:bool,selected:bool)->El{
    let mut r=row().w_full().items_start().gap(12.).py(10.);
    if !plain{r=r.px(12.).fill(c(if header{PANEL}else if selected{crate::visual_style::SELECTED}else{SURFACE}));}
    if !header{r=r.border_sides([1.,0.,0.,0.],c(EDGE));}
    r
}
pub(crate) fn table_frame(plain:bool)->El{
    let root=col().w_full().gap(0.);
    if plain{root}else{root.radius(10.).border(1.,c(EDGE)).clip_rounded(10.)}
}
pub fn table(headers:Vec<String>,rows:Vec<Vec<crate::dsl::RuntimeValue>>,tones:&[Option<TextTone>],weights:&[f32],style:TableStyle)->El{
    let plain=matches!(style,TableStyle::Plain);
    let tracks=(0..headers.len()).map(|i|TableTrack::new(!rows.is_empty()&&rows.iter().all(|r|r[i].num().is_some()),weights.get(i).copied())).collect::<Vec<_>>();
    let mut result=table_frame(plain).child(table_line(true,plain,false).children(headers.into_iter().zip(&tracks).map(|(value,track)|track.cell(value,true,MUTED,true))));
    for r in rows{
        result=result.child(table_line(false,plain,false).children(r.into_iter().zip(&tracks).enumerate().map(|(i,(v,track))|{let value=v.display();let ink=tone_color(tones.get(i).copied().flatten(),&value);track.cell(value,false,ink,true)})));
    }
    result
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn proportional_layout_and_fit(){
        let style:BoxStyle=serde_json::from_str(r#"{"direction":"row","gap":10,"padding":10}"#).unwrap();
        let mut rt=rune::Runtime::new(style,|style:&BoxStyle,_|container(&style.resolve(&Vars::new()).unwrap(),vec![col().key("left").w(0.).grow(2.),col().key("right").w(0.).grow(1.)]),(330.,120.),rune::Env::new(true,1.));rt.frame(0.);
        let a=rt.presented("left").unwrap().0;let b=rt.presented("right").unwrap().0;assert!((a[2]-200.).abs()<1.);assert!((b[2]-100.).abs()<1.);
    }
    #[test]fn adaptive_grid_changes_tracks(){
        let style:BoxStyle=serde_json::from_str(r#"{"direction":"grid","min_column_width":120,"gap":10}"#).unwrap();
        let mut rt=rune::Runtime::new(style,|style:&BoxStyle,_|container(&style.resolve(&Vars::new()).unwrap(),vec![col().key("a").h(30.),col().key("b").h(30.),col().key("c").h(30.)]),(270.,160.),rune::Env::new(true,1.));rt.frame(0.);
        let a=rt.presented("a").unwrap().0;let b=rt.presented("b").unwrap().0;let c=rt.presented("c").unwrap().0;assert!((a[1]-b[1]).abs()<1.);assert!(b[0]>a[0]);assert!(c[1]>a[1]);
    }
}

pub fn icon(spec:&crate::layout_model::IconSpec)->El{
    use crate::layout_model::IconName::*;
    use rune_kit::glyphs::*;
    let glyph=match spec.name {Lock=>&LOCK,Check=>&CHECK,Close=>&CLOSE,CircleX=>&CIRCLE_X,ArrowRight=>&ARROW_RIGHT,ChevronDown=>&CHEVRON_DOWN,ChevronRight=>&CHEVRON_RIGHT,Clock=>&CLOCK,Search=>&SEARCH,Copy=>&COPY,Plus=>&PLUS,Minus=>&MINUS,Star=>&STAR,Eye=>&EYE,EyeOff=>&EYE_OFF};
    let e=rune::icon(glyph,spec.size).color(ink(&spec.color)).shrink();
    if let Some(label)=&spec.label{e.label(label).help(label)}else{e}
}

#[cfg(test)]
mod fluid_slider_tests {
    use super::*;
    #[test]
    fn fluid_slider_paint_matches_pointer_geometry_after_resize(){
        let mut rt=rune::Runtime::new(0.25f32,|value:&f32,_| {
            col().w_full().padding(10.).child(rune_kit::Slider::new("slider",*value).range(0.0..=1.0).fill().hide_label().on_change(|state:&mut f32,v,_|*state=v).build(&crate::presentation::kit()))
        },(420.,120.),rune::Env::new(true,1.));
        let rect=|rt:&rune::Runtime<f32>,key:&str|rt.elements().into_iter().find(|e|e.key.as_deref()==Some(key)).unwrap().rect;
        for width in [420.,210.,560.] {
            rt.set_viewport((width,120.),1.);rt.frame(0.016);rt.settle_all();rt.frame(0.016);
            let [x,y,w,h]=rect(&rt,"slider");let knob=rect(&rt,"knob");
            assert!((w-(width-20.)).abs()<2.,"track {w} != {}",width-20.);
            let center=knob[0]+knob[2]/2.;let expected=x+knob[2]/2.+rt.state*(w-knob[2]);
            assert!((center-expected).abs()<2.,"knob {center} != {expected}");
            let target=x+knob[2]/2.+0.75*(w-knob[2]);
            rt.pointer_down(target,y+h/2.);rt.pointer_up(target,y+h/2.);rt.frame(0.016);
            assert!((rt.state-0.75).abs()<0.015,"value {}",rt.state);
            rt.update(|value,_|*value=0.25);
        }
    }
}

#[cfg(test)]
#[test]
fn decorated_box_keeps_text_inside_surface(){
    use rune::{col,text};
    let style:BoxStyle=serde_json::from_str(r#"{"background":"panel","height":46,"border":{"color":"edge"}}"#).unwrap();
    let mut rt=rune::Runtime::new(style,|s:&BoxStyle,_|{
        let resolved=s.resolve(&Vars::new()).unwrap();
        size(col().key("surface").child(container(&resolved,vec![text("Content").key("content")])),&resolved)
    },(240.,100.),rune::Env::new(true,1.));rt.frame(0.);rt.settle_all();rt.frame(0.016);
    let a=rt.presented("surface").unwrap().0;let b=rt.presented("content").unwrap().0;
    assert!(b[0]>=a[0]+10.&&b[0]+b[2]<=a[0]+a[2]-10.&&b[1]>a[1]+4.&&b[1]+b[3]<=a[1]+a[3]-4.,"{a:?} {b:?}");
}
