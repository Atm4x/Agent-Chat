use std::io::{self, Read};
use agent_chat_presentation::{ReportPreview, ReportPreviewHost, kit};

fn main() -> Result<(), String> {
    let width: f32=std::env::args().nth(1).as_deref().unwrap_or("720").parse().map_err(|_|"Invalid width")?;
    if !width.is_finite() || !(200. ..=1600.).contains(&width) { return Err("Width must be 200–1600".into()); }
    let mut source=String::new();
    io::stdin().take(65537).read_to_string(&mut source).map_err(|_|"Invalid input")?;
    if source.len()>65536 {return Err("Message too large".into());}
    let state=ReportPreviewHost::new(ReportPreview::compile(&source));
    state.render_bound(1,&kit())?;
    let mut rt=rune::Runtime::new(state,|host,_|host.render_bound(1,&kit()).expect("validated report"),
                                  (width,900.),rune::Env::new(true,1.));
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.);
    let labels:Vec<_>=rt.elements().into_iter()
        .filter_map(|e|e.text.map(|text|serde_json::json!({"text":text,"rect":e.rect}))).collect();
    println!("{}",serde_json::json!({"width":width,"labels":labels}));
    Ok(())
}
