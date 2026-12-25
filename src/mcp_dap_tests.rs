use super::*;
use std::time::Instant;

#[cfg(all(windows, feature = "desktop"))]
const PROGRAM: &str = r#"
#[inline(never)]
fn gate(received:i32,current:i32)->i32{
    let observed = received-current;
    std::hint::black_box(observed); // stop gate
    observed
}
#[inline(never)]
fn total(unit:i32,count:i32)->i32{
    let observed = unit*(count-1);
    std::hint::black_box(observed); // stop total
    observed
}
#[inline(never)]
fn window(index:i32,width:i32)->i32{
    let observed = (index+1)*width;
    std::hint::black_box(observed); // stop window
    observed
}
#[inline(never)]
fn clamp(value:i32,limit:i32)->i32{
    let observed = value.max(limit);
    std::hint::black_box(observed); // stop clamp
    observed
}
fn main(){
    let mode=std::env::args().nth(1).unwrap();
    let result=match mode.as_str() {
        "gate"=>gate(7,8),
        "total"=>total(4,3),
        "window"=>window(2,5),
        "clamp"=>clamp(3,10),
        _=>panic!("invalid fixture case"),
    };
    println!("result={result}");
}
"#;

#[cfg(all(windows, feature = "desktop"))]
async fn settled(client: &mut Client, args: Value) -> Value {
    let mut res = client.call("managed_dap", args).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while res["finished"] != true {
        assert!(Instant::now() < deadline);
        res = client
            .call(
                "managed_get_operation",
                json!({"operation_id":res["operation_id"],"yield_time_ms":1000}),
            )
            .await;
    }
    res
}
#[cfg(all(windows, feature = "desktop"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
#[ignore = "Requires installed LLVM lldb-dap/lldb-vscode with its Python DLL in inherited PATH; actual PDB and MCP test"]
async fn dap_http_actual_rust_pdb_and_four_cli_comparisons() {
    let target = crate::project_context::canonical_directory(
        &std::env::current_dir().unwrap().join("target"),
    )
    .unwrap();
    let root = target.join(format!("dap-http-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("main.rs"), PROGRAM).unwrap();
    let compiled = std::process::Command::new("rustc")
        .current_dir(&root)
        .args(["-g", "-C", "opt-level=0", "main.rs", "-o", "fixture.exe"])
        .output()
        .unwrap();
    assert!(
        compiled.status.success(),
        "{}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    assert!(root.join("fixture.pdb").is_file());
    let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
    let chat = s
        .create_pool_chat("Synthetic DAP PDB diagnostic", false)
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(super::super::super::super::serve(s.clone(), listener));
    let mut client = Client::connect_strict(url.clone()).await;
    let conn = client
        .call("managed_connect", json!({"model":"fixture","wait_ms":0}))
        .await;
    let assignment = s
        .assign_pool_runtime(conn["run_id"].as_str().unwrap(), &chat)
        .unwrap()
        .id;
    s.set_project_root(&chat, Some(&root)).unwrap();
    s.authorize_synthetic_owner_for_acceptance();
    let task = s
        .send_user_composed_to(
            &chat,
            Some(&assignment),
            "Signed synthetic DAP fixture",
            &[],
            None,
        )
        .unwrap();
    client.call("managed_read_inbox", json!({})).await;
    client.accept_fixture(json!({"message_id":task})).await;
    let line = |case: &str| {
        PROGRAM
            .lines()
            .position(|v| v.contains(&format!("// stop {case}")))
            .unwrap()
            + 1
    };
    let launch = |case: &str| json!({"kind":"launch","program":"fixture.exe","args":[case],"breakpoints":[{"path":"main.rs","line":line(case)}]});
    let raw = |task, action| json!({"owner_message_id":task,"action":action,"yield_time_ms":1000,"wait_ms":5000});
    let denied = client
        .rpc(
            "tools/call",
            json!({"name":"managed_dap","arguments":raw(task,launch("gate"))}),
            false,
        )
        .await;
    assert_eq!(denied["isError"], true, "Restricted cannot launch DAP");
    s.enable_owner_full_project_commands(&chat, root.to_str().unwrap(), None)
        .unwrap();
    let task = s
        .send_user_composed_to(
            &chat,
            Some(&assignment),
            "Signed Full synthetic DAP fixture",
            &[],
            None,
        )
        .unwrap();
    client.call("managed_read_inbox", json!({})).await;
    client.accept_fixture(json!({"message_id":task})).await;
    let tools = client.rpc("tools/list", json!({}), false).await;
    let schema = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "managed_dap")
        .unwrap();
    assert_eq!(
        schema["inputSchema"]["properties"]["action"]["oneOf"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    assert!(
        !schema["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .contains_key("runtime_token")
    );
    assert_eq!(
        client.call("managed_get_project_context", json!({})).await["dap"],
        crate::coding::dap::capabilities()
    );
    let invalid = client
        .rpc(
            "tools/call",
            json!({"name":"managed_dap","arguments":raw(task,json!({"kind":"attach","pid":123}))}),
            false,
        )
        .await;
    assert_eq!(invalid["isError"], true);
    let outside=client.rpc("tools/call",json!({"name":"managed_dap","arguments":raw(task,json!({"kind":"launch","program":"../outside.exe","breakpoints":[{"path":"main.rs","line":5}]}))}),false).await;
    assert_eq!(outside["isError"], true);
    let unsigned = client
        .rpc(
            "tools/call",
            json!({"name":"managed_dap","arguments":{"action":launch("gate")}}),
            false,
        )
        .await;
    assert_eq!(unsigned["isError"], true);
    let attempts = [("gate", -1), ("total", 8), ("window", 15), ("clamp", 10)];
    for (i, (case, actual)) in attempts.into_iter().enumerate() {
        let mut args = raw(task, launch(case));
        args["request_id"] = json!(format!("dap-launch-{case}"));
        let t = Instant::now();
        let reply = settled(&mut client, args.clone()).await;
        let diag_ms = t.elapsed().as_millis();
        assert_eq!(reply["status"], "succeeded", "{reply}");
        let d = &reply["dap"];
        eprintln!("DAP actual snapshot: {d}");
        assert_eq!(d["state"], "stopped", "{d}");
        assert_eq!(d["snapshot"]["stack"][0]["path"], "main.rs");
        let value = d["snapshot"]["locals"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|x| x["values"]["variables"].as_array().unwrap())
            .find(|v| v["name"].as_str().unwrap_or("").starts_with("observed"))
            .expect("observed live local");
        assert_eq!(value["value"].as_str().unwrap(), actual.to_string());
        assert!(
            d["snapshot"]["stack"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["path"].is_null() || !f["path"].as_str().unwrap().contains(":"))
        );
        let sess = d["debug_session"].clone();
        let stop = d["stop_id"].clone();
        let again = settled(&mut client, args).await;
        assert_eq!(again["operation_id"], reply["operation_id"]);
        if i == 0 {
            // Same-session nested inspect of the paused target, no repeated launch.
            let inspect = raw(task, json!({"kind":"inspect","session":sess,"frame":0}));
            let code = format!(
                "let r=await tools.dap({inspect});while(!r.finished&&!r.steering){{r=await tools.get_operation({{operation_id:r.operation_id,yield_time_ms:1000}})}} return r;"
            );
            let mut nested = client
                .call("managed_exec", json!({"code":code,"yield_time_ms":1000}))
                .await;
            while nested["status"] == "running" {
                nested = client
                    .call(
                        "managed_wait",
                        json!({"cell_id":nested["cell_id"],"yield_time_ms":1000}),
                    )
                    .await;
            }
            assert_eq!(nested["status"], "completed", "{nested}");
            let n: Value = serde_json::from_str(nested["output"][0].as_str().unwrap()).unwrap();
            assert_eq!(n["dap"]["debug_session"], sess);
            assert_eq!(n["dap"]["stop_id"], stop);
            // Independently signed assignment in the same project cannot borrow this debug session.
            let mut other = Client::connect_strict(url.clone()).await;
            let c = other
                .call(
                    "managed_connect",
                    json!({"model":"foreign-fixture","wait_ms":0}),
                )
                .await;
            let other_chat = s
                .create_pool_chat("Foreign synthetic fixture", false)
                .unwrap();
            let a = s
                .assign_pool_runtime(c["run_id"].as_str().unwrap(), &other_chat)
                .unwrap()
                .id;
            s.set_project_root(&other_chat, Some(&root)).unwrap();
            s.enable_owner_full_project_commands(&other_chat, root.to_str().unwrap(), None)
                .unwrap();
            let m = s
                .send_user_composed_to(&other_chat, Some(&a), "Independent signed task", &[], None)
                .unwrap();
            other.call("managed_read_inbox", json!({})).await;
            other.accept_fixture(json!({"message_id":m})).await;
            let foreign = settled(
                &mut other,
                raw(m, json!({"kind":"inspect","session":sess,"frame":0})),
            )
            .await;
            assert_eq!(foreign["status"], "failed", "{foreign}");
            other.close().await;
        }
        let t = Instant::now();
        let end = settled(
            &mut client,
            raw(
                task,
                json!({"kind":"continue","session":sess,"stop_id":stop}),
            ),
        )
        .await;
        let continue_ms = t.elapsed().as_millis();
        assert_eq!(end["status"], "succeeded", "{end}");
        assert!(
            matches!(end["dap"]["state"].as_str(), Some("exited" | "terminated")),
            "{end}"
        );
        assert_eq!(end["dap"]["exit_code"], 0);
        let stdout = end["dap"]["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| matches!(v["category"].as_str(), Some("stdout" | "console")))
            .map(|v| v["text"].as_str().unwrap_or(""))
            .collect::<String>();
        assert!(stdout.contains(&format!("result={actual}")), "{end}");
        let cli = crate::coding::dap::backend_bin().unwrap().join("lldb.exe");
        let t = Instant::now();
        let baseline = std::process::Command::new(cli)
            .current_dir(&root)
            .args([
                "--no-lldbinit",
                "--batch",
                "-o",
                &format!("breakpoint set --file main.rs --line {}", line(case)),
                "-o",
                "run",
                "-o",
                "bt",
                "-o",
                "frame variable",
                "-o",
                "continue",
                "--",
                "fixture.exe",
                case,
            ])
            .output()
            .unwrap();
        let cli_ms = t.elapsed().as_millis();
        let out = String::from_utf8_lossy(&baseline.stdout);
        assert!(
            baseline.status.success()
                && out.contains(&format!("observed = {actual}"))
                && out.contains(&format!("result={actual}")),
            "{out}\n{}",
            String::from_utf8_lossy(&baseline.stderr)
        );
        eprintln!(
            "DAP_BENCH case={case} expected_local={actual} dap_stop_ms={diag_ms} dap_resume_ms={continue_ms} cli_stop_continue_ms={cli_ms}"
        );
    }
    // Actual PDB nested Rust Option<enum> / struct references, not just scalars.
    let complex = r#"
#[derive(Clone,Copy,Debug)] struct Payload { count:u32, marker:u32 }
#[derive(Clone,Copy,Debug)] enum Stage { Idle, Ready(Payload) }
#[inline(never)]
fn examine(option:&Option<Stage>, payload:&Payload) -> u32 {
    let count=payload.count;
    let marker=payload.marker;
    std::hint::black_box((option,payload,count,marker)); // complex stop
    marker+count
}
fn main(){
    let payload=Payload{count:17,marker:123456};
    let option=Some(Stage::Ready(payload));
    std::hint::black_box(Stage::Idle);
    println!("result={}",examine(&option,&payload));
}
"#;
    let compile = |src: &str, exe: &str, code: &str| {
        fs::write(root.join(src), code).unwrap();
        let r = std::process::Command::new("rustc")
            .current_dir(&root)
            .args(["-g", "-C", "opt-level=0", src, "-o", exe])
            .output()
            .unwrap();
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    };
    compile("complex.rs", "complex.exe", complex);
    let complex_line = complex
        .lines()
        .position(|v| v.contains("// complex stop"))
        .unwrap()
        + 1;
    s.set_global_shell_timeout(600).unwrap();
    let complex_run=settled(&mut client,raw(task,json!({"kind":"launch","program":"complex.exe","breakpoints":[{"path":"complex.rs","line":complex_line}]}))).await;
    assert_eq!(complex_run["status"], "succeeded", "{complex_run}");
    let d = &complex_run["dap"];
    assert_eq!(d["state"], "stopped");
    assert_eq!(d["limits"]["owner_session_timeout_seconds"], 600);
    let session = d["debug_session"].clone();
    let stop = d["stop_id"].clone();
    let rows = d["snapshot"]["locals"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|x| x["values"]["variables"].as_array().unwrap())
        .collect::<Vec<_>>();
    let option = rows.iter().find(|r| r["name"] == "option").unwrap();
    let payload = rows.iter().find(|r| r["name"] == "payload").unwrap();
    assert!(
        option["reference"].as_u64().unwrap() > 0 && payload["reference"].as_u64().unwrap() > 0,
        "{d}"
    );
    eprintln!(
        "DAP_COMPLEX_ROOT option_type={} payload_type={}",
        option["type"], payload["type"]
    );
    let ptr=settled(&mut client,raw(task,json!({"kind":"variables","session":session,"stop_id":stop,"reference":payload["reference"]}))).await;
    assert_eq!(ptr["status"], "succeeded", "{ptr}");
    eprintln!("DAP_COMPLEX_PAYLOAD {}", ptr["dap"]["variables"]);
    let vals = ptr["dap"]["variables"].as_array().unwrap();
    assert!(
        vals.iter()
            .any(|r| r["name"] == "count" && r["value"] == "17"),
        "{ptr}"
    );
    assert!(
        vals.iter()
            .any(|r| r["name"] == "marker" && r["value"] == "123456"),
        "{ptr}"
    );
    let opt=settled(&mut client,raw(task,json!({"kind":"variables","session":session,"stop_id":stop,"reference":option["reference"]}))).await;
    assert_eq!(opt["status"], "succeeded", "{opt}");
    eprintln!("DAP_COMPLEX_OPTION {}", opt["dap"]["variables"]);
    let mut visit = std::collections::VecDeque::new();
    let mut tags = 0;
    let mut found_marker = false;
    let mut found_count = false;
    for row in opt["dap"]["variables"].as_array().unwrap() {
        if row["name"] == "tag" && row["value"] == "1" {
            tags += 1;
        }
        if row["name"] != "variant0" && row["reference"].as_u64().is_some_and(|x| x > 0) {
            visit.push_back(row["reference"].clone());
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..12 {
        let Some(reference) = visit.pop_front() else {
            break;
        };
        if !seen.insert(reference.as_u64().unwrap()) {
            continue;
        }
        let children = settled(
            &mut client,
            raw(
                task,
                json!({"kind":"variables","session":session,"stop_id":stop,"reference":reference}),
            ),
        )
        .await;
        assert_eq!(children["status"], "succeeded", "{children}");
        eprintln!("DAP_COMPLEX_CHILD {}", children["dap"]["variables"]);
        for row in children["dap"]["variables"].as_array().unwrap() {
            if row["name"] == "tag" && row["value"] == "1" {
                tags += 1;
            }
            found_marker |= row["name"] == "marker" && row["value"] == "123456";
            found_count |= row["name"] == "count" && row["value"] == "17";
            if row["name"] != "variant0" && row["reference"].as_u64().is_some_and(|x| x > 0) {
                visit.push_back(row["reference"].clone());
            }
        }
        if tags >= 2 && found_marker && found_count {
            break;
        }
    }
    assert!(
        tags >= 2 && found_marker && found_count,
        "Raw Rust discriminants/active payload not exposed by DAP: tags={tags}, marker={found_marker}, count={found_count}"
    );
    // Existing debuggee captures the same global timeout even if owner now selects Unlimited.
    s.set_global_shell_timeout(0).unwrap();
    let prior = settled(
        &mut client,
        raw(task, json!({"kind":"inspect","session":session})),
    )
    .await;
    assert_eq!(prior["dap"]["limits"]["owner_session_timeout_seconds"], 600);
    let bp=settled(&mut client,raw(task,json!({"kind":"set_breakpoints","session":session,"path":"complex.rs","lines":[complex_line+1]}))).await;
    assert_eq!(bp["status"], "succeeded", "{bp}");
    let step = settled(
        &mut client,
        raw(
            task,
            json!({"kind":"step_over","session":session,"stop_id":stop}),
        ),
    )
    .await;
    assert_eq!(step["dap"]["state"], "stopped", "{step}");
    let new_stop = step["dap"]["stop_id"].clone();
    assert!(new_stop.as_u64().unwrap() > stop.as_u64().unwrap());
    let stale=settled(&mut client,raw(task,json!({"kind":"variables","session":session,"stop_id":stop,"reference":payload["reference"]}))).await;
    assert_eq!(stale["status"], "failed", "{stale}");
    let end = settled(
        &mut client,
        raw(
            task,
            json!({"kind":"continue","session":session,"stop_id":new_stop}),
        ),
    )
    .await;
    assert_eq!(end["dap"]["exit_code"], 0, "{end}");
    // Same actual backend CLI can inspect raw option/payload representations,
    // but no Rust-specific pretty-printer is asserted.
    let cli = crate::coding::dap::backend_bin().unwrap().join("lldb.exe");
    let baseline = std::process::Command::new(cli)
        .current_dir(&root)
        .args([
            "--no-lldbinit",
            "--batch",
            "-o",
            &format!("breakpoint set --file complex.rs --line {complex_line}"),
            "-o",
            "run",
            "-o",
            "frame variable *option",
            "-o",
            "frame variable *payload",
            "-o",
            "continue",
            "--",
            "complex.exe",
        ])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&baseline.stdout);
    assert!(
        baseline.status.success()
            && out.contains("count = 17")
            && out.contains("marker = 123456")
            && out.contains("tag = 1"),
        "{out}"
    );
    // A target emits large volumes *between MCP calls*. The marker must be
    // created before the next request, proving adapter output is drained.
    let flood = r#"
use std::io::Write;
fn main(){
    for _ in 0..2048 { println!("{}", "z".repeat(1024)); std::io::stdout().flush().unwrap(); }
    std::fs::write("flood-complete",b"yes").unwrap();
    let observed=42;
    std::hint::black_box(observed); // flood stop
}
"#;
    compile("flood.rs", "flood.exe", flood);
    let flood_line = flood
        .lines()
        .position(|v| v.contains("// flood stop"))
        .unwrap()
        + 1;
    let mut args = raw(
        task,
        json!({"kind":"launch","program":"flood.exe","breakpoints":[{"path":"flood.rs","line":flood_line}]}),
    );
    args["wait_ms"] = json!(0);
    let first = settled(&mut client, args).await;
    assert_eq!(first["status"], "succeeded", "{first}");
    assert_eq!(first["dap"]["limits"]["owner_session_timeout_seconds"], 0);
    let deadline = Instant::now() + std::time::Duration::from_secs(8);
    while !root.join("flood-complete").is_file() && Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        fs::read(root.join("flood-complete")).unwrap(),
        b"yes",
        "target blocked on output without an active MCP call"
    );
    let flood_session = first["dap"]["debug_session"].clone();
    let stopped = settled(
        &mut client,
        raw(task, json!({"kind":"wait","session":flood_session})),
    )
    .await;
    assert_eq!(stopped["dap"]["state"], "stopped", "{stopped}");
    let omitted = first["dap"]["omitted_events"].as_u64().unwrap()
        + stopped["dap"]["omitted_events"].as_u64().unwrap();
    assert!(
        omitted > 0,
        "high volume DAP output must be bounded and explicitly omitted"
    );
    eprintln!("DAP_FLOOD target completed without polling, omitted_events={omitted}");
    let exit = settled(
        &mut client,
        raw(
            task,
            json!({"kind":"continue","session":flood_session,"stop_id":stopped["dap"]["stop_id"]}),
        ),
    )
    .await;
    assert_eq!(exit["dap"]["exit_code"], 0, "{exit}");
    let sleeper = r#"
fn main(){
    std::fs::write("sleep-started",b"yes").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(8));
    std::fs::write("sleep-after",b"unexpected").unwrap();
    std::hint::black_box(42); // cancel stop
}
"#;
    compile("sleeper.rs", "sleeper.exe", sleeper);
    let sleep_line = sleeper
        .lines()
        .position(|v| v.contains("// cancel stop"))
        .unwrap()
        + 1;
    let mut args = raw(
        task,
        json!({"kind":"launch","program":"sleeper.exe","breakpoints":[{"path":"sleeper.rs","line":sleep_line}]}),
    );
    args["yield_time_ms"] = json!(0);
    args["wait_ms"] = json!(10000);
    let pending = client.call("managed_dap", args).await;
    let deadline = Instant::now() + std::time::Duration::from_secs(4);
    while !root.join("sleep-started").is_file() && Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(fs::read(root.join("sleep-started")).unwrap(), b"yes");
    client
        .call(
            "managed_cancel_operation",
            json!({"operation_id":pending["operation_id"]}),
        )
        .await;
    let mut cancelled = client
        .call(
            "managed_get_operation",
            json!({"operation_id":pending["operation_id"],"yield_time_ms":1000}),
        )
        .await;
    while !cancelled["finished"].as_bool().unwrap_or(false) {
        cancelled = client
            .call(
                "managed_get_operation",
                json!({"operation_id":pending["operation_id"],"yield_time_ms":1000}),
            )
            .await;
    }
    assert_eq!(cancelled["status"], "cancelled", "{cancelled}");
    assert!(!root.join("sleep-after").is_file());
    eprintln!(
        "DAP_CANCEL owned target started, confirmed cancellation {}",
        cancelled["stderr"]
    );
    let paused = settled(&mut client, raw(task, launch("gate"))).await;
    assert_eq!(paused["dap"]["state"], "stopped", "{paused}");
    let sess = paused["dap"]["debug_session"].clone();
    let next = s
        .send_user_composed_to(
            &chat,
            Some(&assignment),
            "New signed steering invalidates old debugger",
            &[],
            None,
        )
        .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(650)).await;
    client.call("managed_read_inbox", json!({})).await;
    client.accept_fixture(json!({"message_id":next})).await;
    let stopped = settled(
        &mut client,
        raw(next, json!({"kind":"wait","session":sess})),
    )
    .await;
    assert_eq!(stopped["status"], "failed", "{stopped}");
    let relaunch = settled(&mut client, raw(next, launch("gate"))).await;
    assert_eq!(relaunch["dap"]["state"], "stopped", "{relaunch}");
    let term = settled(
        &mut client,
        raw(
            next,
            json!({"kind":"terminate","session":relaunch["dap"]["debug_session"]}),
        ),
    )
    .await;
    assert_eq!(term["dap"]["state"], "terminated", "{term}");
    // Final settlement may keep this manually assigned slot/assignment
    // resident. The exact already-finished owner task still fences DAP.
    let leftover = settled(&mut client, raw(next, launch("gate"))).await;
    assert_eq!(leftover["dap"]["state"], "stopped", "{leftover}");
    assert_eq!(s.fixture_dap_active_count(), 1);
    let stops = s.fixture_dap_confirmed_stops();
    let final_reply=client.call("managed_send_message",json!({"request_id":"dap-final-paused","kind":"final","jsx":"<Document><Text>Synthetic diagnostic task done</Text></Document>","finish_through_message_id":next})).await;
    assert_eq!(
        final_reply["assignment_released"], false,
        "Manually assigned fixture must exercise the retained assignment: {final_reply}"
    );
    let deadline = Instant::now() + std::time::Duration::from_secs(3);
    while s.fixture_dap_active_count() != 0 && Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        s.fixture_dap_active_count(),
        0,
        "Paused diagnostic process must not survive final settlement"
    );
    assert!(
        s.fixture_dap_confirmed_stops() > stops,
        "Owned Job termination should be confirmed"
    );
    let late = client
        .rpc(
            "tools/call",
            json!({"name":"managed_dap","arguments":raw(next,launch("gate"))}),
            false,
        )
        .await;
    assert!(
        late["isError"] == true
            || matches!(
                late["structuredContent"]["status"].as_str(),
                Some("failed" | "expired")
            ),
        "Completed owner task cannot launch a debugger: {late}"
    );
    eprintln!(
        "DAP_FINAL retained assignment, exact owner task settled, confirmed debugger tree stopped"
    );

    s.begin_app_shutdown();
    client.close().await;
    server.abort();
    eprintln!("DAP_FIXTURE_ROOT={}", root.display());
}

#[cfg(all(windows, feature = "desktop"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "Explicit live Sol diagnostic experiment, synthetic in-memory owner and loopback port"]
async fn dap_live_sol_acceptance() {
    let target = crate::project_context::canonical_directory(
        &std::env::current_dir().unwrap().join("target"),
    )
    .unwrap();
    let root = target.join(format!("dap-live-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    // Four standalone synthetic programs, not a copy of the user's project.
    // Always use a new fixture root; never overwrite a previous experiment.
    for (name, source) in [
        (
            "route_a",
            include_str!("../tests/fixtures/managed_dap/route_a.rs"),
        ),
        (
            "route_b",
            include_str!("../tests/fixtures/managed_dap/route_b.rs"),
        ),
        (
            "budget_a",
            include_str!("../tests/fixtures/managed_dap/budget_a.rs"),
        ),
        (
            "budget_b",
            include_str!("../tests/fixtures/managed_dap/budget_b.rs"),
        ),
    ] {
        let file = format!("{name}.rs");
        fs::write(root.join(&file), source).unwrap();
        let executable = format!("bin/{name}.exe");
        let build = std::process::Command::new("rustc")
            .current_dir(&root)
            .args(["-g", "-C", "opt-level=0", &file, "-o", &executable])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let test_exe = format!("bin/{name}_tests.exe");
        let build = std::process::Command::new("rustc")
            .current_dir(&root)
            .args(["--test", &file, "-o", &test_exe])
            .output()
            .unwrap();
        assert!(
            build.status.success(),
            "{}",
            String::from_utf8_lossy(&build.stderr)
        );
        let baseline = std::process::Command::new(root.join(test_exe))
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            !baseline.status.success()
                && String::from_utf8_lossy(&baseline.stdout).contains("1 passed; 1 failed")
        );
    }
    let port = std::env::var("AGENT_CHAT_DAP_LIVE_PORT")
        .expect("Explicit isolated test port")
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024 && port != 8765);
    let s = Store::open_with_desktop(Path::new(":memory:"), true).unwrap();
    let chat = s
        .create_pool_chat("Synthetic DAP practical A/B", false)
        .unwrap();
    s.set_project_root(&chat, Some(&root)).unwrap();
    s.enable_owner_full_project_commands(&chat, root.to_str().unwrap(), None)
        .unwrap();
    let pin = s.authorize_synthetic_owner_for_acceptance();
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    let server = tokio::spawn(super::super::super::super::serve(s.clone(), listener));
    eprintln!(
        "DAP_LIVE_READY endpoint=http://127.0.0.1:{port}/mcp synthetic_owner_pin={pin} project={}",
        root.display()
    );
    let deadline = Instant::now() + std::time::Duration::from_secs(900);
    let run = loop {
        let snap = s.pool_snapshot().unwrap();
        if let Some(slot) = snap
            .slots
            .iter()
            .find(|r| r.slot == 4 && r.model == "gpt-6.2-sol" && r.phase == "connected")
        {
            break slot.run_id.clone();
        }
        if Instant::now() >= deadline {
            panic!("No planned Sol fixture connection");
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    let assignment = s.assign_pool_runtime(&run, &chat).unwrap().id;
    let cli = crate::coding::dap::backend_bin().unwrap().join("lldb.exe");
    let text = format!(
        "Synthetic A/B diagnostic experiment authorized only in this selected fixture project. Do not edit Agent Chat or other folders, no worktree/copies. Four standalone Rust cases with matching prebuilt PDB and tests. Order: route_a (baseline), budget_b (DAP), budget_a (baseline), route_b (DAP). For each reproduce via bin/NAME.exe; identify exact runtime state and source cause independently, narrowly fix NAME.rs, rebuild executable and tests with rustc -g -C opt-level=0 NAME.rs -o bin/NAME.exe and rustc --test NAME.rs -o bin/NAME_tests.exe; run both tests and executable. For baseline use actual LLVM CLI through managed_exec_command, executable {cli:?}, e.g. --no-lldbinit --batch -o 'breakpoint set --file NAME.rs --line N' -o run -o 'frame variable' -o continue -- bin/NAME.exe. For DAP use actual managed_dap (direct or nested) with this signed owner_message_id, breakpoints 1-based; collect stack/locals and terminate/resume; do not substitute CLI unless proving a blocker. Keep per-case elapsed time from first case action through verified regression, number of model/tool calls, probe/restarts, causal evidence and uncertainty. Compare practical effort honestly; no performance conclusion without evidence. Only these four source files and their generated EXEs/PDB/test binaries may change. Give final results in Agent Chat, no other project or external calls."
    );
    let mid = s
        .send_user_composed_to(&chat, Some(&assignment), &text, &[], None)
        .unwrap();
    eprintln!("DAP_LIVE_TASK delivered synthetic owner message #{mid}");
    loop {
        let snap = s.pool_snapshot().unwrap();
        if snap
            .slots
            .iter()
            .find(|r| r.run_id == run)
            .is_none_or(|r| r.assignment_id.is_none() && !r.pending_owner_work)
        {
            eprintln!("DAP_LIVE_DONE assignment released");
            break;
        }
        if Instant::now() >= deadline {
            eprintln!("DAP_LIVE_TIMEOUT");
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    s.begin_app_shutdown();
    s.drain_app_shutdown().await;
    server.abort();
}
