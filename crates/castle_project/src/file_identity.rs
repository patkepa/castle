use anyhow::Result;
use std::{fs::Metadata, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) struct Identity {
    pub(super) volume: u64,
    pub(super) file: u64,
    pub(super) birth: Option<std::time::SystemTime>,
}
#[cfg(unix)]
pub(super) fn read(_: &Path, metadata: &Metadata) -> Result<Option<Identity>> {
    use std::os::unix::fs::MetadataExt;
    Ok(Some(Identity {
        volume: metadata.dev(),
        file: metadata.ino(),
        birth: metadata.created().ok(),
    }))
}
#[cfg(windows)]
pub(super) fn read(path: &Path, metadata: &Metadata) -> Result<Option<Identity>> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };
    let handle = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle remains open until the filesystem identity has been copied.
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(Some(Identity {
        volume: info.dwVolumeSerialNumber.into(),
        file: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        birth: metadata.created().ok(),
    }))
}
#[cfg(not(any(unix, windows)))]
pub(super) fn read(_: &Path, _: &Metadata) -> Result<Option<Identity>> {
    Ok(None)
}
