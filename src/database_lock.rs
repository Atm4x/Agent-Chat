use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

/// The file stays in place. Removing it would let other processes lock a different inode.
pub fn acquire(database: &Path) -> io::Result<Option<File>> {
    if database == Path::new(":memory:") {
        return Ok(None);
    }
    let canonical = if database.exists() {
        database.canonicalize()?
    } else {
        let parent = database
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        parent.canonicalize()?.join(
            database
                .file_name()
                .ok_or_else(|| io::Error::other("Invalid database path"))?,
        )
    };
    let mut name = canonical.into_os_string();
    name.push(".agent-chat.lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .open(name)?;
    file.try_lock().map_err(|e| {
        io::Error::other(format!(
            "Agent Chat database already open or unavailable: {e}"
        ))
    })?;
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_one_live_owner_can_open_a_database_path() {
        let p = std::env::temp_dir().join(format!("agent-chat-lock-test-{}", uuid::Uuid::new_v4()));
        let mut file_name = p.clone().into_os_string();
        file_name.push(".agent-chat.lock");
        let a = super::acquire(&p).unwrap();
        assert!(super::acquire(&p).is_err());
        drop(a);
        drop(super::acquire(&p).unwrap());
        std::fs::remove_file(file_name).unwrap();
    }
}
