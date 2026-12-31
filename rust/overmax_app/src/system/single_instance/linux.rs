use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use super::Refusal;

const LOCK_FILE: &str = "overmax.lock";

#[derive(Debug)]
pub struct SingleInstanceGuard {
    file: File,
}

impl SingleInstanceGuard {
    pub(super) fn try_acquire() -> Result<Self, Refusal> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|dir| !dir.is_empty())
            .ok_or_else(|| Refusal::Failed("XDG_RUNTIME_DIR is not set".to_string()))?;
        Self::try_acquire_at(Path::new(&runtime_dir).join(LOCK_FILE))
    }

    fn try_acquire_at(path: impl AsRef<Path>) -> Result<Self, Refusal> {
        let failed = |error: std::io::Error| {
            Refusal::Failed(format!("{}: {error}", path.as_ref().display()))
        };
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.as_ref())
            .map_err(failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(Refusal::AlreadyRunning),
            Err(TryLockError::Error(error)) => Err(failed(error)),
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // 닫기만 하면 자식 프로세스가 물려받은 fd가 남아 있는 동안 잠금이 풀리지 않는다
        let _ = self.file.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::{Refusal, SingleInstanceGuard};

    #[test]
    fn lock_is_exclusive_and_released_with_guard() {
        let path = std::env::temp_dir().join(format!(
            "overmax-single-instance-test-{}.lock",
            std::process::id()
        ));
        let first = SingleInstanceGuard::try_acquire_at(&path).expect("acquire first lock");
        let second = SingleInstanceGuard::try_acquire_at(&path);
        assert!(matches!(second, Err(Refusal::AlreadyRunning)));
        // 막 실행된 자식 프로세스는 잠깐 잠금 파일의 fd를 함께 들고 있다
        let inherited = first.file.try_clone().expect("duplicate the lock file");
        drop(first);
        assert!(SingleInstanceGuard::try_acquire_at(&path).is_ok());
        drop(inherited);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_missing_folder_is_not_reported_as_running() {
        let dir = tempfile::tempdir().expect("tempdir");
        let refused = SingleInstanceGuard::try_acquire_at(dir.path().join("none/overmax.lock"));
        assert!(matches!(refused, Err(Refusal::Failed(_))));
    }
}
