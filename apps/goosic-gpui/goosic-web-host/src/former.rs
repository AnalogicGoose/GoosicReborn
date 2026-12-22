//! The sign-ins of the native app this shell replaces. An update must not sign anyone out, and a
//! sign-in lives in the web engine's own folder, so it is the host that carries it on.
//!
//! WinUI kept every account in one WebView2 folder, as a named profile that WebView2 encrypts for
//! that folder. It cannot be copied out, so an account from there goes on being opened there. The
//! GTK Flatpak gave each account a folder, and its cookies are copied into this host's own. A Mac's
//! WebKit keeps both apps' profiles itself, by the same identity, and needs none of this.

use std::path::{Path, PathBuf};
use uuid::Uuid;

/// Where WinUI kept every account's profile, under the user's local data.
#[cfg(any(windows, test))]
const WINUI: &str = "Goosic/WebView2/profiles";

/// An account's profile in WinUI's folder.
#[cfg(any(windows, test))]
pub struct Shared {
    /// The WebView2 user data folder, which holds them all.
    pub folder: PathBuf,
    pub name: String,
    /// This one's own files.
    pub files: PathBuf,
}

#[cfg(any(windows, test))]
pub fn shared(base: &Path, id: Uuid) -> Option<Shared> {
    if id == goosic_shell_support::bridge::GUEST_PROFILE_ID {
        return None;
    }
    let folder = base.join(WINUI);
    let name = format!("account-{}", id.simple());
    let files = folder.join("EBWebView").join(format!("WV2Profile_{name}"));
    let meta = std::fs::symlink_metadata(&files).ok()?;
    meta.is_dir().then_some(Shared {
        folder,
        name,
        files,
    })
}

/// The cookie file of an account that came from the Flatpak. This host's other profiles have
/// `wry`'s own, which is another format.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub const COOKIES: &str = "cookies.sqlite";

/// The Flatpak's data, and that of a GTK shell that was run outside one.
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
pub fn gtk_folders() -> Vec<PathBuf> {
    const FLATPAK: &str = ".var/app/io.github.analogicgoose.Goosic/data/goosic/profiles";
    let own = dirs::data_local_dir().map(|base| base.join("goosic/profiles"));
    let flatpak = dirs::home_dir().map(|home| home.join(FLATPAK));
    flatpak.into_iter().chain(own).collect()
}

/// Copies an account's cookies into `profile`, which this host has just made and nothing has used.
#[cfg(any(target_os = "linux", target_os = "freebsd", test))]
pub fn adopt(folders: &[PathBuf], id: Uuid, profile: &Path) -> std::io::Result<bool> {
    let name = id.to_string().to_uppercase();
    let from = folders
        .iter()
        .map(|folder| folder.join(&name).join("data").join(COOKIES))
        .find(|cookies| cookies.is_file());
    let Some(from) = from else { return Ok(false) };
    // What SQLite had not folded in yet goes first: the file itself is what says there is a jar.
    for rest in ["-wal", "-journal"] {
        let beside = |path: &Path| {
            let mut name = path.as_os_str().to_owned();
            name.push(rest);
            PathBuf::from(name)
        };
        let unfinished = beside(&from);
        if unfinished.is_file() {
            std::fs::copy(unfinished, beside(&profile.join(COOKIES)))?;
        }
    }
    let partial = profile.join("cookies.partial");
    std::fs::copy(from, &partial)?;
    std::fs::rename(partial, profile.join(COOKIES))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_account_from_winui_is_opened_where_it_is() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4();
        assert!(shared(&base, id).is_none());
        let files = base
            .join(WINUI)
            .join("EBWebView")
            .join(format!("WV2Profile_account-{}", id.simple()));
        fs::create_dir_all(&files).unwrap();
        let found = shared(&base, id).unwrap();
        assert_eq!(found.name, format!("account-{}", id.simple()));
        assert_eq!((found.folder, found.files), (base.join(WINUI), files));
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_flatpaks_cookies_are_copied_and_left_where_they_were() {
        let base = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let id = Uuid::new_v4();
        let profile = base.join("ours");
        fs::create_dir_all(&profile).unwrap();
        let folders = [base.join("none"), base.join("flatpak")];
        assert!(!adopt(&folders, id, &profile).unwrap());
        let theirs = folders[1].join(id.to_string().to_uppercase()).join("data");
        fs::create_dir_all(&theirs).unwrap();
        fs::write(theirs.join(COOKIES), b"jar").unwrap();
        fs::write(theirs.join("cookies.sqlite-wal"), b"rest").unwrap();
        assert!(adopt(&folders, id, &profile).unwrap());
        assert_eq!(fs::read(profile.join(COOKIES)).unwrap(), b"jar");
        assert_eq!(
            fs::read(profile.join("cookies.sqlite-wal")).unwrap(),
            b"rest"
        );
        assert!(theirs.join(COOKIES).exists());
        fs::remove_dir_all(base).unwrap();
    }
}
