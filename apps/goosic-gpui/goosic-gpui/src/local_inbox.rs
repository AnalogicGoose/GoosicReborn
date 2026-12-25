//! Small, metadata-free bookmark files, scoped to canonical WebView profile UUIDs.
//! All inbox I/O runs serially on the app thread, never through the queued settings writer.
use goosic_shell_support::listening_inbox::{Inbox, MAX_BYTES};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub struct Store(PathBuf);
impl Store {
    pub fn profile(id: Uuid) -> Option<Self> {
        let folder = crate::paths::settings_folder()?.join("listening-inbox");
        folder.is_absolute().then(|| Self::at(&folder, id))
    }
    fn at(folder: &Path, id: Uuid) -> Self {
        Self(folder.join(format!("{id}.json")))
    }
    pub fn load(&self) -> io::Result<Inbox> {
        let file = match fs::File::open(&self.0) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Inbox::default()),
            Err(e) => return Err(e),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        Inbox::decode(&bytes)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown or invalid inbox"))
    }
    pub fn save(&self, inbox: &Inbox) -> io::Result<()> {
        let bytes = inbox.encode();
        if Inbox::decode(&bytes).is_none() {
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
    /// Never queued. Once account removal is acknowledged, no older save can resurrect this file.
    pub fn erase(&self) -> io::Result<()> {
        match fs::remove_file(&self.0) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => self.save(&Inbox::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goosic_shell_support::listening_inbox::Bookmark;
    #[test]
    fn stores_are_separate_and_removal_is_immediate() {
        let dir = std::env::temp_dir().join(format!("goosic-inbox-{}", Uuid::new_v4()));
        let (a, b) = (
            Store::at(&dir, Uuid::new_v4()),
            Store::at(&dir, Uuid::new_v4()),
        );
        let mut inbox = a.load().unwrap();
        inbox
            .save(
                Bookmark::new(
                    "https://music.youtube.com/watch?v=0123abcd_-X",
                    "Only A",
                    "later",
                )
                .unwrap(),
            )
            .unwrap();
        a.save(&inbox).unwrap();
        assert_eq!(a.load().unwrap(), inbox);
        assert!(b.load().unwrap().items().is_empty());
        a.erase().unwrap();
        assert!(a.load().unwrap().items().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
