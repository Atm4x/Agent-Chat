//! Explicit, bounded public GitHub PR import. Never runs as a rendering side effect.
use std::time::Duration;

pub use agent_chat_presentation::github_diff_ref::parse_url;

pub async fn fetch(url:&str)->Result<(String,String),String>{
    const MAX:usize=crate::workspace_model::SNAPSHOT_PATCH_BYTES;
    static IMPORTS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
    let _permit=IMPORTS.try_acquire().map_err(|_|"GitHub import busy; retry later")?;
    let pull=parse_url(url)?;
    let client=reqwest::Client::builder().user_agent("AgentChat/0.25 diff-review")
        .redirect(reqwest::redirect::Policy::none()).connect_timeout(Duration::from_secs(5)).timeout(Duration::from_secs(15)).build().map_err(|_|"Could not initialize GitHub HTTPS client")?;
    let mut response=client.get(&pull.api).header("Accept","application/vnd.github.diff").send().await.map_err(|_|"GitHub request failed (network, TLS or timeout)")?;
    match response.status().as_u16(){200=>{},404=>return Err("GitHub repository/PR is missing or not publicly accessible (404)".into()),401|403=>return Err("GitHub denied access or rate limited this anonymous request".into()),429=>return Err("GitHub rate limit (429)".into()),n=>return Err(format!("GitHub diff request returned HTTP {n}"))}
    if response.content_length().is_some_and(|n|n>MAX as u64){return Err("GitHub diff exceeds 2 MiB; request a smaller patch".into());}
    let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await.map_err(|_|"GitHub response read failed")?{if bytes.len()+chunk.len()>MAX{return Err("GitHub diff exceeds 2 MiB".into());}bytes.extend_from_slice(&chunk);}
    let patch=String::from_utf8(bytes).map_err(|_|"GitHub diff is not UTF-8")?;
    Ok((patch,pull.web))
}
#[cfg(test)]mod tests{use super::*;
#[test]fn only_canonical_pr_urls(){let p=parse_url("https://github.com/example-owner/example-repository/pull/42.diff").unwrap();assert_eq!(p.api,"https://api.github.com/repos/example-owner/example-repository/pulls/42");assert_eq!(p.web,"https://github.com/example-owner/example-repository/pull/42");for u in ["http://github.com/a/b/pull/1","https://github.com@localhost/a/b/pull/1","https://github.com/a/../pull/1","https://github.com/a/b/pull/1?x=y","https://github.com/a/b/pull/0","https://github.com/a/b/pull/%31","https://github.com/a/b/pull/1.diff/","https://github.com/a/b/commit/123.diff"]{assert!(parse_url(u).is_err(),"{u}");}}
}
