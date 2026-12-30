//! `overmax_data`의 이미지 인덱스(`ImageIndexDb` + `JacketMatcher`)를
//! 감지 쪽 `JacketIndex` 경계에 연결하는 어댑터.

use overmax_data::{ImageIndexDb, JacketMatcher};
use overmax_detect::{JacketHit, JacketIndex};
use overmax_frame::ImageRegion;

pub struct ImageIndexJacket {
    db: ImageIndexDb,
    matcher: JacketMatcher,
}

impl ImageIndexJacket {
    pub fn new(db: ImageIndexDb) -> Self {
        let matcher = db.matcher();
        Self { db, matcher }
    }

    pub fn db_mut(&mut self) -> &mut ImageIndexDb {
        &mut self.db
    }
}

impl JacketIndex for ImageIndexJacket {
    #[inline]
    fn is_ready(&self) -> bool {
        self.db.is_ready()
    }

    #[inline]
    fn match_jacket(&self, jacket: &ImageRegion) -> Option<JacketHit> {
        let (width, height) = (jacket.width as usize, jacket.height as usize);
        let found = self.matcher.match_jacket(&jacket.bgra, width, height, 4)?;
        // 인덱스의 이미지 ID는 곡 ID를 글자로 적은 것이다
        Some(JacketHit {
            song_id: found.image_id.parse().ok()?,
            similarity: found.similarity,
        })
    }
}

impl From<ImageIndexDb> for ImageIndexJacket {
    fn from(db: ImageIndexDb) -> Self {
        Self::new(db)
    }
}
