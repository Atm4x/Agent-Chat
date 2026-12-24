// Build-time Windows icon resource. No generated resource in the source tree.
use std::{env,path::{Path,PathBuf},process::Command};

fn sdk_rc()->Option<PathBuf>{
    let kits=PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let mut versions=std::fs::read_dir(kits).ok()?.filter_map(|e|e.ok()).collect::<Vec<_>>();
    versions.sort_by_key(|e|e.file_name());
    versions.into_iter().rev().map(|e|e.path().join("x64/rc.exe")).find(|p|p.is_file())
}
fn main(){
    println!("cargo:rerun-if-changed=assets/agent-chat.ico");
    println!("cargo:rerun-if-changed=assets/agent-chat.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref()!=Ok("windows"){return;}
    let out=PathBuf::from(env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("agent-chat.res");
    let candidates=[Some(PathBuf::from("rc.exe")),sdk_rc(),Some(PathBuf::from("llvm-rc.exe"))];
    let mut failures=Vec::new();
    for rc in candidates.into_iter().flatten(){
        let result=Command::new(&rc).current_dir(Path::new("assets")).arg("/nologo").arg("/fo").arg(&out).arg("agent-chat.rc").output();
        match result{
            Ok(v) if v.status.success()=>{
                assert!(out.is_file(),"resource compiler did not create its output");
                println!("cargo:rustc-link-arg-bins={}",out.display());return;
            }
            Ok(v)=>failures.push(format!("{}: {}",rc.display(),String::from_utf8_lossy(&v.stderr))),
            Err(e)=>failures.push(format!("{}: {e}",rc.display())),
        }
    }
    panic!("Could not compile Agent Chat Windows icon resource: {}",failures.join("; "));
}
