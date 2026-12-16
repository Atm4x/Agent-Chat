mod project_context;
mod terminal;
#[cfg(any(windows, test))]
mod process_gate;
#[cfg(windows)]
mod windows_process;
mod local_tool;
mod file_read;
mod patch;
#[cfg(any(feature="desktop",test))]
mod tool_timeline;
mod workspace_model;
mod github_diff;
#[cfg(feature="desktop")]
mod workspace_ui;
#[cfg(any(feature="desktop",test))]
mod review_jobs;
mod layout_model;
mod design_tokens;
#[cfg(feature="desktop")]
mod layout_ui;
#[cfg(feature="desktop")]
mod visual_style;
mod semantic;
mod navigation;
mod message_format;
mod graphics_model;
mod scene_authoring;
mod scene_layout;
mod spatial_model;
mod attachments;
mod image_comparison;
#[cfg(feature="desktop")]
mod image_comparison_ui;
mod approval;
mod identity;
mod message_signing;
mod owner_platform;
#[cfg(any(feature="desktop",test))]
mod owner_worker;
mod components;
mod dsl;
mod visual_items;
mod numeric_prop;
mod number_vector;
mod runtime_value;
mod environment;
mod cache_budget;
mod expression_memo;
mod higher_order;
mod ui_jsx;
mod ui_json;
mod ui_source;
mod collection;
#[cfg(test)]
mod test_alloc;
mod data_ui;
mod choice_ui;
#[cfg(feature = "desktop")]
mod inline_image;
#[cfg(feature = "desktop")]
mod math_worker;
mod mcp;
mod pool;
#[cfg(all(debug_assertions,feature="desktop"))]
mod pool_demo;
mod database_lock;
#[cfg(feature = "desktop")]
mod spatial_ui;
#[cfg(feature = "desktop")]
mod plot;
#[cfg(feature = "desktop")]
mod graphics;
mod simulation;
#[cfg(feature = "desktop")]
mod render_plan;
#[cfg(feature = "desktop")]
mod presentation;
mod store;
#[cfg(feature = "desktop")]
mod notifications;
#[cfg(any(feature="desktop",test))]
mod frame_profile;
#[cfg(feature="desktop")]
mod history_profile;
#[cfg(any(feature="desktop",test))]
mod history_visibility;
#[cfg(feature = "desktop")]
mod ui;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(windows_process::CHILD_MODE)) {
        std::process::exit(windows_process::run_child(std::env::args_os().skip(2)));
    }
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "desktop")]
    if args.iter().any(|a| a == "--math-worker") {
        return math_worker::run();
    }
    let path = std::env::var_os("AGENT_CHAT_DB").unwrap_or_else(|| "agent-chat.sqlite3".into());
    let demo = args.iter().any(|a|a=="--pool-demo");
    if demo && (!cfg!(all(debug_assertions,feature="desktop")) || args.iter().any(|a|a=="--server-only")) {
        return Err(std::io::Error::other("Pool demo requires a debug desktop build").into());
    }
    let path=if demo{std::path::PathBuf::from(":memory:")}else{std::path::PathBuf::from(path)};
    // Do not run Store startup recovery until this process owns the database.
    let _database_guard=database_lock::acquire(&path)?;
    let port = std::env::var("AGENT_CHAT_PORT")
        .unwrap_or_else(|_| "8765".into())
        .parse::<u16>()?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let listener = rt.block_on(tokio::net::TcpListener::bind((
        std::net::Ipv4Addr::LOCALHOST,
        port,
    )))?;
    let addr = listener.local_addr()?;
    let store = store::Store::open_with_desktop(&path, cfg!(feature="desktop") && !args.iter().any(|a|a=="--server-only")).map_err(std::io::Error::other)?;
    #[cfg(all(debug_assertions,feature="desktop"))]
    if demo {pool_demo::seed(&store).map_err(std::io::Error::other)?;}
    println!("MCP listening at http://{addr}/mcp");
    let idle_store=store.clone();
    rt.spawn(async move {
        let mut tick=tokio::time::interval(std::time::Duration::from_secs(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {tick.tick().await;if let Err(e)=idle_store.tick_pool_idle(){eprintln!("Agent pool idle check: {e}");}}
    });
    let server = store.clone();
    rt.spawn(async move {
        if let Err(e) = mcp::serve(server, listener).await {
            eprintln!("MCP: {e}")
        }
    });
    if args.iter().any(|a| a == "--server-only") {
        rt.block_on(tokio::signal::ctrl_c())?;
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    { ui::run(store.clone(), format!("http://{addr}/mcp"),demo); store.finish_exit().map_err(std::io::Error::other)?; }
    #[cfg(not(feature = "desktop"))]
    rt.block_on(tokio::signal::ctrl_c())?;
    Ok(())
}
