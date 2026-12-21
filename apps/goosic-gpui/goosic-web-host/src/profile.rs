//! One engine context per open C1 profile. A directory error must never select
//! the system's default store.
use uuid::Uuid;
use wry::{WebContext, WebViewBuilder};

pub struct Profile {
    pub id: Uuid,
    context: WebContext,
}

impl Profile {
    pub fn open(id: Uuid) -> Option<Self> {
        #[cfg(target_os = "macos")]
        let context = {
            // Older WKWebView silently falls back to the default store.
            if !objc2::available!(macos = 14.0) {
                return None;
            }
            WebContext::default()
        };
        #[cfg(not(target_os = "macos"))]
        let context = {
            #[cfg(windows)]
            if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
                return None;
            }
            let path = storage::directory(&dirs::data_local_dir()?, id).ok()?;
            WebContext::new(Some(path))
        };
        Some(Self { id, context })
    }

    pub fn builder(&mut self) -> WebViewBuilder<'_> {
        let builder = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_download_started_handler(|_, _| false)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny);
        #[cfg(target_os = "macos")]
        let builder = {
            use wry::WebViewBuilderExtDarwin;
            builder.with_data_store_identifier(*self.id.as_bytes())
        };
        builder
    }
}

#[cfg(any(not(target_os = "macos"), test))]
mod storage {
    use super::Uuid;
    use std::{
        fs, io,
        path::{Path, PathBuf},
    };

    pub(super) fn directory(base: &Path, id: Uuid) -> io::Result<PathBuf> {
        if !base.is_absolute() || base.to_str().is_none() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(base)?;
        let mut path = base.to_path_buf();
        for component in ["goosic", "gpui-web-profiles", &id.to_string()] {
            path.push(component);
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            if let Err(err) = builder.create(&path) {
                if err.kind() != io::ErrorKind::AlreadyExists {
                    return Err(err);
                }
            }
            let meta = fs::symlink_metadata(&path)?;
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
                if component != "goosic" && meta.permissions().mode() & 0o077 != 0 {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
            }
        }
        Ok(path)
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
}
