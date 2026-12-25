use super::{Acquired, SingleInstance};
use crate::{
    account::Account,
    outbox::{Error, Result, Store},
};
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT, UI::WindowsAndMessaging::*,
};

pub fn remove() -> Result<()> {
    let Acquired::Held(_instance) =
        SingleInstance::acquire(super::app_id()).map_err(|_| Error::Conflict)?
    else {
        return Err(Error::Conflict);
    };
    let root = super::data_root().ok_or(Error::Storage)?;
    if !root.is_absolute() || root.file_name().is_none_or(|s| s != "Posta") {
        return Err(Error::Storage);
    }
    cleanup(&root, || {
        let title: Vec<_> = "清除 Posta 数据\0".encode_utf16().collect();
        let prompt:Vec<_>="永久删除当前用户的全部 Posta 本机邮件、草稿、附件、设置和邮箱凭据？\n此操作无法撤销。\0".encode_utf16().collect();
        // Both UTF-16 buffers live through the synchronous call. Default to retaining data.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                prompt.as_ptr(),
                title.as_ptr(),
                MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
            ) == IDYES
        }
    })
}

fn exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
            Err(io::Error::other("redirect"))
        }
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn cleanup(root: &Path, confirm: impl FnOnce() -> bool) -> Result<()> {
    if !exists(root)? {
        return Ok(());
    }
    let dirs = ["config", "cache", "cache/preview", "protected"].map(|d| root.join(d));
    for dir in &dirs {
        exists(dir)?;
    }
    let mut paths: Vec<PathBuf> = vec![dirs[0].join("window.json")];
    paths.extend(crate::diagnostics::LOGS.map(|name| dirs[1].join(name)));
    if exists(&dirs[2])? {
        for item in fs::read_dir(&dirs[2])? {
            paths.push(item?.path());
        }
    }
    for suffix in ["-journal", "-shm", "-wal", ""] {
        paths.push(dirs[3].join(format!("mail.sqlite3{suffix}")));
    }
    for path in &paths {
        if exists(path)? && !path.is_file() {
            return Err(Error::Storage);
        }
    }
    let database = dirs[3].join("mail.sqlite3");
    let store = if exists(&database)? {
        // Opening an unrelated SQLite file would otherwise create the application schema in it.
        let existing = rusqlite::Connection::open_with_flags(
            &database,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        let tables:i64=existing.query_row("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('profiles','messages','letters','recipients')",[],|r|r.get(0))?;
        if tables != 4 {
            return Err(Error::Storage);
        }
        drop(existing);
        let db = Store::open(root)?;
        if db.pending_letters()? != 0 || !db.holds()?.is_empty() {
            return Err(Error::Conflict);
        }
        Some(db)
    } else {
        None
    };
    if !confirm() {
        return Err(Error::Conflict);
    }
    if let Some(db) = store {
        for account in Account::load(&db)? {
            if let Some(key) = account.vault
                && !super::vault::remove(&key)
            {
                return Err(Error::Vault);
            }
        }
        db.clean_vault()?;
        db.0.close().map_err(|_| Error::Storage)?;
    }
    for path in paths {
        if exists(&path)? {
            fs::remove_file(path)?;
        }
    }
    for dir in dirs.iter().rev().map(PathBuf::as_path).chain([root]) {
        match fs::remove_dir(dir) {
            Err(e)
                if !matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                ) =>
            {
                return Err(e.into());
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uninstall_requires_confirmation_and_only_removes_owned_files() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("Posta");
        let mut db = Store::open(&root).unwrap();
        let mut draft = crate::outbox::Draft::default();
        draft.content.from = "a@example.org".into();
        draft.content.to = "b@example.org".into();
        draft.content.account = "a".into();
        db.save(&draft, Some(10)).unwrap();
        drop(db);
        assert!(cleanup(&root, || panic!("must handle pending mail first")).is_err());
        let mut db = Store::open(&root).unwrap();
        db.undo(&draft.id).unwrap();
        drop(db);
        let keep = root.join("protected/user.eml");
        fs::write(&keep, b"user").unwrap();
        let cache = root.join("cache");
        fs::create_dir_all(&cache).unwrap();
        let logs = crate::diagnostics::LOGS.map(|name| cache.join(name));
        for path in &logs {
            fs::write(path, b"log").unwrap();
        }
        let other = cache.join("other.jsonl");
        fs::write(&other, b"user").unwrap();
        assert!(cleanup(&root, || false).is_err());
        assert!(logs.iter().all(|path| path.exists()));
        assert!(Store::open(&root).unwrap().draft(&draft.id).is_ok());
        cleanup(&root, || true).unwrap();
        assert!(logs.iter().all(|path| !path.exists()));
        assert_eq!(fs::read(other).unwrap(), b"user");
        assert!(!root.join("protected/mail.sqlite3").exists());
        assert_eq!(fs::read(keep).unwrap(), b"user");
    }
}
