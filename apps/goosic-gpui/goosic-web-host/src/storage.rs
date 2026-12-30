//! Private web engine directories. Only the host generates staging identities.

use std::{
    fs, io,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The system's folder for an app's local data, which holds every profile store. A debug build
/// takes another from `GOOSIC_TEST_DATA_DIR`, so tests that start the host leave alone the
/// sign-ins of whoever runs them; Windows offers no variable of its own for that. A release build
/// never looks at it.
pub fn base() -> Option<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("GOOSIC_TEST_DATA_DIR") {
        return Some(folder.into());
    }
    dirs::data_local_dir()
}

#[cfg(any(windows, target_os = "freebsd", test))]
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

/// Open an established store untouched, or adopt its UUID's earlier GTK jar atomically.
/// No destination directory is created before a legacy copy has succeeded.
#[cfg(target_os = "linux")]
pub fn directory_with_legacy(base: &Path, id: Uuid, folders: &[PathBuf]) -> io::Result<PathBuf> {
    migrate_with(base, id, folders, crate::former::copy_jar)
}

#[cfg(target_os = "linux")]
fn migrate_with(
    base: &Path,
    id: Uuid,
    folders: &[PathBuf],
    copy: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let path = root(base)?.join(id.to_string());
    match fs::symlink_metadata(&path) {
        Ok(_) => {
            validate_private(&path, false)?;
            return Ok(path);
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    let Some(legacy) = crate::former::legacy_jar(folders, id)? else {
        return directory(base, id);
    };
    // A random, locked Stage is invisible to ordinary profile opens and the existing startup
    // sweep recovers a process interrupted during copying. The immutable source is untouched.
    let stage = Stage::begin(base)?;
    copy(&legacy, &stage.path())?;
    stage.promote_adoption(id)?;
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
    validate_private(path, _shared_parent)
}

fn validate_private(path: &Path, _shared_parent: bool) -> io::Result<()> {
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

    /// Publish a copied legacy jar to the original profile UUID. Unlike normal sign-in (which
    /// generates a new UUID), this targets a known account, so the no-clobber check must be
    /// part of the kernel operation: prechecking and calling ordinary rename can replace an
    /// existing empty directory created by another process.
    #[cfg(target_os = "linux")]
    fn promote_adoption(mut self, id: Uuid) -> io::Result<()> {
        let from = self.path();
        validate_private(&from, false)?;
        fs::File::open(&from)?.sync_all()?;
        let destination = self.root.join(id.to_string());
        rename_profile_noreplace(&from, &destination)?;
        self.promoted = true;
        // If the directory sync fails, report failure without deleting the published store.
        fs::File::open(&self.root)?.sync_all()
    }

    /// Called only after the engine's view has closed and Rust accepted the account. The engine's
    /// processes may still have files open, which Windows refuses to rename the folder of, so a
    /// failure leaves the stage as it was, to be tried again.
    pub fn promote(&mut self) -> io::Result<()> {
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

/// Linux guarantees that RENAME_NOREPLACE will never clobber an existing name, including an
/// empty directory or symlink. If the kernel/filesystem rejects it, fail closed; do not fall
/// back to a racy ordinary rename.
#[cfg(target_os = "linux")]
fn rename_profile_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from =
        CString::new(from.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    let to = CString::new(to.as_os_str().as_bytes()).map_err(|_| io::ErrorKind::InvalidInput)?;
    // Both paths point to live NUL-terminated buffers. The destination is never replaced.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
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
    let mut stage = Stage::begin(&base).unwrap();
    let id = stage.id();
    let path = stage.path();
    fs::write(path.join("fixture"), b"test").unwrap();
    sweep(&base).unwrap();
    assert!(path.exists());
    stage.promote().unwrap();
    drop(stage);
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
    let mut stage = Stage::begin(&base).unwrap();
    let destination = directory(&base, stage.id()).unwrap();
    fs::write(destination.join("fixture"), b"original").unwrap();
    assert!(stage.promote().is_err());
    assert_eq!(fs::read(destination.join("fixture")).unwrap(), b"original");
    fs::remove_dir_all(base).unwrap();
}

#[cfg(all(test, target_os = "linux"))]
mod migration_tests {
    use super::*;
    use crate::former::COOKIES;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    fn fixture(base: &Path, id: Uuid, data: &[u8]) -> PathBuf {
        let path = base.join(id.to_string().to_uppercase()).join("data");
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join(COOKIES), data).unwrap();
        fs::write(path.join("cookies.sqlite-wal"), b"synthetic WAL").unwrap();
        path
    }

    #[test]
    fn failed_copy_stays_unpublished_and_retries_the_same_profile() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4();
        let other_id = Uuid::new_v4();
        let sources = [base.join("fake-flatpak")];
        let old = fixture(&sources[0], id, b"synthetic A");
        let other = fixture(&sources[0], other_id, b"synthetic B");
        let existing_b = directory(&base, other_id).unwrap();
        fs::write(existing_b.join(COOKIES), b"established B").unwrap();

        // Inject an error after the stage acquired a partial private file.
        let failed = migrate_with(&base, id, &sources, |_, stage| {
            fs::write(stage.join("cookies.sqlite-wal"), b"partial file")?;
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(!exists(&base, id));
        for entry in fs::read_dir(root(&base).unwrap()).unwrap() {
            let entry = entry.unwrap();
            assert!(!entry.file_type().unwrap().is_dir() || entry.path() == existing_b);
        }
        // retry UUID A rather than opening a blank private store.
        let adopted = directory_with_legacy(&base, id, &sources).unwrap();
        assert_eq!(adopted.file_name().unwrap(), id.to_string().as_str());
        assert_eq!(fs::read(adopted.join(COOKIES)).unwrap(), b"synthetic A");
        assert_eq!(
            fs::read(adopted.join("cookies.sqlite-wal")).unwrap(),
            b"synthetic WAL"
        );
        assert_eq!(
            fs::metadata(&adopted).unwrap().permissions().mode() & 0o077,
            0
        );
        assert_eq!(
            fs::metadata(adopted.join(COOKIES))
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
        assert_eq!(fs::read(old.join(COOKIES)).unwrap(), b"synthetic A");
        assert_eq!(fs::read(other.join(COOKIES)).unwrap(), b"synthetic B");
        assert_eq!(
            fs::read(old.join("cookies.sqlite-wal")).unwrap(),
            b"synthetic WAL"
        );
        assert_eq!(
            fs::read(existing_b.join(COOKIES)).unwrap(),
            b"established B"
        );
        dir_unchanged(&base, other_id, &sources, &existing_b);
        fs::remove_dir_all(base).unwrap();
    }

    fn dir_unchanged(base: &Path, id: Uuid, sources: &[PathBuf], existing: &Path) {
        let before = fs::metadata(existing).unwrap().ino();
        let restored = migrate_with(base, id, sources, |_, _| {
            panic!("existing stores must not migrate")
        })
        .unwrap();
        assert_eq!(restored, existing);
        assert_eq!(fs::metadata(restored).unwrap().ino(), before);
    }

    #[test]
    fn directory_publish_never_clobbers_even_a_racing_empty_destination() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let sources = [base.join("fake-flatpak")];
        for populated in [false, true] {
            let id = Uuid::new_v4();
            fixture(&sources[0], id, b"legacy fixture");
            let mut established = None;
            let outcome = migrate_with(&base, id, &sources, |legacy, stage| {
                crate::former::copy_jar(legacy, stage)?;
                // Race with the actual publish, after the initial absence check.
                let destination = directory(&base, id)?;
                if populated {
                    fs::write(destination.join(COOKIES), b"existing fixture")?;
                }
                established = Some((destination.clone(), fs::metadata(destination)?.ino()));
                Ok(())
            });
            assert_eq!(outcome.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
            let (path, inode) = established.unwrap();
            assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
            assert!(!path.join("cookies.sqlite-wal").exists());
            if populated {
                assert_eq!(fs::read(path.join(COOKIES)).unwrap(), b"existing fixture");
            } else {
                assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
            }
            dir_unchanged(&base, id, &sources, &path);
        }
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn interrupted_stage_is_swept_without_publishing_or_deleting_the_source() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4();
        let sources = [base.join("fake-flatpak")];
        let old = fixture(&sources[0], id, b"legacy fixture");
        let mut abandoned = Stage::begin(&base).unwrap();
        let nonce = abandoned.id();
        let staged_path = abandoned.path();
        crate::former::copy_jar(&old.join(COOKIES), &staged_path).unwrap();
        // Simulate a process exit at the copy/publish boundary: its lock is released but its
        // files survive. Drop is deliberately bypassed so sweep has the actual work to do.
        drop(abandoned.lock.take());
        std::mem::forget(abandoned);
        assert!(!exists(&base, id));
        assert_eq!(sweep(&base).unwrap(), [nonce]);
        assert!(!staged_path.exists());
        assert_eq!(fs::read(old.join(COOKIES)).unwrap(), b"legacy fixture");
        let restored = directory_with_legacy(&base, id, &sources).unwrap();
        assert_eq!(fs::read(restored.join(COOKIES)).unwrap(), b"legacy fixture");
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn absent_legacy_is_distinct_from_an_invalid_jar_or_sidecar() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let sources = [base.join("fake-flatpak")];
        let absent = Uuid::new_v4();
        assert!(directory_with_legacy(&base, absent, &sources)
            .unwrap()
            .is_dir());

        let id = Uuid::new_v4();
        let path = fixture(&sources[0], id, b"legacy fixture");
        let wal = path.join("cookies.sqlite-wal");
        fs::remove_file(&wal).unwrap();
        fs::create_dir(&wal).unwrap(); // deterministic failed sidecar; not silently omitted.
        assert!(directory_with_legacy(&base, id, &sources).is_err());
        assert!(!exists(&base, id));
        fs::remove_dir(&wal).unwrap();
        fs::write(&wal, b"repaired fixture").unwrap();
        let jar = path.join(COOKIES);
        fs::remove_file(&jar).unwrap(); // an orphaned sidecar is not a new account.
        assert!(directory_with_legacy(&base, id, &sources).is_err());
        assert!(!exists(&base, id));
        fs::write(&jar, b"restored fixture").unwrap();
        assert!(directory_with_legacy(&base, id, &sources).is_ok());

        let aliased = Uuid::new_v4();
        std::os::unix::fs::symlink(
            path.parent().unwrap(),
            sources[0].join(aliased.to_string().to_uppercase()),
        )
        .unwrap();
        assert!(directory_with_legacy(&base, aliased, &sources).is_err());
        assert!(!exists(&base, aliased));
        fs::remove_dir_all(base).unwrap();
    }
}
