pub const SURFACE:&str="#111315";
pub const PANEL:&str="#1c1f23";
pub const EDGE:&str="#30343a";
pub const MUTED:&str="#a1a5ad";
pub const SELECTED:&str="#192d40";
pub const INFO_SOFT:&str="#152b3c";
pub const SUCCESS_SOFT:&str="#142d23";
pub const WARNING_SOFT:&str="#33281a";
pub const DANGER_SOFT:&str="#351f26";

pub fn diagram_tone(name:&str)->Option<(&'static str,&'static str)>{Some(match name{
    "neutral"=>(PANEL,"#657181"),
    "info"=>(INFO_SOFT,"#6399d6"),
    "success"=>(SUCCESS_SOFT,"#42ac86"),
    "warning"=>(WARNING_SOFT,"#ce943f"),
    "danger"=>(DANGER_SOFT,"#d67c89"),
    _=>return None,
})}
