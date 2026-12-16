use crate::{
    attachments::{ImageAttachment, ImageInfo},
    image_comparison::{Camera, ComparisonSpec},
    presentation::{ACCENT, BG, EDGE, INK, MUTED, PANEL, SURFACE, Scope, c, label},
    ui::State,
};
use rune::{Cursor, Drag, El, Image, Phase, col, row};
use rune_kit::{ControlSize, Kit, Slider};

const HEIGHT: f32 = 300.;
const GAP: f32 = 6.;

struct Photo { info: ImageInfo, image: Image }
impl From<ImageAttachment> for Photo {
    fn from(a: ImageAttachment) -> Self {
        Self { info: a.info, image: crate::inline_image::attachment_preview(a.bytes) }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode { Split, Wipe }

pub(crate) struct ComparisonView {
    pub scope: Scope,
    photos: [Photo; 2],
    mode: Mode,
    camera: Camera,
    split: f32,
    width: f32,
    gesture: Option<(Camera, f32)>,
}
impl ComparisonView {
    pub fn new(scope: Scope, photos: [ImageAttachment; 2]) -> Self {
        Self { scope, photos: photos.map(Photo::from), mode: Mode::Split, camera: Camera::default(), split: 0.5, width: 0., gesture: None }
    }
    fn viewport(&self) -> [f32; 2] {
        [match self.mode { Mode::Split => ((self.width - GAP) / 2.).max(1.), Mode::Wipe => self.width.max(1.) }, HEIGHT]
    }
    fn dimensions(&self) -> [[u32; 2]; 2] { self.photos.each_ref().map(|p| [p.info.width, p.info.height]) }
    fn drag(&mut self, d: &Drag, divider: bool) {
        match d.phase {
            Phase::Down => self.gesture = Some((self.camera, self.split)),
            Phase::Move | Phase::Up => {
                if let Some((initial_camera, initial_split)) = self.gesture {
                    if d.cancelled() { self.camera = initial_camera; self.split = initial_split; }
                    else if divider { self.split = (initial_split + d.dx / self.width.max(1.)).clamp(0.02, 0.98); }
                    else { self.camera = initial_camera.dragged(self.viewport(), self.dimensions(), [d.dx, d.dy]); }
                }
                if d.phase == Phase::Up { self.gesture = None; }
            }
        }
    }
}
fn button(title: &str, active: bool, action: impl Fn(&mut State) + 'static) -> El {
    col().px(9.).py(5.).radius(6.).fill(c(if active {"#172b41"} else {PANEL})).hover(c("#202c39"))
        .role("button").focusable(true).focus_selected(active).label(title)
        .child(label(title, 12., 550., if active {ACCENT} else {INK})).on_press(action)
}
fn picture(photo: &Photo, camera: Camera, viewport: [f32; 2]) -> El {
    let [x,y,w,h] = camera.rect(viewport,[photo.info.width,photo.info.height]);
    col().absolute(x,y).size(w,h).pixels(photo.image.pixels()).role("image").label(photo.info.name.clone())
}
fn pane(photo: &Photo, camera: Camera, viewport: [f32; 2], scope: Scope, side: usize) -> El {
    col().key(format!("compare-{}-{}-pane-{side}",scope.message,scope.block)).size(viewport[0],viewport[1]).clip_rounded(6.).fill(c(BG))
        .child(picture(photo,camera,viewport)).cursor(Cursor::Grab)
        .on_drag(move |s:&mut State,d,_| { if let Some(v)=s.comparison_mut(scope){v.drag(d,false);} })
}
fn image_caption(title:&str, photo:&Photo) -> El {
    col().w(0.).grow(1.).gap(2.)
        .child(label(title,13.,600.,INK))
        .child(label(format!("{} · {} × {}",photo.info.name,photo.info.width,photo.info.height),11.,400.,MUTED))
}
fn wipe(v:&ComparisonView,scope:Scope)->El {
    let viewport=v.viewport();let width=viewport[0];let pos=width*v.split;
    col().key(format!("compare-{}-{}-wipe",scope.message,scope.block)).size(width,HEIGHT).clip_rounded(6.).fill(c(BG))
        .child(picture(&v.photos[1],v.camera,viewport))
        .child(col().absolute(0.,0.).size(pos,HEIGHT).fill(c(BG)).clip_rounded(0.).child(picture(&v.photos[0],v.camera,viewport)))
        .cursor(Cursor::Grab).on_drag(move|s:&mut State,d,_|{if let Some(v)=s.comparison_mut(scope){v.drag(d,false);}})
        .child(col().key(format!("compare-{}-{}-divider",scope.message,scope.block)).absolute(pos-11.,0.).size(22.,HEIGHT).items_center().justify_center()
            .child(col().absolute(10.,0.).size(2.,HEIGHT).fill(c("#e9edf2")))
            .child(col().size(22.,30.).radius(8.).fill(c(PANEL)).border(1.,c("#e9edf2")).items_center().justify_center().child(label("‹›",16.,650.,INK)))
            .label("Drag comparison divider").cursor(Cursor::ResizeEw)
            .on_drag(move|s:&mut State,d,_|{if let Some(v)=s.comparison_mut(scope){v.drag(d,true);}}))
}
pub fn render(spec:&ComparisonSpec,scope:Scope,s:&State,k:&Kit)->El {
    let key=format!("compare-{}-{}",scope.message,scope.block);
    let mut root=col().key(key.clone()).w_full().gap(9.).padding(10.).radius(10.).fill(c(SURFACE)).border(1.,c(EDGE));
    let open_spec=spec.clone();
    let Some(v)=s.visual.comparison.as_ref().filter(|v|v.scope==scope) else {
        return root.child(row().w_full().items_center().justify_between().gap(6.)
            .child(label("Image comparison",14.,600.,INK))
            .child(button("Open comparison",false,move |s|s.open_comparison(scope,&open_spec))))
            .child(label(format!("{} ↔ {} · stored attachments #{} / #{}",spec.before_label,spec.after_label,spec.before_message_id,spec.after_message_id),12.,400.,MUTED));
    };
    root=root.child(row().w_full().items_center().justify_between().gap(6.)
        .child(label("Image comparison",14.,600.,INK))
        .child(button("Close",false,move|s|{if s.comparison_mut(scope).is_some(){s.visual.comparison=None;}})))
        .child(row().w_full().gap(6.).items_center()
            .child(button("Side by side",v.mode==Mode::Split,move|s|{if let Some(v)=s.comparison_mut(scope){v.mode=Mode::Split;v.gesture=None;}}))
            .child(button("Wipe",v.mode==Mode::Wipe,move|s|{if let Some(v)=s.comparison_mut(scope){v.mode=Mode::Wipe;v.gesture=None;}}))
            .child(button("Reset",false,move|s|{if let Some(v)=s.comparison_mut(scope){v.camera=Camera::default();v.split=0.5;v.gesture=None;}})))
        .child(row().w_full().gap(GAP).child(image_caption(&spec.before_label,&v.photos[0])).child(image_caption(&spec.after_label,&v.photos[1])));
    let mut body=col().key(format!("{key}-viewport")).w_full().h(HEIGHT).clip_rounded(6.).fill(c(BG))
        .on_layout_tx(move |s:&mut State,[_,_,w,_],tx|{
            if let Some(v)=s.comparison_mut(scope){if w.is_finite()&&(v.width-w).abs()>0.5{v.width=w.max(0.);return;}}
            tx.live_only();
        });
    if let Some(err)=v.photos.iter().find_map(|p|p.image.error()) {body=body.items_center().justify_center().child(label(format!("Preview unavailable: {err}"),12.,500.,MUTED));}
    else if v.width<=GAP+2.||v.photos.iter().any(|p|!p.image.is_ready()) {body=body.items_center().justify_center().child(label("Loading stored images…",12.,400.,MUTED));}
    else if v.mode==Mode::Split {body=body.child(row().gap(GAP).child(pane(&v.photos[0],v.camera,v.viewport(),scope,0)).child(pane(&v.photos[1],v.camera,v.viewport(),scope,1)));}
    else {body=body.child(wipe(v,scope));}
    root=root.child(body).child(row().items_center().gap(8.)
        .child(Slider::new(format!("{key}-zoom"),v.camera.zoom).range(1.0..=8.0).step(0.25).width(180.).control_size(ControlSize::Large).label("Zoom").on_change(move|s:&mut State,x,_|{if let Some(v)=s.comparison_mut(scope){v.camera.zoom_to(x);v.gesture=None;}}).build(k))
        .child(label(format!("{:.2}×",v.camera.zoom),12.,550.,INK)));
    if v.mode==Mode::Wipe {root=root.child(Slider::new(format!("{key}-split"),v.split*100.).range(2.0..=98.0).step(1.).width(180.).label("Before / after divider").on_change(move|s:&mut State,x,_|{if let Some(v)=s.comparison_mut(scope){v.split=x/100.;}}).build(k));}
    root.child(label("Drag either image to pan both. Zoom is relative to each image's fitted size; differing aspect ratios remain intact.",11.,400.,MUTED))
}
