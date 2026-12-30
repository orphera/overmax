use overmax_frame::ImageRegion;

/// 자켓으로 찾은 곡.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JacketHit {
    pub song_id: i32,
    pub similarity: f32,
}

/// `DetectionPipeline`이 자켓 인덱스에 요구하는 기능.
///
/// 감지 코드가 저장소 구현(`overmax_data`)에 직접 의존하지 않도록 경계를 둔다.
/// 매 프레임 경로에서 정적 디스패치로 호출된다.
pub trait JacketIndex {
    /// 인덱스에 자켓 데이터가 적재되어 매칭이 가능한지.
    fn is_ready(&self) -> bool;

    /// 자켓 그림(BGRA)과 가장 닮은 곡을 찾는다. 충분히 닮은 곡이 없으면 `None`.
    fn match_jacket(&self, jacket: &ImageRegion) -> Option<JacketHit>;
}
