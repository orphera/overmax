//! 창이 없거나 곧 끝날 때 이유를 알리는 OS 알림 창

/// 사용자가 닫을 때까지 기다린다.
pub fn show(message: &str) {
    eprintln!("[Alert] {message}");
    let _ = rfd::MessageDialog::new()
        .set_title("Overmax")
        .set_description(message)
        .set_level(rfd::MessageLevel::Warning)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}
