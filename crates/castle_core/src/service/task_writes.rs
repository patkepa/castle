//! A task command can edit both ends of a relation. Keep the originals until
//! the project accepts the command, so retrying it cannot replay a toggle,
//! append a second checklist item, or create a second file.
use super::*;

pub(super) struct TaskWrite {
    pub path: PathBuf,
    pub original: Option<String>,
    pub written: String,
}

impl CastleService {
    /// Commit only the transaction. The session checkpoints the database
    /// separately so a busy journal never turns a successful edit into a retry.
    pub fn commit_task_write<T>(&mut self, edit: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        debug_assert!(self.task_writes.is_none());
        self.task_writes = Some(Vec::new());
        let result = edit(self);
        let writes = self.task_writes.take().unwrap();
        let result = result.and_then(|value| {
            self.project_library.commit_changes()?;
            Ok(value)
        });
        match result {
            Ok(value) => Ok(value),
            Err(error) if !writes.is_empty() => {
                self.rollback_task_writes(writes)
                    .with_context(|| format!("Could not restore the task after {error:#}"))?;
                Err(error)
            }
            Err(error) => Err(error),
        }
    }

    fn rollback_task_writes(&mut self, writes: Vec<TaskWrite>) -> Result<()> {
        for write in writes.into_iter().rev() {
            assert_revision(&fs::read_to_string(&write.path)?, &write.written)?;
            if let Some(text) = write.original {
                atomic_replace(&write.path, text.as_bytes())?;
            } else {
                fs::remove_file(&write.path)?;
                sync_directory(write.path.parent().unwrap_or(&self.library_root));
            }
        }
        self.refresh()
    }
}
