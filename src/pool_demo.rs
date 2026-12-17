//! Development-only ephemeral transcript for screenshot and native smoke tests.
//! No calls to a model provider or the user's real database. Optional demo
//! project locations are pre-created scratch directories provided by the test.
use crate::store::{Result, Store};

pub(crate) fn seed(s: &Store) -> Result<()> {
    let main = s.create_pool_chat("Main", true)?;
    let metrics = s.create_pool_chat("Performance notes", false)?;
    let fixtures = s.create_pool_chat("Release checklist", false)?;
    let design = s.create_pool_chat("Design notes", false)?;
    s.create_pool_chat("Reading list", false)?;
    if let Some(root) = std::env::var_os("AGENT_CHAT_POOL_DEMO_PROJECTS") {
        let root = std::path::PathBuf::from(root);
        let studio = root.join("Studio tools");
        let release = root.join("Release engineering and Windows packaging");
        s.set_project_root(&design, Some(&studio))?;
        s.set_project_root(&metrics, Some(&studio))?;
        s.set_project_root(&fixtures, Some(&release))?;
    }
    if std::env::var_os("AGENT_CHAT_POOL_DEMO_EMPTY").is_some() {
        return Ok(());
    }
    let a = connect(s, Some(&main), "gpt-6.3-astra", "worker", 30)?;
    let a_id = a
        .assignment
        .as_ref()
        .ok_or("Missing demo assignment")?
        .id
        .as_str();
    let intro = s.send_user_composed_to(
        &main,
        Some(a_id),
        "Can you check the release notes and confirm what we still need to verify?",
        &[],
        None,
    )?;
    s.managed_inbox(&a.run_id, &a.runtime_token, a_id)?;
    s.ack_managed_message(&a.run_id, &a.runtime_token, a_id, intro)?;
    s.send_pool_message(&a.run_id,&a.runtime_token,a_id,
        "The release notes are ready. I split out the two checks that need a real run.\n\n1. **Performance:** measure the application peak with a clean profile.\n2. **History:** reopen a conversation, switch workers, then verify the original messages are still there.\n\nI left both checks open in the release checklist so a test run can close them with evidence.",
        "demo-main-1","final")?;
    s.finish_pool_task(&a.run_id, &a.runtime_token, a_id, intro)?;
    let b = connect(s, None, "gpt-6.2-sol", "worker", 60)?;
    let assignment = s.assign_pool_runtime(&b.run_id, &metrics)?;
    s.send_pool_message(&b.run_id,&b.runtime_token,&assignment.id,
        "**Local demo sample.** Track the full application peak, then isolate the largest retained allocation.",
        "demo-metrics-1","final")?;
    s.release_pool_assignment(&b.run_id, &assignment.id)?;
    let older = connect(s, Some(&design), "gpt-6.3-astra", "worker", 30)?;
    s.age_demo_pool_contact(&older.run_id)?;
    s.set_pool_orchestrator(true)?;
    let setup = s.pool_controller_invitation()?;
    let paired = s.pair_pool_controller(
        setup["setup_invitation"]
            .as_str()
            .ok_or("Missing demo controller invitation")?,
    )?;
    let controller = paired["controller_token"]
        .as_str()
        .ok_or("Missing demo controller token")?;
    let chosen = s.choose_pool_leader(
        controller,
        &uuid::Uuid::new_v4().to_string(),
        Some("gpt-6.2-sol"),
    )?;
    let request = chosen["request_id"]
        .as_str()
        .ok_or("Missing demo leader request")?;
    let handoff = s.pool_control_handoff(controller, request)?;
    let run = handoff["run_id"]
        .as_str()
        .ok_or("Missing demo leader run")?;
    let invite = handoff["invitation"]
        .as_str()
        .ok_or("Missing demo leader invitation")?;
    s.ack_pool_launch(run, invite, true)?;
    s.connect_pool_runtime_fixture(run, invite)?;
    s.queue_pool_launch(
        &uuid::Uuid::new_v4().to_string(),
        Some(&fixtures),
        Some(5),
        "gpt-6.3-astra",
        "worker",
        30,
    )?;
    Ok(())
}

fn connect(
    s: &Store,
    chat: Option<&str>,
    model: &str,
    role: &str,
    minutes: i64,
) -> Result<crate::pool::Credentials> {
    let id = uuid::Uuid::new_v4().to_string();
    s.queue_pool_launch(&id, chat, None, model, role, minutes)?;
    let handoff = s.pool_handoff(&id)?;
    let secret = handoff["invitation"]
        .as_str()
        .ok_or("Missing demo invitation")?;
    s.ack_pool_launch(&id, secret, true)?;
    s.connect_pool_runtime_fixture(&id, secret)
}

/// Local integration smoke, never a production bootstrap or a Dot host launcher.
#[cfg(windows)]
pub(crate) fn harness(s: &Store, id: &str, url: &str, real_owner:bool) -> Result<()> {
    use serde_json::json;
    use std::{fs, io::Write, path::Path};
    let id = uuid::Uuid::parse_str(id)
        .map_err(|_| "Harness ID must be a UUID")?
        .to_string();
    let target = crate::project_context::canonical_directory(
        &std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join("target"),
    )?;
    let runs = target.join("harness-smoke");
    if !runs.exists() {
        fs::create_dir(&runs).map_err(|e| e.to_string())?;
    }
    if crate::project_context::canonical_directory(&runs)? != runs {
        return Err("Harness root is redirected".into());
    }
    let session = runs.join(id);
    fs::create_dir(&session).map_err(|e| e.to_string())?; // never reuse existing artifacts
    let workspace = session.join("workspace");
    fs::create_dir(&workspace).map_err(|e| e.to_string())?;
    if crate::project_context::canonical_directory(&workspace)? != workspace
        || !workspace.starts_with(&runs)
    {
        return Err("Harness workspace does not resolve inside its scratch root".into());
    }
    let save = |name: &str, value: serde_json::Value| -> Result<()> {
        let path = session.join(Path::new(name));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| e.to_string())?;
        f.write_all(value.to_string().as_bytes())
            .map_err(|e| e.to_string())
    };
    if real_owner {
        fs::write(workspace.join("calculator.py"),
            b"def add(left: int, right: int) -> int:\n    return left - right\n").map_err(|e|e.to_string())?;
        let writer=s.create_pool_chat("Owner Hello smoke",true)?;
        s.set_project_root(&writer,Some(&workspace))?;
        s.configure_harness_fixture(workspace,writer.clone(),false)?;
        let run=uuid::Uuid::new_v4().to_string();
        s.queue_pool_launch(&run,Some(&writer),None,"gpt-6.2-sol","worker",30)?;
        let h=s.pool_handoff(&run)?;
        let invite=h["invitation"].as_str().ok_or("Missing fixture invitation")?;
        s.ack_pool_launch(&run,invite,true)?;
        save("worker.handoff.json",json!({"url":url,"run_id":run,"invitation":invite,"route":"worker"}))?;
        save("ready.json",json!({"url":url,"database":"memory","fixture_identity":false,"models_started":false,
          "routes":["worker"],"write_fixture":"calculator.py","expires_in_minutes":15}))?;
        return Ok(());
    }
    fs::write(
        workspace.join("smoke.md"),
        b"# Fixture\n\nState: original\n",
    )
    .map_err(|e| e.to_string())?;
    s.create_pool_chat("Main", true)?;
    let writer = s.create_pool_chat("Harness: Worker", false)?;
    let reader = s.create_pool_chat("Harness: read-only audit", false)?;
    s.set_project_root(&writer, Some(&workspace))?;
    s.set_project_root(&reader, Some(&workspace))?;
    s.configure_harness_fixture(workspace, writer.clone(),true)?;
    s.set_pool_orchestrator(true)?;
    let pairing = s.pool_controller_invitation()?;
    let paired = s.pair_pool_controller(
        pairing["setup_invitation"]
            .as_str()
            .ok_or("Missing fixture invitation")?,
    )?;
    let controller = paired["controller_token"]
        .as_str()
        .ok_or("Missing fixture controller")?;
    for (name, chat) in [
        ("worker", Some(writer.as_str())),
        ("audit", Some(reader.as_str())),
        ("leader", None),
    ] {
        let run = uuid::Uuid::new_v4().to_string();
        if let Some(chat) = chat {
            s.queue_pool_launch(&run, Some(chat), None, "gpt-6.2-sol", "worker", 20)?;
        } else {
            s.choose_pool_leader(controller, &run, Some("gpt-6.2-sol"))?;
        }
        let h = s.pool_handoff(&run)?;
        let invite = h["invitation"]
            .as_str()
            .ok_or("Missing one-time demo invitation")?;
        // Represents the test operator preparing a client; not a host start.
        s.ack_pool_launch(&run, invite, true)?;
        save(
            &format!("{name}.handoff.json"),
            json!({"url":url,"run_id":run,"invitation":invite,"route":name}),
        )?;
    }
    save(
        "controller.private.json",
        json!({"url":url,"controller_token":controller}),
    )?;
    save(
        "ready.json",
        json!({"url":url,"database":"memory","fixture_identity":true,"models_started":false,
          "fixture_owner_fingerprint":s.pin()?.ok_or("Fixture identity missing")?.fingerprint(),
          "routes":["leader","worker","audit"],"write_fixture":"smoke.md","expires_in_minutes":15}),
    )?;
    Ok(())
}
