use super::*;
use crate::{navigation::{target,Target},project_context};
use std::path::{Path,PathBuf};

/// Local navigation is a desktop-user click only. It never gives a worker
/// read/execute access to the named path. Resolve before asking Explorer to
/// select the item, and never shell-open a linked file as a program.
fn absolute_local_path(path:&str)->Result<PathBuf,String> {
    let path=Path::new(path);
    if !path.is_absolute(){return Err("Expected an absolute local path".into());}
    let path=project_context::canonical_existing(path)?;
    if path.to_str().and_then(crate::navigation::code_target).is_none(){
        return Err("Network and device paths are unsupported".into());
    }
    if !path.is_file()&&!path.is_dir(){return Err("Not a regular file or directory".into());}
    Ok(path)
}

pub(super) fn navigate(s:&mut State,url:&str,tx:&mut rune::Tx) {
    let result=(||->Result<(),String>{
        match target(url) {
            Some(Target::Web(u))=>tx.open_url(&u).map_err(|e|e.to_string()),
            Some(Target::Reveal(p))=>tx.reveal_path(absolute_local_path(&p)?).map_err(|e|e.to_string()),
            Some(Target::Relative(p))=>{
                let chat=s.active.as_deref().ok_or("No conversation selected")?;
                let root=s.store.local_navigation_root(chat)?;
                let path=project_context::resolve_relative(&root,&p)?;
                tx.reveal_path(path).map_err(|e|e.to_string())
            }
            Some(Target::Artifact(id))=>{
                let chat=s.active.clone().ok_or("No conversation selected")?;
                // Check exact same-chat immutable bytes, not a path or a guessed filename.
                s.store.chat_artifact_metadata(&chat,&id)?;
                artifacts::reveal_searched_artifact(s,&chat,&id);
                Ok(())
            }
            None=>Err("Unsupported link destination".into()),
        }
    })();
    if let Err(e)=result{s.error=tr(&e).into();}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_navigation_reveals_absolute_path_without_project_and_scopes_relative_path(){
        let dir=std::env::current_dir().unwrap().join("target").join(format!("navigation-{}",uuid::Uuid::new_v4()));
        let root=dir.join("project");
        std::fs::create_dir_all(&root).unwrap();
        let outside=dir.join("outside report.md");
        let inside=root.join("report.md");
        std::fs::write(&outside,b"outside fixture").unwrap();
        std::fs::write(&inside,b"inside fixture").unwrap();
        let outside=project_context::canonical_existing(&outside).unwrap();
        let inside=project_context::canonical_existing(&inside).unwrap();
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        let chat=store.create_pool_chat("Path navigation fixture",false).unwrap();
        let mut state=State::new(store.clone(),"fixture".into());
        state.select(chat.clone());
        assert!(!store.local_project_context(&chat).unwrap().available);
        let mut rt=rune::Runtime::new(state,view,(950.,720.),rune::Env::new(true,1.));
        let link=crate::navigation::code_target(outside.to_str().unwrap()).unwrap();
        rt.update(|s,tx|s.navigate(&link,tx));
        rt.frame(0.016);
        let requests=rt.take_path_requests();
        assert_eq!(requests.len(),1);
        assert_eq!(requests[0].path,outside);
        assert_eq!(requests[0].action.verb(),"reveal_path");
        // Changing the selected project is not needed to reveal an existing absolute path.
        store.set_project_root(&chat,Some(&root)).unwrap();
        rt.update(|s,tx|{s.navigate("report.md",tx);s.navigate(&link,tx);});
        rt.frame(0.016);
        let requests=rt.take_path_requests();
        assert_eq!(requests.iter().map(|r|&r.path).collect::<Vec<_>>(),vec![&inside,&outside]);
        rt.update(|s,tx|{s.navigate("../outside report.md",tx);s.navigate("file://remote/private.txt",tx);s.navigate("missing.md",tx);});
        rt.frame(0.016);
        assert!(rt.take_path_requests().is_empty());
        assert!(!rt.state.error.is_empty());
        drop(rt);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn native_artifact_navigation_is_chat_scoped_and_never_uses_shell(){
        let store=Store::open_with_desktop(Path::new(":memory:"),true).unwrap();
        store.connect("own","Fixture A",None).unwrap();
        store.connect("foreign","Fixture B",None).unwrap();
        let draft=crate::store::ArtifactDraft::new("evidence.txt",b"fixture".to_vec()).unwrap();
        store.send_user_composed_with_artifacts("own",None,"Fixture",&[],None,&[draft]).unwrap();
        let id=store.list_chat_artifacts("own").unwrap()[0].id.clone();
        let mut s=State::new(store.clone(),"fixture".into());
        s.select("foreign".into());
        let mut rt=rune::Runtime::new(s,view,(950.,720.),rune::Env::new(true,1.));
        let link=format!("agent-chat-artifact://{id}");
        rt.update(|s,tx|s.navigate(&link,tx));rt.frame(0.016);
        assert!(!rt.state.error.is_empty());
        assert!(!artifacts::preview_open(&rt.state));
        assert!(rt.take_path_requests().is_empty());
        rt.update(|s,tx|{s.select("own".into());s.error.clear();s.navigate(&link,tx);});
        rt.frame(0.016);
        assert!(rt.state.error.is_empty(),"{}",rt.state.error);
        assert!(artifacts::preview_open(&rt.state));
        assert!(rt.take_path_requests().is_empty());
    }
}
