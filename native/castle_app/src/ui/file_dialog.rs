use std::path::PathBuf;

pub(super) fn same_file(left: &std::path::Path, right: &std::path::Path) -> bool {
    left == right
        || left
            .canonicalize()
            .ok()
            .zip(right.canonicalize().ok())
            .is_some_and(|(left, right)| left == right)
}

pub(super) fn downloads_directory() -> Option<PathBuf> {
    std::env::home_dir()
        .map(|home| home.join("Downloads"))
        .filter(|path| path.is_dir())
}
