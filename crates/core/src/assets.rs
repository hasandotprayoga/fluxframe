use std::path::{Component, Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AssetPathError {
    #[error("asset path is empty")]
    Empty,
    #[error("asset path must be a local relative path (URLs, schemes and ':' are not allowed)")]
    NotLocal,
    #[error("asset path must be relative to the composition directory")]
    Absolute,
    #[error("asset file not found: {0}")]
    NotFound(String),
    #[error("asset resolves outside the composition directory (path traversal or symlink escape)")]
    Escape,
    #[error("asset is not a regular file")]
    NotAFile,
}

/// Resolve `src` relative to `root` (which must already be canonical) and
/// reject anything that resolves outside `root`, including via symlinks.
pub fn resolve_local_asset(root: &Path, src: &str) -> Result<PathBuf, AssetPathError> {
    if src.is_empty() {
        return Err(AssetPathError::Empty);
    }
    // No URLs or schemes ("http:", "data:", "file:") in the MVP. ':' is rejected
    // entirely for simplicity; Windows drive letters are not supported targets.
    if src.contains(':') || src.contains('\0') {
        return Err(AssetPathError::NotLocal);
    }
    let rel = Path::new(src);
    if rel.is_absolute()
        || src.starts_with('\\')
        || rel
            .components()
            .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
    {
        return Err(AssetPathError::Absolute);
    }
    let joined = root.join(rel);
    let canonical = joined.canonicalize().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => AssetPathError::NotFound(src.to_owned()),
        _ => AssetPathError::NotFound(format!("{src} ({e})")),
    })?;
    if !canonical.starts_with(root) {
        return Err(AssetPathError::Escape);
    }
    if !canonical.is_file() {
        return Err(AssetPathError::NotAFile);
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fluxframe-assets-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("project/assets")).expect("mkdir");
        fs::write(dir.join("project/assets/ok.png"), b"x").expect("write");
        fs::write(dir.join("secret.txt"), b"s").expect("write");
        dir
    }

    #[test]
    fn resolves_and_rejects() {
        let base = temp_root("resolve");
        let root = base.join("project").canonicalize().expect("canon");

        assert!(resolve_local_asset(&root, "assets/ok.png").is_ok());
        assert!(resolve_local_asset(&root, "./assets/../assets/ok.png").is_ok());
        assert_eq!(resolve_local_asset(&root, ""), Err(AssetPathError::Empty));
        assert_eq!(
            resolve_local_asset(&root, "https://x.test/a.png"),
            Err(AssetPathError::NotLocal)
        );
        assert_eq!(
            resolve_local_asset(&root, "data:image/png;base64,AA"),
            Err(AssetPathError::NotLocal)
        );
        assert_eq!(
            resolve_local_asset(&root, "/etc/passwd"),
            Err(AssetPathError::Absolute)
        );
        assert_eq!(
            resolve_local_asset(&root, "../secret.txt"),
            Err(AssetPathError::Escape)
        );
        assert!(matches!(
            resolve_local_asset(&root, "assets/missing.png"),
            Err(AssetPathError::NotFound(_))
        ));
        assert_eq!(
            resolve_local_asset(&root, "assets"),
            Err(AssetPathError::NotAFile)
        );

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                base.join("secret.txt"),
                base.join("project/assets/link.png"),
            )
            .expect("symlink");
            assert_eq!(
                resolve_local_asset(&root, "assets/link.png"),
                Err(AssetPathError::Escape)
            );
        }
        let _ = fs::remove_dir_all(&base);
    }
}
