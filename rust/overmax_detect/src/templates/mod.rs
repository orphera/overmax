pub mod colors;
pub(crate) mod gameplay_scene;
pub mod result_panel;
#[rustfmt::skip]
pub mod digit;

#[rustfmt::skip]
pub mod matching;
#[rustfmt::skip]
pub mod result_diff;
#[rustfmt::skip]
pub mod result_mode;

/// 결과창의 모드·난이도 표시를 이진화한 견본.
pub struct MaskTemplate<T: 'static> {
    pub value: T,
    pub width: usize,
    pub height: usize,
    /// 비교하지 않고 맞은 것으로 세는 왼쪽 열의 수
    pub skip_left: usize,
    pub mask: &'static [u8],
}

pub use colors::*;
pub use matching::*;
