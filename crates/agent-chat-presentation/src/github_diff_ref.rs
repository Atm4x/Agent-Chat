pub struct Pull { pub api: String, pub web: String }
pub fn parse_url(url: &str) -> Result<Pull, String> {
    let path=url.strip_prefix("https://github.com/").ok_or("Only https://github.com/<owner>/<repo>/pull/<number>[.diff] is supported")?;
    let parts=path.split('/').collect::<Vec<_>>();
    let slug=|s:&str| !s.is_empty() && s.len()<=100 && s!="." && s!=".." && s.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'-'|b'_'|b'.'));
    if parts.len()!=4 || !slug(parts[0]) || !slug(parts[1]) || parts[2]!="pull" {return Err("Expected a GitHub pull request or .diff URL".into());}
    let n=parts[3].strip_suffix(".diff").unwrap_or(parts[3]);
    if n.is_empty()||n.len()>12||!n.bytes().all(|b|b.is_ascii_digit())||n.parse::<u64>().ok().filter(|x|*x>0).is_none(){return Err("Invalid pull request number".into());}
    Ok(Pull{api:format!("https://api.github.com/repos/{}/{}/pulls/{n}",parts[0],parts[1]),web:format!("https://github.com/{}/{}/pull/{n}",parts[0],parts[1])})
}
