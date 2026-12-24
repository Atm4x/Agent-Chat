//! Per-user desktop preferences. Chat databases and demo sessions are separate.
use std::{io::{ErrorKind,Read,Write},path::{Path,PathBuf}};

pub(crate) fn default_file() -> Option<PathBuf> {
    #[cfg(target_os="windows")]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).map(|p|p.join("AgentChat"));
    #[cfg(target_os="macos")]
    let base = std::env::var_os("HOME").map(PathBuf::from).map(|p|p.join("Library").join("Application Support").join("AgentChat"));
    #[cfg(not(any(target_os="windows",target_os="macos")))]
    let base=std::env::var_os("XDG_CONFIG_HOME").filter(|p|!p.is_empty()).map(PathBuf::from)
        .or_else(||std::env::var_os("HOME").map(PathBuf::from).map(|p|p.join(".config")))
        .map(|p|p.join("agent-chat"));
    base.filter(|p|p.is_absolute()).map(|p|p.join("ui-language"))
}

pub(crate) fn read(path:&Path)->std::io::Result<Option<String>> {
    let file=match std::fs::File::open(path) {
        Ok(f)=>f,
        Err(e) if e.kind()==ErrorKind::NotFound=>return Ok(None),
        Err(e)=>return Err(e),
    };
    let mut raw=String::new();
    file.take(17).read_to_string(&mut raw)?;
    if raw.len()>16{return Ok(None);}
    Ok(match raw.trim() {
        lang @ ("en"|"ru")=>Some(lang.to_owned()),
        _=>None,
    })
}

pub(crate) fn migrate(path:&Path,language:&str)->std::io::Result<()> {
    if !matches!(language,"en"|"ru"){return Ok(());}
    let parent=path.parent().ok_or_else(||std::io::Error::new(ErrorKind::InvalidInput,"No app settings directory"))?;
    std::fs::create_dir_all(parent)?;
    // Never replace a manual preference written by a different app process.
    let mut file=match std::fs::OpenOptions::new().create_new(true).write(true).open(path){
        Ok(file)=>file,
        Err(e) if e.kind()==ErrorKind::AlreadyExists=>return Ok(()),
        Err(e)=>return Err(e),
    };
    writeln!(file,"{language}")?;
    file.sync_all()
}

pub(crate) fn write(path:&Path,language:&str)->std::io::Result<()> {
    if !matches!(language,"en"|"ru") || !path.is_absolute() {
        return Err(std::io::Error::new(ErrorKind::InvalidInput,"Invalid app language preference"));
    }
    let parent=path.parent().ok_or_else(||std::io::Error::new(ErrorKind::InvalidInput,"No app settings directory"))?;
    std::fs::create_dir_all(parent)?;
    let tmp=parent.join(format!(".lang-{}.tmp",uuid::Uuid::new_v4()));
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let saved=(||{
        writeln!(f,"{language}")?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp,path)
    })();
    if saved.is_err(){let _=std::fs::remove_file(&tmp);}
    saved
}

/// Separate app-level speech preference, not part of chat data.
pub(crate) fn speech_autoload(language_path:&Path)->std::io::Result<bool>{
    let path=language_path.with_file_name("speech-autoload");
    let file=match std::fs::File::open(path){Ok(f)=>f,Err(e) if e.kind()==ErrorKind::NotFound=>return Ok(false),Err(e)=>return Err(e)};
    let mut raw=String::new();file.take(8).read_to_string(&mut raw)?;
    Ok(raw.trim()=="true")
}
pub(crate) fn write_speech_autoload(language_path:&Path,enabled:bool)->std::io::Result<()> {
    if !language_path.is_absolute(){return Err(std::io::Error::new(ErrorKind::InvalidInput,"Invalid desktop preference path"));}
    let path=language_path.with_file_name("speech-autoload");
    let parent=path.parent().ok_or_else(||std::io::Error::new(ErrorKind::InvalidInput,"No app settings directory"))?;
    std::fs::create_dir_all(parent)?;
    let tmp=parent.join(format!(".speech-{}.tmp",uuid::Uuid::new_v4()));
    let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(&tmp)?;
    let result=(||{writeln!(f,"{enabled}")?;f.sync_all()?;drop(f);std::fs::rename(&tmp,path)})();
    if result.is_err(){let _=std::fs::remove_file(&tmp);}result
}

pub(crate) fn system_language() -> &'static str {
    #[cfg(target_os="windows")]
    {
        #[link(name="kernel32")]
        unsafe extern "system" {fn GetUserDefaultLocaleName(out:*mut u16,count:i32)->i32;}
        let mut locale=[0u16;85];
        // The buffer matches Windows LOCALE_NAME_MAX_LENGTH and includes the NUL.
        let len=unsafe{GetUserDefaultLocaleName(locale.as_mut_ptr(),locale.len() as i32)};
        if (2..=locale.len() as i32).contains(&len) {
            return language_for_locale(&String::from_utf16_lossy(&locale[..(len-1) as usize]));
        }
    }
    for key in ["LC_ALL","LC_MESSAGES","LANG"] {
        if let Ok(value)=std::env::var(key) && !value.trim().is_empty(){return language_for_locale(&value);}
    }
    "en"
}

fn language_for_locale(locale:&str)->&'static str {
    if locale.trim().split(['-','_','.','@']).next().is_some_and(|s|s.eq_ignore_ascii_case("ru")){"ru"}else{"en"}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locale_uses_primary_subtag_only() {
        for ru in ["ru-RU","RU","ru_RU.UTF-8","ru@x"] {assert_eq!(language_for_locale(ru),"ru");}
        for en in ["en-RU","ruined","C",""] {assert_eq!(language_for_locale(en),"en");}
    }
}
