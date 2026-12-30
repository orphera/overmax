use std::fs::{File, OpenOptions};
use std::path::Path;

const LOCK_FILE: &str = "overmax.lock";

pub struct SingleInstanceGuard {
    file: File,
}

impl SingleInstanceGuard {
    pub fn try_acquire() -> Option<Self> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        if runtime_dir.is_empty() {
            return None;
        }
        Self::try_acquire_at(Path::new(&runtime_dir).join(LOCK_FILE))
    }

    fn try_acquire_at(path: impl AsRef<Path>) -> Option<Self> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .ok()?;
        file.try_lock().ok()?;
        Some(Self { file })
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
    use super::SingleInstanceGuard;

    #[test]
    fn lock_is_exclusive_and_released_with_guard() {
        let path = std::env::temp_dir().join(format!(
            "overmax-single-instance-test-{}.lock",
            std::process::id()
        ));
        let first = SingleInstanceGuard::try_acquire_at(&path).expect("acquire first lock");
        assert!(SingleInstanceGuard::try_acquire_at(&path).is_none());
        // 막 실행된 자식 프로세스는 잠깐 잠금 파일의 fd를 함께 들고 있다
        let inherited = first.file.try_clone().expect("duplicate the lock file");
        drop(first);
        assert!(SingleInstanceGuard::try_acquire_at(&path).is_some());
        drop(inherited);
        let _ = std::fs::remove_file(path);
    }
}
