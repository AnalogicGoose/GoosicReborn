//! What Windows shows for this program: its name in Task Manager and the volume mixer, and its
//! icon, plus the bundled release notes for the What's New and Changelog dialogs on every platform.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=GOOSIC_VERSION");
    bundle_release_notes();

    #[cfg(windows)]
    {
        let mut resource = winresource::WindowsResource::new();
        resource.set("FileDescription", "Goosic");
        resource.set("ProductName", "Goosic");
        resource.set("CompanyName", "AnalogicGoose");
        if let Ok(version) = std::env::var("GOOSIC_VERSION") {
            resource.set("ProductVersion", &version);
        }
        resource.set_icon("../../goosic-windows/Goosic.Windows/Assets/Goosic.ico");
        resource.compile().expect("the program's Windows resources");
    }
}

struct BundledRelease {
    key: (u64, u64, u64, u8, u64),
    version: String,
    is_experimental: bool,
    markdown: String,
}

fn bundle_release_notes() {
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let docs_dir = manifest_dir.join("../../../docs");
    println!("cargo:rerun-if-changed={}", docs_dir.display());

    let mut releases = collect_release_notes(&docs_dir);
    releases.sort_by(|a, b| b.key.cmp(&a.key).then_with(|| b.version.cmp(&a.version)));

    let mut generated =
        String::from("/// (version, is_experimental, markdown), ordered newest-first.\n");
    generated.push_str("pub const BUNDLED_RELEASES: &[(&str, bool, &str)] = &[\n");
    for release in releases {
        generated.push_str(&format!(
            "    ({:?}, {}, {:?}),\n",
            release.version, release.is_experimental, release.markdown
        ));
    }
    generated.push_str("];\n");

    std::fs::write(out_dir.join("release_notes.rs"), generated).expect("write release_notes.rs");
}

fn collect_release_notes(docs_dir: &Path) -> Vec<BundledRelease> {
    let Ok(entries) = std::fs::read_dir(docs_dir) else {
        return Vec::new();
    };
    let mut releases = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(version) = name
            .strip_prefix("RELEASE_")
            .and_then(|rest| rest.strip_suffix(".md"))
        else {
            continue;
        };
        let Some((key, filename_experimental)) = parse_version_key(version) else {
            continue;
        };
        let path = entry.path();
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(markdown) = std::fs::read_to_string(&path) else {
            continue;
        };
        let comment_experimental = markdown
            .to_ascii_lowercase()
            .contains("<!-- channel: experimental -->");
        releases.push(BundledRelease {
            key,
            version: version.to_owned(),
            is_experimental: filename_experimental || comment_experimental,
            markdown,
        });
    }
    releases
}

fn parse_version_key(raw: &str) -> Option<((u64, u64, u64, u8, u64), bool)> {
    let (core, rank, pre_num, is_experimental) = if let Some((core, suffix)) = raw.split_once('-') {
        if let Some(n) = suffix.strip_prefix("beta.") {
            (core, 2u8, n.parse::<u64>().ok()?, true)
        } else if let Some(n) = suffix.strip_prefix("alpha.") {
            (core, 1u8, n.parse::<u64>().ok()?, true)
        } else {
            return None;
        }
    } else if let Some((core, suffix)) = raw.split_once("_MACOS_ALPHA_") {
        (core, 1u8, suffix.parse::<u64>().ok()?, true)
    } else {
        (raw, 3u8, 0u64, false)
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    parts
        .next()
        .is_none()
        .then_some(((major, minor, patch, rank, pre_num), is_experimental))
}
