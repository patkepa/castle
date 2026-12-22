//! UIKit imports private copies for path-based consumers. New editable files
//! live in Documents. Completed exports can go directly to any Files provider.
use anyhow::{Result, anyhow};
use futures::channel::oneshot;
use gpui::PathPromptOptions;
use std::{
    ffi::{CStr, CString, OsStr, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

type Completion = extern "C" fn(*mut c_void, *const *const c_char, usize, *const c_char);
unsafe extern "C" {
    fn gpui_pick_files(
        context: *mut c_void,
        reply: Completion,
        files: bool,
        folders: bool,
        multiple: bool,
        prompt: *const c_char,
    );
    fn gpui_save_path(context: *mut c_void, reply: Completion, name: *const c_char);
    fn gpui_export_file(context: *mut c_void, reply: Completion, path: *const c_char);
}

type Paths = Result<Option<Vec<PathBuf>>>;
enum Reply {
    Open(oneshot::Sender<Paths>),
    Save(oneshot::Sender<Result<Option<PathBuf>>>),
    Export(oneshot::Sender<Result<bool>>),
}

impl Reply {
    fn context(self) -> *mut c_void {
        Box::into_raw(Box::new(self)).cast()
    }
}

// UIKit retains the request through dismissal and replies once. Copy all
// NSURL representations while the delegate's autorelease pool is alive.
extern "C" fn complete(
    context: *mut c_void,
    paths: *const *const c_char,
    count: usize,
    error: *const c_char,
) {
    let reply = unsafe { Box::from_raw(context.cast::<Reply>()) };
    let result: Paths = if !error.is_null() {
        Err(anyhow!(
            "{}",
            unsafe { CStr::from_ptr(error) }.to_string_lossy()
        ))
    } else if count == 0 {
        Ok(None)
    } else {
        let paths = unsafe { std::slice::from_raw_parts(paths, count) };
        Ok(Some(
            paths
                .iter()
                .map(|&ptr| {
                    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
                    PathBuf::from(OsStr::from_bytes(bytes))
                })
                .collect(),
        ))
    };
    match *reply {
        Reply::Open(sender) => {
            let _ = sender.send(result);
        }
        Reply::Save(sender) => {
            let _ = sender.send(result.map(|v| v.and_then(|mut paths| paths.pop())));
        }
        Reply::Export(sender) => {
            let _ = sender.send(result.map(|v| v.is_some()));
        }
    }
}

pub(super) fn open(options: PathPromptOptions) -> oneshot::Receiver<Paths> {
    let (sender, receiver) = oneshot::channel();
    let prompt = CString::new(options.prompt.as_deref().unwrap_or("Open")).unwrap_or_default();
    unsafe {
        gpui_pick_files(
            Reply::Open(sender).context(),
            complete,
            options.files,
            options.directories,
            options.multiple,
            prompt.as_ptr(),
        );
    }
    receiver
}

pub(super) fn save(name: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>> {
    let (sender, receiver) = oneshot::channel();
    let name = CString::new(name.unwrap_or("Untitled")).unwrap_or_default();
    unsafe {
        gpui_save_path(Reply::Save(sender).context(), complete, name.as_ptr());
    }
    receiver
}

/// Export a finished file as a copy. Keep the source alive until this resolves.
pub fn export_file(path: &Path) -> oneshot::Receiver<Result<bool>> {
    let (sender, receiver) = oneshot::channel();
    match CString::new(path.as_os_str().as_bytes()) {
        Ok(name) => unsafe {
            gpui_export_file(Reply::Export(sender).context(), complete, name.as_ptr());
        },
        Err(error) => {
            let _ = sender.send(Err(error.into()));
        }
    }
    receiver
}
