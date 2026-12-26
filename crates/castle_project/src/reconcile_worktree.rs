//! Swap a prepared file or tree while preserving the path held by the
//! compiler and editor. Both paths live on the same volume.
use super::*;

pub(super) fn exchange(current: &Path, prepared: &Path) -> Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
    {
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            prepared,
            rustix::fs::CWD,
            current,
            rustix::fs::RenameFlags::EXCHANGE,
        )?;
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
    {
        let hold = tempfile::tempdir_in(
            current
                .parent()
                .context("Missing working directory parent")?,
        )?;
        let backup = hold.path().join("previous");
        fs::rename(current, &backup)?;
        if let Err(error) = fs::rename(prepared, current) {
            fs::rename(&backup, current)?;
            return Err(error.into());
        }
        fs::rename(backup, prepared)?;
    }
    Ok(())
}
