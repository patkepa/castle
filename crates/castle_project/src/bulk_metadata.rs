//! Darwin can return the names and attributes of a directory in batches.
//! This is an optimization for proving a working tree unchanged. Unavailable
//! attributes, unexpected records and unsupported files all require a full scan.
use std::{
    fs::OpenOptions,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{Stamp, file_identity::Identity};

const COMMON: u32 = libc::ATTR_CMN_RETURNED_ATTRS
    | libc::ATTR_CMN_NAME
    | libc::ATTR_CMN_DEVID
    | libc::ATTR_CMN_OBJTYPE
    | libc::ATTR_CMN_CRTIME
    | libc::ATTR_CMN_MODTIME
    | libc::ATTR_CMN_FILEID;

// getattrlistbulk(2) packs the requested attributes in bitmap order, with
// four-byte alignment. The name is relative to the attrreference_t itself.
#[repr(C, packed(4))]
struct Record {
    length: u32,
    returned: libc::attribute_set_t,
    name: libc::attrreference_t,
    device: libc::dev_t,
    kind: u32,
    created: libc::timespec,
    modified: libc::timespec,
    file: u64,
    size: libc::off_t,
}

fn nanos(time: libc::timespec) -> Option<i64> {
    if !(0..1_000_000_000).contains(&time.tv_nsec) {
        return None;
    }
    time.tv_sec
        .checked_mul(1_000_000_000)?
        .checked_add(time.tv_nsec)
}

fn birth(time: libc::timespec) -> Option<SystemTime> {
    let ns = nanos(time)?;
    let duration = Duration::from_nanos(ns.unsigned_abs());
    if ns < 0 {
        UNIX_EPOCH.checked_sub(duration)
    } else {
        UNIX_EPOCH.checked_add(duration)
    }
}

pub(super) fn visit(root: &Path, mut inspect: impl FnMut(&Path, &Stamp) -> bool) -> Option<()> {
    let mut directories = vec![root.to_path_buf()];
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut attrs = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: COMMON,
        volattr: 0,
        dirattr: 0,
        fileattr: libc::ATTR_FILE_DATALENGTH,
        forkattr: 0,
    };
    while let Some(mut path) = directories.pop() {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&path)
            .ok()?;
        loop {
            // SAFETY: the directory and both writable buffers live until the
            // syscall returns. The byte count matches the buffer allocation.
            let count = unsafe {
                libc::getattrlistbulk(
                    directory.as_raw_fd(),
                    std::ptr::from_mut(&mut attrs).cast(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                    libc::FSOPT_PACK_INVAL_ATTRS.into(),
                )
            };
            if count < 0 {
                return None;
            }
            if count == 0 {
                break;
            }
            let mut rest = &buffer[..];
            for _ in 0..count {
                let header = rest.get(..size_of::<Record>())?;
                // SAFETY: the bound above covers the entire record header.
                // All fields contain only integers and allow any bit pattern.
                let record = unsafe { header.as_ptr().cast::<Record>().read_unaligned() };
                let (entry, next) = rest.split_at_checked(record.length as usize)?;
                rest = next;
                if entry.len() < header.len() || record.returned.commonattr & COMMON != COMMON {
                    return None;
                }
                let directory = match record.kind {
                    1 if record.returned.fileattr & libc::ATTR_FILE_DATALENGTH != 0 => false, // VREG
                    2 => true, // VDIR
                    _ => return None,
                };
                let start = std::mem::offset_of!(Record, name)
                    .checked_add_signed(record.name.attr_dataoffset as isize)?;
                let bytes = entry
                    .get(start..)?
                    .get(..record.name.attr_length as usize)?;
                let name = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
                if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
                    return None;
                }
                let stamp = Stamp {
                    directory,
                    identity: Some(Identity {
                        volume: record.device as u64,
                        file: record.file,
                        birth: Some(birth(record.created)?),
                    }),
                    size: if directory {
                        0
                    } else {
                        record.size.try_into().ok()?
                    },
                    modified_ns: if directory {
                        0
                    } else {
                        nanos(record.modified)?
                    },
                };
                path.push(name);
                if !inspect(&path, &stamp) {
                    return None;
                }
                if directory {
                    directories.push(path.clone());
                }
                path.pop();
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs};

    #[test]
    fn bulk_stamps_match_a_regular_walk_across_batches() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("żółty");
        fs::create_dir(&folder).unwrap();
        for index in 0..900 {
            fs::write(folder.join(format!("{index} 🏰.md")), "hello").unwrap();
        }
        let mut found = BTreeMap::new();
        visit(dir.path(), |path, stamp| {
            let name = super::super::project_path(dir.path(), path).unwrap();
            found.insert(name, stamp.clone());
            true
        })
        .expect("complete bulk metadata");
        assert_eq!(found, super::super::scan(dir.path()).unwrap());
        std::os::unix::fs::symlink(&folder, dir.path().join("link")).unwrap();
        assert!(visit(dir.path(), |_, _| true).is_none());
    }
}
