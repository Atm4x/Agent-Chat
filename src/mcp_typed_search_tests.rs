use super::*;

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn typed_search_pages_large_tree_and_fences_cursor(){
    let (s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("typed-search-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("many")).unwrap();
    for i in 0..5102{fs::write(root.join("many").join(format!("{i:05}.txt")),b"ordinary").unwrap();}
    let mut deep=root.clone();
    for _ in 0..14{deep.push("d");fs::create_dir(&deep).unwrap();}
    fs::write(deep.join("deep.rs"),"before\nМаркер DEEP\nafter\n").unwrap();
    for i in 0..21{
        let mut bytes=vec![b'a';620*1024];
        bytes.extend_from_slice(format!(" MARKER_FILE_{i}\n").as_bytes());
        fs::write(root.join(format!("z{i:02}.rs")),bytes).unwrap();
    }
    fs::create_dir(root.join("ignored")).unwrap();
    fs::write(root.join(".gitignore"),"ignored/\n").unwrap();
    fs::write(root.join("ignored").join("ignored.rs"),"MARKER_IGNORED").unwrap();
    fs::write(root.join("binary.rs"),b"MARKER_BINARY\0").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    let request=with(&base,json!({"query":"маркер|marker_","scope":"text","pattern_mode":"regex",
        "include":["**/*.rs"],"limit":4,"before":1,"after":1}));
    let mut cursor=None;let mut all=Vec::new();let mut first=None;
    loop{
        let mut args=request.clone();
        if let Some(c)=cursor.take(){args["cursor"]=c;}
        let reply=client.call("managed_search_files",args).await;
        assert_eq!(reply["status"],"succeeded","{reply}");
        let page=&reply["search"];
        if first.is_none(){first=page["next_cursor"].as_str().map(str::to_owned);}
        all.extend(page["matches"].as_array().unwrap().iter().cloned());
        if let Some(c)=page["next_cursor"].as_str(){cursor=Some(json!(c));}
        else{assert_eq!(page["complete"],true,"{page}");break;}
        assert!(all.len()<=22);
    }
    assert_eq!(all.len(),22);
    assert_eq!(all.iter().filter(|r|r["path"].as_str().unwrap().contains("deep.rs")).count(),1);
    assert!(all.iter().any(|r|r["byte_column"].as_u64().unwrap()>600*1024&&r["text"].as_str().unwrap().contains("MARKER_FILE")));
    assert!(!all.iter().any(|r|r["path"].as_str().unwrap().contains("ignored/")));
    let paths=all.iter().map(|r|r["path"].as_str().unwrap()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(paths.len(),22);
    // Independent parity oracle, only when rg is installed on this test host.
    // -o prevents the long synthetic lines from creating a huge child response.
    match std::process::Command::new("rg").current_dir(&root)
        .args(["--no-config","--no-require-git","--no-ignore-parent","--no-ignore-global","--no-ignore-exclude","--color","never","--no-heading","-n","-o","-i",
            "--glob","**/*.rs","--glob","!binary.rs","маркер|marker_"]).output(){
        Ok(reference)=>{
            assert!(reference.status.success(),"rg parity reference failed: {}",String::from_utf8_lossy(&reference.stderr));
            let expected=String::from_utf8(reference.stdout).unwrap().lines().map(|row|{
                let mut fields=row.splitn(3,':');
                let path=fields.next().unwrap().replace('\\',"/");
                let path=path.strip_prefix("./").unwrap_or(&path).to_owned();
                let line=fields.next().unwrap().parse::<u64>().unwrap();
                (path,line)
            }).collect::<std::collections::BTreeSet<_>>();
            let actual=all.iter().map(|row|(row["path"].as_str().unwrap().to_owned(),row["line"].as_u64().unwrap()))
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(actual,expected,"same UTF-8 fixture, case flags, explicit globs");
            eprintln!("typed search rg parity: {} exact file/line pairs",actual.len());
        },
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>eprintln!("typed search rg parity unavailable: rg not installed"),
        Err(e)=>panic!("rg parity launch failed: {e}"),
    }
    let first=first.unwrap();
    let wrong=client.call("managed_search_files",with(&request,json!({"query":"different","cursor":first}))).await;
    assert_eq!(wrong["status"],"failed","{wrong}");
    let other_chat=s.create_pool_chat("Synthetic independent search recipient",false).unwrap();
    s.set_project_root(&other_chat,Some(&root)).unwrap();
    let mut other_client=Client::connect_strict(client.url.clone()).await;
    let other=other_client.call("managed_connect",json!({"model":"gpt-6.2-sol","wait_ms":0})).await;
    s.assign_pool_runtime(other["run_id"].as_str().unwrap(),&other_chat).unwrap();
    other_client.call("managed_read_inbox",json!({"wait_ms":0})).await;
    let foreign_args=with(&request,json!({"cursor":first}));
    let foreign=other_client.call("managed_search_files",foreign_args).await;
    assert_eq!(foreign["status"],"failed","{foreign}");
    fs::write(root.join("new.rs"),"MARKER_NEW").unwrap();
    let stale=client.call("managed_search_files",with(&request,json!({"cursor":first}))).await;
    assert_eq!(stale["status"],"failed","{stale}");
    let included=client.call("managed_search_files",with(&base,json!({"query":"MARKER_IGNORED","scope":"text",
        "include":["**/*.rs"],"include_ignored":true}))).await;
    assert_eq!(included["search"]["matches"].as_array().unwrap().len(),1);
    let files=client.call("managed_search_files",with(&base,json!({"query":"MARKER_FILE","scope":"text",
        "mode":"count","include":["**/*.rs"],"case_sensitive":true}))).await;
    assert_eq!(files["search"]["matched_lines_page"],21);
    server.abort();
    // Generated fixture only.
    fs::remove_dir_all(&root).unwrap();
}

#[tokio::test(flavor="multi_thread",worker_threads=3)]
async fn typed_search_literal_regex_globs_context_and_path(){
    let(s,mut client,base,chat,server)=coding_fixture().await;
    let target=crate::project_context::canonical_directory(&std::env::current_dir().unwrap().join("target")).unwrap();
    let root=target.join(format!("typed-search-modes-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.rs"),"before\n😀 A+B [literal]\nafter\n").unwrap();
    fs::write(root.join("b.rs"),"a+b\n").unwrap();
    fs::write(root.join("excluded.rs"),"A+B\n").unwrap();
    fs::write(root.join("a.txt"),"A+B\n").unwrap();
    s.set_project_root(&chat,Some(&root)).unwrap();
    let query=with(&base,json!({"query":"A+B","scope":"text","case_sensitive":true,
        "include":["*.rs"],"exclude":["excluded.rs"],"before":1,"after":1}));
    let literal=client.call("managed_search_files",query.clone()).await;
    assert_eq!(literal["search"]["complete"],true,"{literal}");
    let rows=literal["search"]["matches"].as_array().unwrap();
    assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["path"],"a.rs");assert_eq!(rows[0]["line"],2);
    assert_eq!(rows[0]["byte_column"],6);
    assert_eq!(rows[0]["context_before"],json!(["before"]));
    assert_eq!(rows[0]["context_after"],json!(["after"]));
    let insensitive=client.call("managed_search_files",with(&query,json!({"case_sensitive":false,"mode":"files"}))).await;
    assert_eq!(insensitive["search"]["matches"].as_array().unwrap().len(),2);
    let regex=client.call("managed_search_files",with(&query,json!({"pattern_mode":"regex","query":"[+]B"}))).await;
    assert_eq!(regex["search"]["matches"].as_array().unwrap().len(),1);
    let invalid=client.call("managed_search_files",with(&query,json!({"pattern_mode":"regex","query":"("}))).await;
    assert_eq!(invalid["status"],"failed","{invalid}");
    let empty=client.call("managed_search_files",with(&query,json!({"query":" "}))).await;
    assert_eq!(empty["status"],"failed","{empty}");
    let path=client.call("managed_search_files",with(&base,json!({"query":"a.rs","scope":"path"}))).await;
    assert!(path["search"]["matches"].as_array().unwrap().iter().any(|r|r["path"]=="a.rs"));
    server.abort();
    fs::remove_dir_all(&root).unwrap();
}
