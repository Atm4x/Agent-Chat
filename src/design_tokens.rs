pub(crate) const SURFACE:&str="#111315";
pub(crate) const PANEL:&str="#1c1f23";
pub(crate) const EDGE:&str="#30343a";
pub(crate) const MUTED:&str="#a1a5ad";
pub(crate) const SELECTED:&str="#192d40";
pub(crate) const INFO_SOFT:&str="#152b3c";
pub(crate) const SUCCESS_SOFT:&str="#142d23";
pub(crate) const WARNING_SOFT:&str="#33281a";
pub(crate) const DANGER_SOFT:&str="#351f26";

pub(crate) fn diagram_tone(name:&str)->Option<(&'static str,&'static str)>{Some(match name{
    "neutral"=>(PANEL,"#657181"),
    "info"=>(INFO_SOFT,"#6399d6"),
    "success"=>(SUCCESS_SOFT,"#42ac86"),
    "warning"=>(WARNING_SOFT,"#ce943f"),
    "danger"=>(DANGER_SOFT,"#d67c89"),
    _=>return None,
})}
