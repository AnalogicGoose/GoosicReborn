//! The Listen Later lists on disk, one for each canonical WebView profile UUID. They keep the folder
//! name of the Listening ListenLater they grew from. All of their I/O runs serially on the app thread, never through the queued settings writer.
use goosic_shell_support::listen_later::{ListenLater, MAX_BYTES};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

#[derive(Debug)]
pub enum EditError {
    Read(io::Error),
    Rejected(&'static str),
    Write(io::Error),
}

/// Construct only after a successful lock. Unix flock belongs to the open file
/// description; a forked child may briefly retain it even after this File closes.
#[derive(Debug)]
struct InboxLock(fs::File);
impl Drop for InboxLock {
    fn drop(&mut self) {
        // Explicitly relinquish ownership; never unlink the lock path.
        let _ = self.0.unlock();
    }
}

pub struct Store(PathBuf);
impl Store {
    pub fn profile(id: Uuid) -> Option<Self> {
        let folder = crate::paths::settings_folder()?.join("listening-inbox");
        folder.is_absolute().then(|| Self::at(&folder, id))
    }
    pub(crate) fn at(folder: &Path, id: Uuid) -> Self {
        Self(folder.join(format!("{id}.json")))
    }
    pub fn load(&self) -> io::Result<ListenLater> {
        let _held = self.lock_folder()?;
        self.load_locked()
    }
    fn load_locked(&self) -> io::Result<ListenLater> {
        self.remove_crash_fragments()?;
        let Some(file) = open_inbox(&self.0)? else {
            return Ok(ListenLater::default());
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        ListenLater::decode(&bytes)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown or invalid inbox"))
    }
    /// Hold one lock for the entire read/modify/commit transaction. The dialog
    /// may not publish a pre-erase snapshot or overwrite another copy's edit.
    pub fn edit(
        &self,
        edit: impl FnOnce(&mut ListenLater) -> Result<(), &'static str>,
    ) -> Result<ListenLater, EditError> {
        let _held = self.lock_folder().map_err(EditError::Read)?;
        let mut next = self.load_locked().map_err(EditError::Read)?;
        edit(&mut next).map_err(EditError::Rejected)?;
        self.save_locked(&next).map_err(EditError::Write)?;
        Ok(next)
    }
    fn save_locked(&self, inbox: &ListenLater) -> io::Result<()> {
        let bytes = inbox.encode();
        if ListenLater::decode(&bytes).is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inbox exceeds bounds",
            ));
        }
        if let Some(parent) = self.0.parent() {
            fs::create_dir_all(parent)?;
        }
        let partial = self.0.with_extension(format!("{}.partial", Uuid::new_v4()));
        let result = (|| {
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&partial)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&partial, &self.0)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&partial);
        }
        result
    }
    /// One empty folder-wide lock for every operation on the lists, not one per profile.
    /// Normal Goosic runs one copy, but a second Mac/development copy can share the same folder.
    /// Do not interpret its live temporary write as a crash fragment. Never unlink this lock,
    /// because another process could then acquire a lock on a new inode.
    fn lock_folder(&self) -> io::Result<InboxLock> {
        let folder = self
            .0
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "inbox folder missing"))?;
        match fs::symlink_metadata(folder) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir_all(folder)?,
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(folder)?;
        if !metadata.file_type().is_dir() || !plain(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid inbox folder",
            ));
        }
        let path = folder.join(".inbox-write.lock");
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = match options.open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(&path)?;
                if !metadata.file_type().is_file() || !plain(&metadata) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "invalid inbox lock",
                    ));
                }
                fs::OpenOptions::new().write(true).open(path)?
            }
            Err(error) => return Err(error),
        };
        match file.try_lock() {
            Ok(()) => Ok(InboxLock(file)),
            Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "another Goosic copy is using the local inbox",
            )),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }

    /// A process interrupted before the atomic rename may leave a private note in a partial.
    /// Every operation holds the folder lock. Only remove the exact filenames
    /// that save could have produced for this profile; never follow links or recurse.
    fn remove_crash_fragments(&self) -> io::Result<()> {
        let folder = self
            .0
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "inbox folder missing"))?;
        let profile = self
            .0
            .file_stem()
            .and_then(|stem| stem.to_str())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "inbox profile missing"))?;
        let prefix = format!("{profile}.");
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut first_error = None;
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            let name = entry.file_name();
            let id = name
                .to_str()
                .and_then(|name| name.strip_prefix(&prefix)?.strip_suffix(".partial"));
            if !id.is_some_and(|id| Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id)) {
                continue;
            }
            if let Err(error) = fs::remove_file(entry.path()) {
                if error.kind() != io::ErrorKind::NotFound {
                    first_error.get_or_insert(error);
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Never queued. A successful erase cannot be interleaved with an older in-progress edit.
    /// Contention fails explicitly; local locking is not cross-process identity revocation.
    /// Remove this profile's interrupted saves even if the canonical file never existed or its
    /// removal failed. Report either failure so the privacy guarantee is not silently broken.
    pub fn erase(&self) -> io::Result<()> {
        let _held = self.lock_folder()?;
        let canonical = match fs::remove_file(&self.0) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => self.save_locked(&ListenLater::default()),
        };
        let fragments = self.remove_crash_fragments();
        canonical.and(fragments)
    }
}

/// Windows junctions and other reparse points are also aliases, even when the type reports a
/// regular file or directory.
fn plain(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return false;
        }
    }
    !metadata.file_type().is_symlink()
}

fn check_inbox_file(metadata: &fs::Metadata) -> io::Result<()> {
    if metadata.file_type().is_file() && plain(metadata) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "inbox path is not a regular file",
        ))
    }
}

/// Reject aliases before opening and verify the opened handle, not just the name, before reading.
/// This guards accidental local filesystem aliases and ordinary replacement races. The app's
/// settings directory belongs to the user; these checks are not a sandbox against a hostile
/// process concurrently rewriting paths in that directory.
fn open_inbox(path: &Path) -> io::Result<Option<fs::File>> {
    let before = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    check_inbox_file(&before)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        // CreateFileW's documented flag opens a final reparse point rather than its target.
        // The handle metadata check below then rejects the reparse point itself.
        use std::os::windows::fs::OpenOptionsExt;
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    let after = fs::symlink_metadata(path)?;
    check_inbox_file(&opened)?;
    check_inbox_file(&after)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let identity = |m: &fs::Metadata| (m.dev(), m.ino());
        if identity(&before) != identity(&opened) || identity(&after) != identity(&opened) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "inbox file changed while opening",
            ));
        }
    }
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_shell_support::listen_later::Item;
    fn crash_fragment(store: &Store) -> PathBuf {
        store
            .0
            .with_extension(format!("{}.partial", Uuid::new_v4()))
    }

    #[test]
    fn load_discards_only_canonical_fragments_for_the_active_profile() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-crash-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store::at(&dir, Uuid::new_v4());
        let stale = crash_fragment(&a);
        let other = crash_fragment(&b);
        let unrelated = a.0.with_extension("not-a-uuid.partial");
        let ordinary = dir.join("unrelated.partial");
        for path in [&stale, &other, &unrelated, &ordinary] {
            fs::write(path, "Synthetic private note").unwrap();
        }
        let result = a.load();
        let removed = !stale.exists();
        let preserved = [&other, &unrelated, &ordinary]
            .iter()
            .all(|path| path.exists());
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.unwrap().items().is_empty());
        assert!(removed);
        assert!(preserved);
    }

    #[test]
    fn erase_cleans_orphan_fragments_even_when_the_main_file_is_absent() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-erase-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store::at(&dir, Uuid::new_v4());
        let stale = crash_fragment(&a);
        let untouched = crash_fragment(&b);
        fs::write(&stale, "Synthetic stale note").unwrap();
        fs::write(&untouched, "Synthetic other profile note").unwrap();
        let result = a.erase();
        let removed = !stale.exists();
        let preserved = fs::read_to_string(&untouched).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        result.unwrap();
        assert!(removed);
        assert_eq!(preserved, "Synthetic other profile note");
    }

    #[cfg(unix)]
    #[test]
    fn a_fragment_symlink_is_unlinked_not_traversed() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("goosic-inbox-link-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store::at(&dir, Uuid::new_v4());
        let stale = crash_fragment(&a);
        fs::write(&b.0, "Synthetic other profile note").unwrap();
        symlink(&b.0, &stale).unwrap();
        let result = a.erase();
        let unlinked = fs::symlink_metadata(&stale).is_err();
        let preserved = fs::read_to_string(&b.0).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        result.unwrap();
        assert!(unlinked);
        assert_eq!(preserved, "Synthetic other profile note");
    }

    #[test]
    fn a_fragment_directory_is_never_recursively_deleted_and_failure_is_reported() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-dir-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        let stale = crash_fragment(&a);
        fs::create_dir(&stale).unwrap();
        let nested = stale.join("unrelated");
        fs::write(&nested, "Synthetic unrelated content").unwrap();
        fs::write(&a.0, "Synthetic canonical note").unwrap();
        let result = a.erase();
        let canonical_removed = !a.0.exists();
        let preserved = fs::read_to_string(&nested).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert!(canonical_removed);
        assert_eq!(preserved, "Synthetic unrelated content");
    }

    #[test]
    fn a_second_copy_cannot_unlink_a_live_partial_or_overwrite_the_inbox() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-lock-{}", Uuid::new_v4()));
        let a = Store::at(&dir, Uuid::new_v4());
        let held = a.lock_folder().unwrap();
        let stale = crash_fragment(&a);
        fs::write(&stale, "Synthetic active write").unwrap();
        let other = Store(a.0.clone());
        assert_eq!(other.load().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(matches!(
            other.edit(|_| panic!("locked edit must not run")),
            Err(EditError::Read(error)) if error.kind() == io::ErrorKind::WouldBlock
        ));
        assert_eq!(other.erase().unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert_eq!(
            fs::read_to_string(&stale).unwrap(),
            "Synthetic active write"
        );
        drop(held);
        other.erase().unwrap();
        assert!(!stale.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn inbox_lock_releases_even_if_a_duplicate_descriptor_outlives_the_owner() {
        let dir =
            std::env::temp_dir().join(format!("goosic-inbox-lock-duplicate-{}", Uuid::new_v4()));
        let store = Store::at(&dir, Uuid::new_v4());
        let held = store.lock_folder().unwrap();
        // Like a forked child before exec, this duplicate shares the same open file
        // description. Keep it alive across the owning operation's completion.
        let inherited = held.0.try_clone().unwrap();
        let before = store.lock_folder().unwrap_err().kind();
        let still_held = store.lock_folder().unwrap_err().kind();
        drop(held);
        let reacquired = store.lock_folder();
        let lock_file_kept = dir.join(".inbox-write.lock").is_file();
        let released = reacquired.is_ok();
        drop(reacquired);
        drop(inherited);
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(before, io::ErrorKind::WouldBlock);
        assert_eq!(still_held, io::ErrorKind::WouldBlock);
        assert!(lock_file_kept);
        assert!(
            released,
            "a duplicate descriptor must not keep an ended operation locked"
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_untrusted_lock_symlink_is_not_opened() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("goosic-inbox-lock-link-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        let other = dir.join("unrelated");
        fs::write(&other, "Synthetic unrelated file").unwrap();
        symlink(&other, dir.join(".inbox-write.lock")).unwrap();
        let result = a.erase();
        let preserved = fs::read_to_string(&other).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
        assert_eq!(preserved, "Synthetic unrelated file");
    }

    #[cfg(unix)]
    #[test]
    fn a_canonical_symlink_never_reads_another_profiles_inbox() {
        use std::os::unix::fs::symlink;
        let dir =
            std::env::temp_dir().join(format!("goosic-inbox-canonical-link-{}", Uuid::new_v4()));
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store::at(&dir, Uuid::new_v4());
        let mut inbox = ListenLater::default();
        inbox
            .save(
                Item::from_link(
                    "https://music.youtube.com/watch?v=0123abcd_-X",
                    "Synthetic profile B",
                    "Synthetic private note",
                )
                .unwrap(),
            )
            .unwrap();
        b.edit(|next| {
            *next = inbox.clone();
            Ok(())
        })
        .unwrap();
        symlink(&b.0, &a.0).unwrap();
        let result = a.load();
        let intact = b.load().unwrap() == inbox;
        let link_intact = fs::symlink_metadata(&a.0).unwrap().file_type().is_symlink();
        fs::remove_dir_all(&dir).unwrap();
        assert!(
            result.is_err(),
            "profile A must not read B through a file alias"
        );
        assert!(intact && link_intact);
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_canonical_symlink_is_not_mistaken_for_an_empty_inbox() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("goosic-inbox-dangling-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let a = Store::at(&dir, Uuid::new_v4());
        symlink(dir.join("missing"), &a.0).unwrap();
        let result = a.load();
        fs::remove_dir_all(&dir).unwrap();
        assert!(result.is_err());
    }

    #[test]
    fn a_nonregular_canonical_entry_is_rejected_before_reading() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-not-file-{}", Uuid::new_v4()));
        let a = Store::at(&dir, Uuid::new_v4());
        fs::create_dir_all(&a.0).unwrap();
        let result = a.load();
        let intact = a.0.is_dir();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(intact);
    }

    #[cfg(unix)]
    #[test]
    fn an_app_managed_inbox_directory_link_is_refused_without_writing_through_it() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("goosic-inbox-folder-link-{}", Uuid::new_v4()));
        let folder = root.join("listening-inbox");
        let outside = root.join("unrelated");
        fs::create_dir_all(&outside).unwrap();
        let id = Uuid::new_v4();
        let mut inbox = ListenLater::default();
        inbox
            .save(
                Item::from_link(
                    "https://music.youtube.com/watch?v=0123abcd_-X",
                    "Synthetic unrelated document",
                    "Synthetic private note",
                )
                .unwrap(),
            )
            .unwrap();
        let target = Store::at(&outside, id);
        fs::write(&target.0, inbox.encode()).unwrap();
        symlink(&outside, &folder).unwrap();
        let result = Store::at(&folder, id).load();
        let untouched = fs::read(&target.0).unwrap() == inbox.encode();
        let no_lock = !outside.join(".inbox-write.lock").exists();
        fs::remove_dir_all(&root).unwrap();
        assert!(result.is_err());
        assert!(untouched && no_lock);
    }

    fn bookmark(link: &str, label: &str) -> Item {
        Item::from_link(link, label, "Synthetic note").unwrap()
    }

    #[test]
    fn erase_cannot_succeed_between_read_and_commit_of_an_edit() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-edit-erase-{}", Uuid::new_v4()));
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store(a.0.clone());
        a.edit(|inbox| {
            inbox.save(bookmark(
                "https://music.youtube.com/watch?v=0123abcd_-X",
                "Old",
            ))
        })
        .unwrap();
        let mut erased_during_edit = None;
        let edited = a
            .edit(|inbox| {
                erased_during_edit = Some(b.erase());
                inbox.save(bookmark(
                    "https://music.youtube.com/watch?v=0123abcd_-Y",
                    "New",
                ))
            })
            .unwrap();
        let during = erased_during_edit.unwrap();
        let after_edit = b.load().unwrap();
        b.erase().unwrap();
        let empty = a.load().unwrap().items().is_empty();
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(
            during.unwrap_err().kind(),
            io::ErrorKind::WouldBlock,
            "an acknowledged erase must never be followed by an older save restoring notes"
        );
        assert_eq!(edited, after_edit);
        assert!(empty);
    }

    #[test]
    fn contending_edits_cannot_silently_drop_a_note() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-edit-race-{}", Uuid::new_v4()));
        let a = Store::at(&dir, Uuid::new_v4());
        let b = Store(a.0.clone());
        let mut other = None;
        a.edit(|inbox| {
            other = Some(b.edit(|inbox| {
                inbox.save(bookmark(
                    "https://music.youtube.com/watch?v=0123abcd_-Y",
                    "B",
                ))
            }));
            inbox.save(bookmark(
                "https://music.youtube.com/watch?v=0123abcd_-X",
                "A",
            ))
        })
        .unwrap();
        let during = other.unwrap();
        let before_retry = b.load().unwrap();
        let after_retry = b
            .edit(|inbox| {
                inbox.save(bookmark(
                    "https://music.youtube.com/watch?v=0123abcd_-Y",
                    "B",
                ))
            })
            .unwrap();
        let saved = a.load().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            matches!(&during, Err(EditError::Read(error)) if error.kind() == io::ErrorKind::WouldBlock),
            "a competing change must fail explicitly, not be silently lost: {during:?}"
        );
        assert_eq!(before_retry.items().len(), 1);
        assert_eq!(after_retry.items().len(), 2);
        assert_eq!(saved, after_retry);
    }

    #[test]
    fn rejected_edit_does_not_write_any_changes() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-edit-reject-{}", Uuid::new_v4()));
        let store = Store::at(&dir, Uuid::new_v4());
        let before = store
            .edit(|inbox| {
                inbox.save(bookmark(
                    "https://music.youtube.com/watch?v=0123abcd_-X",
                    "Before",
                ))
            })
            .unwrap();
        let result = store.edit(|inbox| {
            inbox.remove("https://music.youtube.com/watch?v=0123abcd_-X");
            Err("Synthetic rejection")
        });
        let after = store.load().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(matches!(
            result,
            Err(EditError::Rejected("Synthetic rejection"))
        ));
        assert_eq!(before, after);
    }

    #[test]
    fn stores_are_separate_and_removal_is_immediate() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-{}", Uuid::new_v4()));
        let (a, b) = (
            Store::at(&dir, Uuid::new_v4()),
            Store::at(&dir, Uuid::new_v4()),
        );
        let inbox = a
            .edit(|inbox| {
                inbox.save(
                    Item::from_link(
                        "https://music.youtube.com/watch?v=0123abcd_-X",
                        "Only A",
                        "later",
                    )
                    .unwrap(),
                )
            })
            .unwrap();
        assert_eq!(a.load().unwrap(), inbox);
        assert!(b.load().unwrap().items().is_empty());
        a.erase().unwrap();
        assert!(a.load().unwrap().items().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
