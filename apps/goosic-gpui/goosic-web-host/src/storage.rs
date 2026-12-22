//! Private web engine directories. Only the host generates staging identities.

use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[cfg(not(target_os = "macos"))]
pub fn exists(base: &Path, id: Uuid) -> bool {
    root(base).is_ok_and(|root| fs::symlink_metadata(root.join(id.to_string())).is_ok())
}

#[cfg(any(not(target_os = "macos"), test))]
pub fn directory(base: &Path, id: Uuid) -> io::Result<PathBuf> {
    let root = root(base)?;
    let path = root.join(id.to_string());
    ensure_private(&path, false)?;
    Ok(path)
}

fn root(base: &Path) -> io::Result<PathBuf> {
    if !base.is_absolute() || base.to_str().is_none() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    fs::create_dir_all(base)?;
    let mut path = base.to_path_buf();
    for component in ["goosic", "gpui-web-profiles"] {
        path.push(component);
        ensure_private(&path, component == "goosic")?;
    }
    Ok(path)
}

fn ensure_private(path: &Path, _shared_parent: bool) -> io::Result<()> {
    let builder = fs::DirBuilder::new();
    #[cfg(unix)]
    let mut builder = builder;
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    if let Err(err) = builder.create(path) {
        if err.kind() != io::ErrorKind::AlreadyExists {
            return Err(err);
        }
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Refuse NTFS junctions as well as ordinary links.
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if !_shared_parent && meta.permissions().mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

#[test]
fn distinct_stores_survive_reopening_without_following_links() {
    let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let guest = goosic_shell_support::bridge::GUEST_PROFILE_ID;
    let other = Uuid::new_v4();
    let first = directory(&base, guest).unwrap();
    assert_ne!(first, directory(&base, other).unwrap());
    assert_eq!(first, directory(&base, guest).unwrap());
    assert!(directory(Path::new("relative"), guest).is_err());
    #[cfg(unix)]
    {
        let alias = Uuid::new_v4();
        std::os::unix::fs::symlink(&first, first.with_file_name(alias.to_string())).unwrap();
        assert!(directory(&base, alias).is_err());
    }
    fs::remove_dir_all(base).unwrap();
}

/// The lock is outside the web engine directory. WebKit can write to its
/// profile briefly after teardown, so abandoned stages are also swept on start.
pub struct Stage {
    root: PathBuf,
    id: Uuid,
    lock: Option<fs::File>,
    promoted: bool,
}

impl Stage {
    pub fn begin(base: &Path) -> io::Result<Self> {
        let root = root(base)?;
        let id = Uuid::new_v4();
        let marker = root.join(format!("pending-{id}.lock"));
        let lock = fs::File::create_new(&marker)?;
        lock.try_lock().map_err(io::Error::from)?;
        // A concurrent startup sweep may have acquired and removed this
        // empty marker before we locked it. Never stage without a visible lock.
        fs::symlink_metadata(marker)?;
        let path = root.join(format!("pending-{id}"));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        // Never adopt a pre-existing directory, even in the event of a collision.
        if let Err(error) = builder.create(path) {
            drop(lock);
            let _ = fs::remove_file(root.join(format!("pending-{id}.lock")));
            return Err(error);
        }
        Ok(Self {
            root,
            id,
            lock: Some(lock),
            promoted: false,
        })
    }

    pub fn id(&self) -> Uuid {
        self.id
    }

    pub fn path(&self) -> PathBuf {
        self.root.join(format!("pending-{}", self.id))
    }

    /// Called only after the engine has closed and Rust accepted the account.
    pub fn promote(mut self) -> io::Result<()> {
        let destination = self.root.join(self.id.to_string());
        let meta = fs::symlink_metadata(self.path())?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        match fs::symlink_metadata(&destination) {
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        fs::rename(self.path(), destination)?;
        self.promoted = true;
        Ok(())
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.promoted {
            // Even on success a web process can recreate its cache during shutdown.
            // Keep a marker so the next sweep can remove that late write.
            let _ = fs::remove_dir_all(self.path());
            return;
        }
        self.lock.take();
        let _ = fs::remove_file(self.root.join(format!("pending-{}.lock", self.id)));
    }
}

fn eraser(root: &Path, id: Uuid) -> PathBuf {
    root.join(format!("erase-{id}"))
}

/// Deletes an account's store. The marker is written first: an engine that has not let go of its
/// files yet, or a crash, leaves something for the next start to finish.
#[cfg(any(not(target_os = "macos"), test))]
pub fn erase(base: &Path, id: Uuid) -> io::Result<()> {
    if id == goosic_shell_support::bridge::GUEST_PROFILE_ID {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let root = root(base)?;
    fs::write(eraser(&root, id), b"")?;
    finish_erasing(&root, id)
}

fn finish_erasing(root: &Path, id: Uuid) -> io::Result<()> {
    let path = root.join(id.to_string());
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => fs::remove_dir_all(path)?,
        Ok(_) => return Err(io::ErrorKind::InvalidInput.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    // An account that came from WinUI is still in WinUI's folder.
    #[cfg(any(windows, test))]
    if let Some(theirs) = root
        .ancestors()
        .nth(2)
        .and_then(|base| crate::former::shared(base, id))
    {
        fs::remove_dir_all(theirs.files)?;
    }
    fs::remove_file(eraser(root, id))
}

/// Ignore live stages and unrelated files. Never follow a symlink to a profile. Returns the
/// abandoned stages it removed, whose stores the Mac's engine keeps itself.
pub fn sweep(base: &Path) -> io::Result<Vec<Uuid>> {
    let root = root(base)?;
    let mut removed = Vec::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|name| name.strip_prefix("erase-"))
            .and_then(|id| Uuid::parse_str(id).ok())
        {
            if entry.file_type()?.is_file() && name.to_str() == Some(&format!("erase-{id}")) {
                let _ = finish_erasing(&root, id);
            }
            continue;
        }
        let Some(raw) = name
            .to_str()
            .and_then(|s| s.strip_prefix("pending-"))
            .and_then(|s| s.strip_suffix(".lock"))
        else {
            continue;
        };
        let Ok(id) = Uuid::parse_str(raw) else {
            continue;
        };
        if raw != id.to_string() || !entry.file_type()?.is_file() {
            continue;
        }
        let Ok(lock) = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(entry.path())
        else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        let path = root.join(format!("pending-{id}"));
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    if meta.file_attributes() & 0x400 != 0 {
                        continue;
                    }
                }
                if fs::remove_dir_all(path).is_err() {
                    continue;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            _ => continue,
        }
        drop(lock);
        let _ = fs::remove_file(entry.path());
        removed.push(id);
    }
    Ok(removed)
}

#[test]
fn an_erased_store_is_gone_and_an_interrupted_one_is_finished_later() {
    let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let (kept, gone, late) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    for id in [kept, gone, late] {
        fs::write(directory(&base, id).unwrap().join("fixture"), b"test").unwrap();
    }
    // This one came from WinUI, whose folder has the sign-in.
    let theirs = base.join("Goosic/WebView2/profiles/EBWebView");
    let theirs = theirs.join(format!("WV2Profile_account-{}", gone.simple()));
    fs::create_dir_all(&theirs).unwrap();
    erase(&base, gone).unwrap();
    assert!(!theirs.exists());
    let root = root(&base).unwrap();
    assert!(!root.join(gone.to_string()).exists());
    fs::write(eraser(&root, late), b"").unwrap();
    assert!(sweep(&base).unwrap().is_empty());
    assert!(!root.join(late.to_string()).exists() && !eraser(&root, late).exists());
    assert!(root.join(kept.to_string()).exists());
    assert!(erase(&base, goosic_shell_support::bridge::GUEST_PROFILE_ID).is_err());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn active_stages_survive_sweep_and_promotion_keeps_only_the_new_store() {
    let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let stage = Stage::begin(&base).unwrap();
    let id = stage.id();
    let path = stage.path();
    fs::write(path.join("fixture"), b"test").unwrap();
    sweep(&base).unwrap();
    assert!(path.exists());
    stage.promote().unwrap();
    assert!(!path.exists());
    let promoted = directory(&base, id).unwrap();
    assert_eq!(fs::read(promoted.join("fixture")).unwrap(), b"test");
    let abandoned = Stage::begin(&base).unwrap();
    let abandoned_path = abandoned.path();
    drop(abandoned);
    assert!(!abandoned_path.exists());
    let unrelated = promoted.with_file_name(format!("pending-{}", Uuid::new_v4()));
    fs::create_dir(&unrelated).unwrap();
    fs::create_dir(&abandoned_path).unwrap();
    sweep(&base).unwrap();
    assert!(!abandoned_path.exists());
    assert!(promoted.exists());
    assert!(unrelated.exists());
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn promotion_never_replaces_an_existing_store() {
    let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let stage = Stage::begin(&base).unwrap();
    let destination = directory(&base, stage.id()).unwrap();
    fs::write(destination.join("fixture"), b"original").unwrap();
    assert!(stage.promote().is_err());
    assert_eq!(fs::read(destination.join("fixture")).unwrap(), b"original");
    fs::remove_dir_all(base).unwrap();
}
