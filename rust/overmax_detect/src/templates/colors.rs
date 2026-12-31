//! Reference Button Mode Colors for Song Select & Result Recognition.

use overmax_cv::Bgr;

/// Representative Freestyle Button Mode Reference Colors for Color Bar [4B, 5B, 6B, 8B]
pub const FREESTYLE_RESULT_MODE_COLORS: [Bgr; 4] = [
    Bgr::from_rgb_hex(0x34D476), // 4B #34D476
    Bgr::from_rgb_hex(0x48BCE1), // 5B #48BCE1
    Bgr::from_rgb_hex(0xDF923B), // 6B #DF923B
    Bgr::from_rgb_hex(0x8592F4), // 8B #8592F4
];

/// Representative Freestyle Button Mode Reference Colors [4B, 5B, 6B, 8B]
pub const FREESTYLE_MODE_COLORS: [Bgr; 4] = [
    Bgr::from_rgb_hex(0x0E4960), // 4B #0E4960
    Bgr::from_rgb_hex(0x44A9C6), // 5B #44A9C6
    Bgr::from_rgb_hex(0xED9430), // 6B #ED9430
    Bgr::from_rgb_hex(0x1D1431), // 8B #1D1431
];

/// Representative OpenMatch Button Mode Reference Colors [4B, 5B, 6B, 8B]
/// 결과창 모드 칸의 왼쪽 위, 테두리에서 4px 안쪽의 색 (샘플 33장 평균).
pub const OPENMATCH_MODE_COLORS: [Bgr; 4] = [
    Bgr::from_rgb_hex(0x066450), // 4B #066450
    Bgr::from_rgb_hex(0x3A7782), // 5B #3A7782
    Bgr::from_rgb_hex(0xC07413), // 6B #C07413
    Bgr::from_rgb_hex(0x3F3D91), // 8B #3F3D91
];
