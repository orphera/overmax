use crate::CapturedFrame;
use crate::RawRoiRect;
use overmax_core::{PanelSide, SceneType};

/// GPU 아틀라스 텍스처 규격 (512x512 RGBA8, 1 MB)
pub const ATLAS_WIDTH: u32 = 512;
pub const ATLAS_HEIGHT: u32 = 512;
pub const ATLAS_SLOT_COUNT: usize = 52;

/// 정적 아틀라스 내부의 개별 ROI 슬롯 배치 정보
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasSlot {
    /// 해당 ROI가 속한 게임 씬
    pub scene: SceneType,
    /// ROI 식별자 이름
    pub name: &'static str,
    /// 1080p 16:9 게임 화면 기준 원본 좌표 (x, y, w, h)
    pub src_rect: RawRoiRect,
    /// 512x512 아틀라스 텍스처 내부의 정적 배치 좌표 (x, y, w, h)
    pub atlas_rect: RawRoiRect,
}

/// 기어가 오른쪽일 때 오픈매치 결과창 패널이 옮겨 가는 x 거리 (1080p 기준).
/// 2인은 312→1292, 1인·3인 이상은 212→1392 (실측). 패널 안의 배치는 뒤집히지 않는다.
pub const fn result_panel_right_dx(scene: SceneType) -> Option<i32> {
    match scene {
        SceneType::ResultOpen2 => Some(980),
        SceneType::ResultOpen3 => Some(1180),
        _ => None,
    }
}

impl AtlasSlot {
    /// 내 패널과 함께 움직이는 오픈매치 결과창 슬롯인지. 패널 쪽 고정 탐지 슬롯
    /// (`dj_power_probe_*`), 상단 자켓, 2인·3인 합집합 슬롯(`player_panel`)은 제외한다.
    pub fn follows_result_panel(&self) -> bool {
        matches!(self.scene, SceneType::ResultOpen2 | SceneType::ResultOpen3)
            && matches!(
                self.name,
                "score"
                    | "rate"
                    | "max_combo_badge"
                    | "openmatch_diff"
                    | "openmatch_mode"
                    | "dj_power"
            )
    }

    /// 내 패널 쪽에 맞춰 화면에서 복사할 원본 좌표를 반환한다.
    pub fn src_rect_for(&self, side: PanelSide) -> RawRoiRect {
        let dx = match side {
            PanelSide::Right if self.follows_result_panel() => {
                result_panel_right_dx(self.scene).unwrap_or(0)
            }
            _ => 0,
        };
        RawRoiRect {
            x: self.src_rect.x + dx,
            ..self.src_rect
        }
    }
}

/// 아틀라스 슬롯마다 화면에서 복사할 원본 좌표 (`ATLAS_SLOTS` 순서).
pub type AtlasSrcRects = [RawRoiRect; ATLAS_SLOT_COUNT];

/// 슬롯 표의 기본 원본 좌표.
pub fn default_atlas_src_rects() -> AtlasSrcRects {
    atlas_src_rects_for_side(PanelSide::Left)
}

/// 오픈매치 결과창 내 패널이 `side`에 있을 때의 원본 좌표.
pub fn atlas_src_rects_for_side(side: PanelSide) -> AtlasSrcRects {
    std::array::from_fn(|i| ATLAS_SLOTS[i].src_rect_for(side))
}

/// 컴파일 타임에 2D MaxRects 알고리즘으로 100% 무손실 배치된 정적 정적 슬롯 테이블 (Zero Heap Allocation)
pub const ATLAS_SLOTS: [AtlasSlot; ATLAS_SLOT_COUNT] = [
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_center_left",
        src_rect: RawRoiRect {
            x: 702,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 0,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_center_right",
        src_rect: RawRoiRect {
            x: 1211,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 7,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_left_left",
        src_rect: RawRoiRect {
            x: 102,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 14,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_left_right",
        src_rect: RawRoiRect {
            x: 611,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 21,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_right_left",
        src_rect: RawRoiRect {
            x: 1342,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 28,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "gp_right_right",
        src_rect: RawRoiRect {
            x: 1851,
            y: 80,
            width: 7,
            height: 257,
        },
        atlas_rect: RawRoiRect {
            x: 35,
            y: 0,
            width: 7,
            height: 257,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "mode_colorbar",
        src_rect: RawRoiRect {
            x: 52,
            y: 0,
            width: 22,
            height: 96,
        },
        atlas_rect: RawRoiRect {
            x: 0,
            y: 257,
            width: 22,
            height: 96,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "score",
        src_rect: RawRoiRect {
            x: 759,
            y: 710,
            width: 407,
            height: 94,
        },
        atlas_rect: RawRoiRect {
            x: 42,
            y: 0,
            width: 407,
            height: 94,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "max_combo_badge",
        src_rect: RawRoiRect {
            x: 1024,
            y: 521,
            width: 75,
            height: 75,
        },
        atlas_rect: RawRoiRect {
            x: 0,
            y: 353,
            width: 75,
            height: 75,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "max_combo_badge",
        src_rect: RawRoiRect {
            x: 437,
            y: 591,
            width: 75,
            height: 75,
        },
        atlas_rect: RawRoiRect {
            x: 0,
            y: 428,
            width: 75,
            height: 75,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "max_combo_badge",
        src_rect: RawRoiRect {
            x: 537,
            y: 591,
            width: 75,
            height: 75,
        },
        atlas_rect: RawRoiRect {
            x: 22,
            y: 257,
            width: 75,
            height: 75,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "score",
        src_rect: RawRoiRect {
            x: 211,
            y: 753,
            width: 317,
            height: 74,
        },
        atlas_rect: RawRoiRect {
            x: 42,
            y: 94,
            width: 317,
            height: 74,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "score",
        src_rect: RawRoiRect {
            x: 311,
            y: 753,
            width: 320,
            height: 72,
        },
        atlas_rect: RawRoiRect {
            x: 42,
            y: 168,
            width: 320,
            height: 72,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "mode_digit",
        src_rect: RawRoiRect {
            x: 78,
            y: 28,
            width: 50,
            height: 68,
        },
        atlas_rect: RawRoiRect {
            x: 359,
            y: 94,
            width: 50,
            height: 68,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "jacket",
        src_rect: RawRoiRect {
            x: 710,
            y: 533,
            width: 64,
            height: 60,
        },
        atlas_rect: RawRoiRect {
            x: 409,
            y: 94,
            width: 64,
            height: 60,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "jacket",
        src_rect: RawRoiRect {
            x: 664,
            y: 533,
            width: 64,
            height: 60,
        },
        atlas_rect: RawRoiRect {
            x: 409,
            y: 154,
            width: 64,
            height: 60,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "jacket",
        src_rect: RawRoiRect {
            x: 705,
            y: 14,
            width: 60,
            height: 60,
        },
        atlas_rect: RawRoiRect {
            x: 449,
            y: 0,
            width: 60,
            height: 60,
        },
    },
    // ResultOpen3(x 212..528)와 ResultOpen2(x 312..628) player_panel의 합집합에
    // detect_rect_edges가 읽는 8px 외곽 마진을 더한 단일 슬롯. 두 씬이 이 슬롯을 공유한다.
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "player_panel",
        src_rect: RawRoiRect {
            x: 204,
            y: 822,
            width: 432,
            height: 56,
        },
        atlas_rect: RawRoiRect {
            x: 80,
            y: 456,
            width: 432,
            height: 56,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "max_combo_badge",
        src_rect: RawRoiRect {
            x: 409,
            y: 585,
            width: 36,
            height: 36,
        },
        atlas_rect: RawRoiRect {
            x: 473,
            y: 60,
            width: 36,
            height: 36,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "max_combo_badge",
        src_rect: RawRoiRect {
            x: 398,
            y: 601,
            width: 36,
            height: 36,
        },
        atlas_rect: RawRoiRect {
            x: 473,
            y: 96,
            width: 36,
            height: 36,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "rate",
        src_rect: RawRoiRect {
            x: 891,
            y: 608,
            width: 129,
            height: 32,
        },
        atlas_rect: RawRoiRect {
            x: 75,
            y: 332,
            width: 129,
            height: 32,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "diff_panel_NM",
        src_rect: RawRoiRect {
            x: 82,
            y: 467,
            width: 116,
            height: 31,
        },
        atlas_rect: RawRoiRect {
            x: 75,
            y: 364,
            width: 116,
            height: 31,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "diff_panel_HD",
        src_rect: RawRoiRect {
            x: 202,
            y: 467,
            width: 116,
            height: 31,
        },
        atlas_rect: RawRoiRect {
            x: 75,
            y: 395,
            width: 116,
            height: 31,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "diff_panel_MX",
        src_rect: RawRoiRect {
            x: 322,
            y: 467,
            width: 116,
            height: 31,
        },
        atlas_rect: RawRoiRect {
            x: 97,
            y: 240,
            width: 116,
            height: 31,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "diff_panel_SC",
        src_rect: RawRoiRect {
            x: 442,
            y: 467,
            width: 116,
            height: 31,
        },
        atlas_rect: RawRoiRect {
            x: 213,
            y: 240,
            width: 116,
            height: 31,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "rate",
        src_rect: RawRoiRect {
            x: 403,
            y: 673,
            width: 107,
            height: 31,
        },
        atlas_rect: RawRoiRect {
            x: 191,
            y: 364,
            width: 107,
            height: 31,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "rate",
        src_rect: RawRoiRect {
            x: 293,
            y: 673,
            width: 107,
            height: 30,
        },
        atlas_rect: RawRoiRect {
            x: 204,
            y: 320,
            width: 107,
            height: 30,
        },
    },
    AtlasSlot {
        scene: SceneType::Unknown,
        name: "pause_title",
        src_rect: RawRoiRect {
            x: 731,
            y: 177,
            width: 148,
            height: 28,
        },
        atlas_rect: RawRoiRect {
            x: 311,
            y: 320,
            width: 148,
            height: 28,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "diff_panel_NM",
        src_rect: RawRoiRect {
            x: 98,
            y: 488,
            width: 110,
            height: 28,
        },
        atlas_rect: RawRoiRect {
            x: 191,
            y: 395,
            width: 110,
            height: 28,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "diff_panel_HD",
        src_rect: RawRoiRect {
            x: 218,
            y: 488,
            width: 110,
            height: 28,
        },
        atlas_rect: RawRoiRect {
            x: 298,
            y: 350,
            width: 110,
            height: 28,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "diff_panel_MX",
        src_rect: RawRoiRect {
            x: 338,
            y: 488,
            width: 110,
            height: 28,
        },
        atlas_rect: RawRoiRect {
            x: 191,
            y: 423,
            width: 110,
            height: 28,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "diff_panel_SC",
        src_rect: RawRoiRect {
            x: 458,
            y: 488,
            width: 110,
            height: 28,
        },
        atlas_rect: RawRoiRect {
            x: 97,
            y: 271,
            width: 110,
            height: 28,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "score",
        src_rect: RawRoiRect {
            x: 173,
            y: 558,
            width: 104,
            height: 24,
        },
        atlas_rect: RawRoiRect {
            x: 408,
            y: 348,
            width: 104,
            height: 24,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "rate",
        src_rect: RawRoiRect {
            x: 172,
            y: 583,
            width: 104,
            height: 22,
        },
        atlas_rect: RawRoiRect {
            x: 408,
            y: 372,
            width: 104,
            height: 22,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "score",
        src_rect: RawRoiRect {
            x: 77,
            y: 558,
            width: 106,
            height: 20,
        },
        atlas_rect: RawRoiRect {
            x: 301,
            y: 378,
            width: 106,
            height: 20,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "rate",
        src_rect: RawRoiRect {
            x: 197,
            y: 558,
            width: 103,
            height: 20,
        },
        atlas_rect: RawRoiRect {
            x: 407,
            y: 394,
            width: 103,
            height: 20,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "openmatch_diff",
        src_rect: RawRoiRect {
            x: 410,
            y: 841,
            width: 106,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 301,
            y: 398,
            width: 106,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "openmatch_diff",
        src_rect: RawRoiRect {
            x: 510,
            y: 841,
            width: 106,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 207,
            y: 271,
            width: 106,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "diff_panel_NM",
        src_rect: RawRoiRect {
            x: 709,
            y: 86,
            width: 90,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 313,
            y: 271,
            width: 90,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "diff_panel_HD",
        src_rect: RawRoiRect {
            x: 829,
            y: 86,
            width: 90,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 362,
            y: 214,
            width: 90,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "diff_panel_MX",
        src_rect: RawRoiRect {
            x: 949,
            y: 86,
            width: 90,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 413,
            y: 232,
            width: 90,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultFreestyle,
        name: "diff_panel_SC",
        src_rect: RawRoiRect {
            x: 1069,
            y: 86,
            width: 90,
            height: 18,
        },
        atlas_rect: RawRoiRect {
            x: 413,
            y: 250,
            width: 90,
            height: 18,
        },
    },
    AtlasSlot {
        scene: SceneType::Freestyle,
        name: "btn_mode",
        src_rect: RawRoiRect {
            x: 80,
            y: 130,
            width: 5,
            height: 5,
        },
        atlas_rect: RawRoiRect {
            x: 359,
            y: 162,
            width: 5,
            height: 5,
        },
    },
    AtlasSlot {
        scene: SceneType::OpenMatch,
        name: "btn_mode",
        src_rect: RawRoiRect {
            x: 60,
            y: 130,
            width: 5,
            height: 5,
        },
        atlas_rect: RawRoiRect {
            x: 0,
            y: 506,
            width: 5,
            height: 5,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "openmatch_mode",
        src_rect: RawRoiRect {
            x: 212,
            y: 830,
            width: 5,
            height: 5,
        },
        atlas_rect: RawRoiRect {
            x: 5,
            y: 506,
            width: 5,
            height: 5,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "openmatch_mode",
        src_rect: RawRoiRect {
            x: 312,
            y: 830,
            width: 5,
            height: 5,
        },
        atlas_rect: RawRoiRect {
            x: 10,
            y: 506,
            width: 5,
            height: 5,
        },
    },
    // 오픈매치 결과창 DJ POWER 라벨. `dj_power`는 내 패널과 함께 움직이는 확인용 슬롯이고,
    // `dj_power_probe_*`는 패널 쪽을 정하기 위해 좌우 고정 위치를 항상 복사하는 탐지 슬롯이다.
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "dj_power",
        src_rect: RawRoiRect {
            x: 216,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 329,
            y: 240,
            width: 76,
            height: 16,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "dj_power",
        src_rect: RawRoiRect {
            x: 316,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 403,
            y: 268,
            width: 76,
            height: 16,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "dj_power_probe_left",
        src_rect: RawRoiRect {
            x: 216,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 403,
            y: 284,
            width: 76,
            height: 16,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen3,
        name: "dj_power_probe_right",
        src_rect: RawRoiRect {
            x: 1396,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 207,
            y: 289,
            width: 76,
            height: 16,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "dj_power_probe_left",
        src_rect: RawRoiRect {
            x: 316,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 283,
            y: 289,
            width: 76,
            height: 16,
        },
    },
    AtlasSlot {
        scene: SceneType::ResultOpen2,
        name: "dj_power_probe_right",
        src_rect: RawRoiRect {
            x: 1296,
            y: 952,
            width: 76,
            height: 16,
        },
        atlas_rect: RawRoiRect {
            x: 97,
            y: 299,
            width: 76,
            height: 16,
        },
    },
];
/// 1080p 프레임(`CapturedFrame`)에서 43개 ROI 슬롯을 복사하여
/// 512x512 정적 아틀라스 프레임을 CPU 상에서 생성합니다.
///
/// 이는 CPU 오프라인 검증 및 테스트 하네스를 위한 무손실 가상 아틀라스 빌더입니다.
pub fn build_virtual_atlas(frame: &CapturedFrame) -> CapturedFrame {
    build_virtual_atlas_for_side(frame, PanelSide::Left)
}

/// 캡처가 `side` 쪽 결과창 패널을 복사할 때와 같은 가상 아틀라스를 만든다.
pub fn build_virtual_atlas_for_side(frame: &CapturedFrame, side: PanelSide) -> CapturedFrame {
    let mut atlas_bgra = vec![0u8; (ATLAS_WIDTH * ATLAS_HEIGHT * 4) as usize];
    let frame_w = frame.width;
    let frame_h = frame.height;
    let atlas_stride = (ATLAS_WIDTH * 4) as usize;
    let src_stride = (frame_w * 4) as usize;

    for slot in &ATLAS_SLOTS {
        let src = slot.src_rect_for(side);
        let sx = src.x;
        let sy = src.y;
        let sw = src.width;
        let sh = src.height;

        let ax = slot.atlas_rect.x;
        let ay = slot.atlas_rect.y;

        if sx < 0 || sy < 0 || sx + sw > frame_w || sy + sh > frame_h {
            continue;
        }

        let copy_bytes = (sw * 4) as usize;
        for row in 0..sh {
            let src_y = (sy + row) as usize;
            let dst_y = (ay + row) as usize;

            let src_idx = (src_y * src_stride) + (sx as usize * 4);
            let dst_idx = (dst_y * atlas_stride) + (ax as usize * 4);

            atlas_bgra[dst_idx..dst_idx + copy_bytes]
                .copy_from_slice(&frame.bgra[src_idx..src_idx + copy_bytes]);
        }
    }

    CapturedFrame {
        width: ATLAS_WIDTH as i32,
        height: ATLAS_HEIGHT as i32,
        bgra: atlas_bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_slots_within_atlas_bounds() {
        for slot in &ATLAS_SLOTS {
            assert!(
                slot.atlas_rect.x >= 0,
                "Slot {} ({:?}) negative atlas x: {}",
                slot.name,
                slot.scene,
                slot.atlas_rect.x
            );
            assert!(
                slot.atlas_rect.y >= 0,
                "Slot {} ({:?}) negative atlas y: {}",
                slot.name,
                slot.scene,
                slot.atlas_rect.y
            );
            assert!(
                slot.atlas_rect.x + slot.atlas_rect.width <= ATLAS_WIDTH as i32,
                "Slot {} ({:?}) exceeds ATLAS_WIDTH: {} + {} = {} > {}",
                slot.name,
                slot.scene,
                slot.atlas_rect.x,
                slot.atlas_rect.width,
                slot.atlas_rect.x + slot.atlas_rect.width,
                ATLAS_WIDTH
            );
            assert!(
                slot.atlas_rect.y + slot.atlas_rect.height <= ATLAS_HEIGHT as i32,
                "Slot {} ({:?}) exceeds ATLAS_HEIGHT: {} + {} = {} > {}",
                slot.name,
                slot.scene,
                slot.atlas_rect.y,
                slot.atlas_rect.height,
                slot.atlas_rect.y + slot.atlas_rect.height,
                ATLAS_HEIGHT
            );
        }
    }

    #[test]
    fn test_no_overlapping_slots_in_atlas() {
        for (i, s1) in ATLAS_SLOTS.iter().enumerate() {
            let r1 = s1.atlas_rect;
            for s2 in ATLAS_SLOTS.iter().skip(i + 1) {
                let r2 = s2.atlas_rect;

                let overlap = !(r1.x + r1.width <= r2.x
                    || r2.x + r2.width <= r1.x
                    || r1.y + r1.height <= r2.y
                    || r2.y + r2.height <= r1.y);

                assert!(
                    !overlap,
                    "Overlap detected between slot {} ({:?}) at {:?} and slot {} ({:?}) at {:?}",
                    s1.name, s1.scene, r1, s2.name, s2.scene, r2
                );
            }
        }
    }

    #[test]
    fn test_positive_slot_dimensions() {
        for slot in &ATLAS_SLOTS {
            assert!(slot.src_rect.width > 0);
            assert!(slot.src_rect.height > 0);
            assert_eq!(slot.src_rect.width, slot.atlas_rect.width);
            assert_eq!(slot.src_rect.height, slot.atlas_rect.height);
        }
    }
}
