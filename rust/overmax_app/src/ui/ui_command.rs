use eframe::egui;
use overmax_data::RecordKey;
use std::sync::mpsc::Sender;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UiCommand {
    OpenSettings,
    OpenDebug,
    OpenSync,
    OpenUploadHistory,
    Exit,
    UploadCurrentPattern,
    SetOverlayPosition {
        x: i32,
        y: i32,
    },
    SetOverlayPositionAndManualSnap {
        x: i32,
        y: i32,
    },
    /// 설정 창에서 저장했다. 추천을 새 설정으로 다시 계산한다.
    SettingsSaved,
    /// 올릴 기록을 찾는다.
    ScanRecords,
    /// 찾은 기록 하나를 올린다.
    UploadRecord(RecordKey),
    /// 찾은 기록 하나를 로컬에서 지운다.
    DeleteRecord(RecordKey),
    /// V-Archive 기록을 다시 받는다.
    FetchRecords {
        v_id: String,
    },
}

/// 보조 창에서 명령을 보낸다. 명령은 메인 창이 처리하므로 메인 창을 깨운다.
pub fn send_command(tx: &Sender<UiCommand>, ctx: &egui::Context, command: UiCommand) {
    let _ = tx.send(command);
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}
