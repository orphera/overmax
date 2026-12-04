use overmax_core::SceneType;
use std::collections::HashMap;

pub use overmax_frame::RawRoiRect;

#[derive(Debug, Clone)]
pub struct SceneRoiConfig {
    pub rois: HashMap<String, RawRoiRect>,
}

#[derive(Debug, Clone)]
pub struct GlobalRoiConfig {
    pub logo: RawRoiRect,
    pub rois: HashMap<String, RawRoiRect>,
    pub scenes: HashMap<SceneType, SceneRoiConfig>,
}

macro_rules! scenes {
    ( $( $scene:expr => { $( $name:expr => ($x:expr, $y:expr, $w:expr, $h:expr) ),* $(,)? } ),* $(,)? ) => {{
        let mut map = HashMap::new();
        $(
            let mut rois = HashMap::new();
            $(
                rois.insert($name.to_string(), RawRoiRect { x: $x, y: $y, width: $w, height: $h });
            )*
            map.insert($scene, SceneRoiConfig { rois });
        )*
        map
    }};
}

impl Default for GlobalRoiConfig {
    fn default() -> Self {
        let mut scenes = scenes![
            SceneType::Freestyle => {
                "jacket" => (710, 533, 60, 60),
                "rate" => (172, 583, 104, 22),
                "score" => (173, 558, 104, 24),
                "btn_mode" => (80, 130, 5, 5),
                "max_combo_badge" => (409, 585, 36, 36),
                "diff_panel" => (98, 488, 110, 28),
            },
            SceneType::OpenMatch => {
                "jacket" => (664, 533, 60, 60),
                "rate" => (197, 558, 103, 20),
                "score" => (77, 558, 106, 20),
                "btn_mode" => (60, 130, 5, 5),
                "max_combo_badge" => (398, 601, 36, 36),
                "diff_panel" => (82, 467, 116, 31),
            },
            SceneType::ResultFreestyle => {
                "jacket" => (705, 14, 60, 60),
                "rate" => (891, 608, 129, 32),
                "mode_digit" => (78, 28, 50, 68),
                "mode_colorbar" => (60, 0, 6, 96),
                "diff_panel" => (709, 86, 90, 18),
                "max_combo_badge" => (1024, 521, 75, 75),
                "score" => (759, 710, 407, 94),
            },
            SceneType::ResultOpen3 => {
                "jacket" => (705, 14, 60, 60),
                "rate" => (293, 673, 107, 30),
                "openmatch_mode" => (212, 830, 5, 5),
                "openmatch_diff" => (410, 841, 106, 18),
                "max_combo_badge" => (437, 591, 75, 75),
                "score" => (211, 753, 317, 74),
                "player_panel" => (212, 830, 316, 40),
                "dj_power" => (216, 952, 76, 16),
                "dj_power_probe_left" => (216, 952, 76, 16),
                "dj_power_probe_right" => (1396, 952, 76, 16),
            },
            SceneType::ResultOpen2 => {
                "jacket" => (705, 14, 60, 60),
                "rate" => (403, 673, 107, 31),
                "openmatch_mode" => (312, 830, 5, 5),
                "openmatch_diff" => (510, 841, 106, 18),
                "max_combo_badge" => (537, 591, 75, 75),
                "score" => (311, 753, 320, 72),
                "player_panel" => (312, 830, 316, 40),
                "dj_power" => (316, 952, 76, 16),
                "dj_power_probe_left" => (316, 952, 76, 16),
                "dj_power_probe_right" => (1296, 952, 76, 16),
            },
        ];

        // LadderMatch ROI shares same config as OpenMatch
        if let Some(open_match_config) = scenes.get(&SceneType::OpenMatch).cloned() {
            scenes.insert(SceneType::LadderMatch, open_match_config);
        }

        // Online ROI (Lobby menu, empty ROI config)
        scenes.insert(
            SceneType::Online,
            SceneRoiConfig {
                rois: HashMap::new(),
            },
        );

        Self {
            logo: RawRoiRect {
                x: 10,
                y: 10,
                width: 100,
                height: 100,
            },
            rois: HashMap::from([
                (
                    "gp_center_left".to_string(),
                    RawRoiRect {
                        x: 702,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "gp_center_right".to_string(),
                    RawRoiRect {
                        x: 1211,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "gp_left_left".to_string(),
                    RawRoiRect {
                        x: 102,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "gp_left_right".to_string(),
                    RawRoiRect {
                        x: 611,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "gp_right_left".to_string(),
                    RawRoiRect {
                        x: 1342,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "gp_right_right".to_string(),
                    RawRoiRect {
                        x: 1851,
                        y: 80,
                        width: 7,
                        height: 257,
                    },
                ),
                (
                    "pause_title".to_string(),
                    RawRoiRect {
                        x: 731,
                        y: 177,
                        width: 148,
                        height: 28,
                    },
                ),
            ]),
            scenes,
        }
    }
}
