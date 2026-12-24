mod change_capture;
mod project_context;
mod terminal;
#[cfg(any(windows, test))]
mod process_gate;
#[cfg(windows)]
mod windows_process;
#[cfg(windows)]
mod windows_pty;
mod coding;
mod local_tool;
mod compiler_diagnostics;
mod task_plan;
mod managed_path;
mod file_read;
mod patch;
#[cfg(any(feature="desktop",test))]
mod tool_timeline;
use agent_chat_presentation::workspace_model;
mod github_diff;
#[cfg(feature="desktop")]
mod workspace_ui;
#[cfg(any(feature="desktop",test))]
mod review_jobs;
use agent_chat_presentation::layout_model;
#[cfg(feature="desktop")]
mod layout_ui;
#[cfg(feature="desktop")]
use agent_chat_presentation::visual_style;
use agent_chat_presentation::navigation;
use agent_chat_presentation::message_format;
use agent_chat_presentation::graphics_model;
use agent_chat_presentation::spatial_model;
mod attachments;
use agent_chat_presentation::image_comparison;
#[cfg(feature="desktop")]
mod image_comparison_ui;
mod approval;
mod identity;
mod message_signing;
mod owner_platform;
#[cfg(any(feature="desktop",test))]
mod owner_worker;
use agent_chat_presentation::dsl;
use agent_chat_presentation::visual_items;
use agent_chat_presentation::numeric_prop;
use agent_chat_presentation::environment;
use agent_chat_presentation::cache_budget;
use agent_chat_presentation::collection;
#[cfg(test)]
#[path = "../crates/agent-chat-presentation/src/test_alloc.rs"]
mod test_alloc;
use agent_chat_presentation::data_ui;
use agent_chat_presentation::choice_ui;
#[cfg(feature = "desktop")]
use agent_chat_presentation::inline_image;
#[cfg(feature = "desktop")]
mod math_worker;
mod mcp;
mod pool;
#[cfg(all(debug_assertions,feature="desktop"))]
mod pool_demo;
mod database_lock;
#[cfg(feature="desktop")]
mod desktop_preferences;
#[cfg(feature="desktop")]
mod speech;
mod codex_mcp;
mod code_mode;
#[cfg(feature = "desktop")]
mod spatial_ui;
#[cfg(feature = "desktop")]
mod plot;
#[cfg(feature = "desktop")]
mod graphics;
use agent_chat_presentation::simulation;
#[cfg(feature = "desktop")]
use agent_chat_presentation::render_plan;
#[cfg(feature = "desktop")]
mod presentation;
mod store;
#[cfg(feature = "desktop")]
mod notifications;
#[cfg(feature = "desktop")]
mod taskbar_badge;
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
    #[cfg(feature="ui-turn-diagnostic-snapshot")]
    if args.iter().any(|a| a == "--ui-turn-snapshot") {
        if std::env::var_os("AGENT_CHAT_TURN_TRACE").is_none() {
            return Err(std::io::Error::other("Set a new AGENT_CHAT_TURN_TRACE path").into());
        }
        let source = std::env::var_os("AGENT_CHAT_UI_SNAPSHOT_SOURCE")
            .ok_or_else(|| std::io::Error::other("Set an explicit read-only snapshot source"))?;
        let store = store::Store::open_ui_turn_snapshot(std::path::Path::new(&source))
            .map_err(std::io::Error::other)?;
        // Never start the live MCP server, shared preferences or workspace in this mode.
        ui::run(store, String::new(), false);
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    if args.iter().any(|a| a == "--math-worker") {
        return math_worker::run();
    }
    #[cfg(all(feature="desktop",debug_assertions))]
    if let Some(mode)=args.iter().find(|a|matches!(a.as_str(),"--inline-math-smoke-plain"|"--inline-math-smoke-jsx")) {
        use std::io::Write;
        let png=presentation::inline_math_smoke(mode=="--inline-math-smoke-jsx").map_err(std::io::Error::other)?;
        std::io::stdout().write_all(&png)?;
        return Ok(());
    }
    let path = std::env::var_os("AGENT_CHAT_DB").unwrap_or_else(|| "agent-chat.sqlite3".into());
    let harness = args.iter().position(|a|matches!(a.as_str(),"--harness-smoke"|"--owner-auth-smoke"|"--tool-observability-smoke"))
        .map(|i|args.get(i+1).map(|id|(id.clone(),args[i]=="--owner-auth-smoke",args[i]=="--tool-observability-smoke")).ok_or_else(||std::io::Error::other("Pass a unique harness UUID")))
        .transpose()?;
    if harness.is_some() && !cfg!(all(debug_assertions,feature="desktop",windows)) {
        return Err(std::io::Error::other("Harness smoke requires a Windows debug desktop build").into());
    }
    let demo = args.iter().any(|a|a=="--pool-demo") || harness.is_some();
    if demo && (!cfg!(all(debug_assertions,feature="desktop")) || args.iter().any(|a|a=="--server-only")) {
        return Err(std::io::Error::other("Pool demo requires a debug desktop build").into());
    }
    let path=if demo{std::path::PathBuf::from(":memory:")}else{std::path::PathBuf::from(path)};
    #[cfg(feature="desktop")]
    let default_workspace=if !demo&&!args.iter().any(|a|a=="--server-only") {
        #[cfg(windows)]
        let profile=std::env::var_os("USERPROFILE");
        #[cfg(not(windows))]
        let profile=std::env::var_os("HOME");
        if let Some(profile)=profile {
            let profile=std::path::PathBuf::from(profile);
            let lexical=profile.join(".chatagent").join("workspace");
            managed_path::ensure_state_outside_workspace(&path,&lexical).map_err(std::io::Error::other)?;
            match managed_path::prepare_default_workspace(&profile) {
                Ok(root)=>{
                    managed_path::ensure_state_outside_workspace(&path,&root).map_err(std::io::Error::other)?;
                    Some(root)
                }
                Err(e)=>{eprintln!("Agent Chat default workspace unavailable: {e}");None}
            }
        }else{None}
    }else{None};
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
    #[cfg(feature="desktop")]
    if !demo && path!=std::path::Path::new(":memory:") && !args.iter().any(|a|a=="--server-only")
        && let Some(file)=desktop_preferences::default_file()
        && let Err(e)=store.enable_desktop_preferences(file) {
        eprintln!("Agent Chat app settings: {e}");
    }
    #[cfg(feature="desktop")]
    if let Some(root)=default_workspace.as_deref() {
        store.install_default_pool_workspace(root).map_err(std::io::Error::other)?;
    }
    #[cfg(all(debug_assertions,feature="desktop"))]
    if demo && harness.is_none() {pool_demo::seed(&store).map_err(std::io::Error::other)?;}
    #[cfg(all(debug_assertions,feature="desktop",windows))]
    if let Some((id,real_owner,private_ipc))=harness.as_ref() {
        let _runtime=rt.enter();
        pool_demo::harness(&store,id,&format!("http://{addr}/mcp"),*real_owner,*private_ipc).map_err(std::io::Error::other)?;
    }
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
        rt.block_on(store.drain_app_shutdown());
        store.finish_exit().map_err(std::io::Error::other)?;
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    { ui::run(store.clone(), format!("http://{addr}/mcp"),!demo && path!=std::path::Path::new(":memory:")); }
    #[cfg(not(feature = "desktop"))]
    rt.block_on(tokio::signal::ctrl_c())?;
    rt.block_on(store.drain_app_shutdown());
    store.finish_exit().map_err(std::io::Error::other)?;
    Ok(())
}
