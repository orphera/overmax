//! Overmax를 하나만 실행한다.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::SingleInstanceGuard;
#[cfg(target_os = "windows")]
pub use windows::SingleInstanceGuard;

/// 앱을 실행할 수 없는 이유
#[derive(Debug)]
enum Refusal {
    AlreadyRunning,
    Failed(String),
}

impl SingleInstanceGuard {
    /// 실행할 수 없으면 이유를 알림 창으로 보여 주고 `None`을 돌려준다.
    /// 아직 로그 파일을 열기 전이라 알림 창이 아니면 이유가 남지 않는다.
    pub fn acquire_or_explain() -> Option<Self> {
        let reason = match Self::try_acquire() {
            Ok(guard) => return Some(guard),
            Err(Refusal::AlreadyRunning) => crate::t!("sys-already-running").to_string(),
            Err(Refusal::Failed(error)) => crate::t!("sys-cannot-start", error = error).to_string(),
        };
        eprintln!("[SingleInstance] {reason}");
        let _ = rfd::MessageDialog::new()
            .set_title("Overmax")
            .set_description(reason)
            .set_level(rfd::MessageLevel::Warning)
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
        None
    }
}
