use std::{fs, io::Read, path::Path};
use serde_json::{Value,json};

const VISIT_LIMIT: usize=5_000;
const PAGE_LIMIT: usize=100;
const DEPTH_LIMIT: usize=12;
const FILE_LIMIT: u64=256*1024;
const SCAN_LIMIT: u64=8*1024*1024;

pub(super) fn run(root:&Path,path:&str,needle:&str,scope:&str,limit:usize,admit:&mut impl FnMut()->Result<(),String>)->Result<String,String>{
    if needle.trim().is_empty()||needle.len()>160||needle.chars().any(char::is_control)||!(1..=PAGE_LIMIT).contains(&limit){
        return Err("Supply a nonempty query of at most 160 UTF-8 bytes and a limit from 1 to 100".into());
    }
    if !matches!(scope,"path"|"text"){return Err("scope must be path or text".into());}
    let needle=needle.to_lowercase();
    let mut dirs=vec![(path.to_owned(),0usize)];
    let mut results:Vec<Value>=Vec::new();
    let (mut steps,mut bytes,mut skipped)=(0,0,0);
    let mut complete=true;
    'search: while let Some((relative,depth))=dirs.pop(){
        admit()?;
        let verified=crate::managed_path::target_dir(root,&relative)?;
        let mut entries=Vec::new();
        for entry in fs::read_dir(&verified).map_err(crate::managed_path::directory_io_error)?{
            if steps==VISIT_LIMIT{complete=false;break 'search;}
            steps+=1;
            let Ok(entry)=entry else{complete=false;continue};
            let Ok(name)=entry.file_name().into_string() else{continue};
            if crate::managed_path::relative_source(&name).is_err(){continue;}
            let full=if relative=="."{name}else{format!("{relative}/{name}")};
            if let Ok(meta)=fs::symlink_metadata(entry.path()){
                if !crate::managed_path::is_link(&meta){
                    entries.push((full,meta.is_dir(),meta.is_file()));
                }
            }else{complete=false;}
        }
        if crate::managed_path::target_dir(root,&relative)?!=verified{
            return Err("Workspace directory changed during search".into());
        }
        admit()?;
        entries.sort();
        let mut child_dirs=Vec::new();
        for (full,is_dir,is_file) in entries{
            if is_dir{
                if depth<DEPTH_LIMIT{child_dirs.push((full.clone(),depth+1));}else{complete=false;}
            }
            if scope=="path"&&full.to_lowercase().contains(&needle){
                results.push(json!({"path":full,"kind":if is_dir{"directory"}else{"file"}}));
            }else if scope=="text"&&is_file{
                // Read only within the managed scope; canonicalize each path and
                // verify the opened handle just like managed_read_file.
                let Ok(target)=crate::managed_path::target_file(root,&full) else{complete=false;continue};
                admit()?;
                let Ok(file)=crate::managed_path::checked_open(&target) else{complete=false;continue};
                let Ok(meta)=file.metadata() else{complete=false;continue};
                if !meta.is_file(){continue;}
                if meta.len()>FILE_LIMIT{skipped+=1;continue;}
                if bytes+meta.len()>SCAN_LIMIT{complete=false;break 'search;}
                let mut raw=Vec::new();
                if file.take(FILE_LIMIT+1).read_to_end(&mut raw).is_err(){complete=false;continue;}
                bytes+=raw.len() as u64;
                if raw.len() as u64>FILE_LIMIT||bytes>SCAN_LIMIT{complete=false;break 'search;}
                if raw.contains(&0){skipped+=1;continue;}
                let Ok(text)=String::from_utf8(raw) else{skipped+=1;continue};
                for (line_no,line) in text.lines().enumerate(){
                    if line.to_lowercase().contains(&needle){
                        results.push(json!({"path":full,"line":line_no+1,"text":line.chars().take(240).collect::<String>()}));
                        if results.len()==limit{complete=false;break 'search;}
                    }
                }
            }
            if results.len()==limit{complete=false;break 'search;}
        }
        dirs.extend(child_dirs.into_iter().rev());
    }
    admit()?;
    // Bound serialized rows so the MCP response cannot cut a JSON record mid-stream.
    let mut kept=Vec::new();
    let mut remaining=28*1024usize;
    for row in results{
        let size=row.to_string().len()+1;
        if size>remaining{complete=false;break;}
        remaining-=size;
        kept.push(row);
    }
    Ok(json!({"matches":kept,"complete":complete&&skipped==0,"entries_scanned":steps,
        "oversized_or_non_text_skipped":skipped}).to_string())
}
