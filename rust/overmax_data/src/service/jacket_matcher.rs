use crate::store::image_index::{ImageEntry, ImageMatch};
use std::sync::Arc;

pub struct JacketMatcher {
    entries: Arc<Vec<ImageEntry>>,
    similarity_threshold: f32,
}

impl JacketMatcher {
    /// 같은 자켓인데 가장 많이 다른 것(Fundamental 등)이 38~40비트다. 이보다 다르면 다른 곡으로 본다.
    const MAX_HASH_DISTANCE: u32 = 42;

    /// dhash와 ahash에서 견주는 비트. 선곡 화면이 덮는 곳은 뺀다:
    /// 윗줄(y=0), 오른쪽 줄(x=7), 즐겨찾기 표시(x=0, y=1).
    /// 해시는 왼쪽 위 칸이 최상위 비트이고 오른쪽 아래 칸이 최하위 비트다.
    const HASH_MASK: u64 = !(0xFF01_0101_0101_0101 | 1 << 55);
    const COMPARED_BITS: u32 = 64 + 2 * Self::HASH_MASK.count_ones();

    pub fn new(entries: Arc<Vec<ImageEntry>>, similarity_threshold: f32) -> Self {
        Self {
            entries,
            similarity_threshold,
        }
    }

    /// 가장 비슷한 자켓. 문턱값에 못 미치면 `None`.
    pub fn match_jacket(
        &self,
        data: &[u8],
        width: usize,
        height: usize,
        channels: usize,
    ) -> Option<ImageMatch> {
        if self.entries.is_empty() {
            return None;
        }
        let hashes = overmax_cv::compute_image_hashes(data, width, height, channels).ok()?;
        let grid_hist = overmax_cv::compute_grid_histogram(data, width, height, channels).ok()?;

        let mut best: Option<(&ImageEntry, f32)> = None;
        for entry in self.entries.iter() {
            let Some(similarity) = Self::similarity(entry, hashes, &grid_hist) else {
                continue;
            };
            if best.is_none_or(|(_, best)| similarity > best) {
                best = Some((entry, similarity));
            }
        }
        best.filter(|(_, similarity)| *similarity >= self.similarity_threshold)
            .map(|(entry, similarity)| ImageMatch {
                image_id: entry.image_id.clone(),
                similarity,
            })
    }

    /// 해시와 히스토그램의 유사도를 섞는다. 해시가 너무 다르면 `None`.
    fn similarity(
        entry: &ImageEntry,
        (phash, dhash, ahash): (u64, u64, u64),
        grid_hist: &[u8; 384],
    ) -> Option<f32> {
        let distance = (entry.phash ^ phash).count_ones()
            + ((entry.dhash ^ dhash) & Self::HASH_MASK).count_ones()
            + ((entry.ahash ^ ahash) & Self::HASH_MASK).count_ones();
        if distance > Self::MAX_HASH_DISTANCE {
            return None;
        }
        let hist_diff: u32 = entry
            .grid_hist
            .iter()
            .zip(grid_hist)
            .map(|(e, q)| u32::from(e.abs_diff(*q)))
            .sum();
        let hist_sim = 1.0 - (hist_diff as f32 / 4096.0).clamp(0.0, 1.0);
        let hash_sim = 1.0 - (distance as f32 / Self::COMPARED_BITS as f32);

        // 해시가 비슷할수록 히스토그램을 덜 본다. 단색 배경과 HDR에서는 밝기가 조금만 달라도
        // 히스토그램이 크게 달라진다.
        let hash_conf = (hash_sim - 0.70).clamp(0.0, 0.25) / 0.25;
        let w_hist = 0.50 - 0.25 * hash_conf;
        Some((1.0 - w_hist) * hash_sim + w_hist * hist_sim)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(image_id: &str, hash: u64) -> ImageEntry {
        ImageEntry {
            image_id: image_id.to_string(),
            phash: hash,
            dhash: hash,
            ahash: hash,
            grid_hist: overmax_cv::compute_grid_histogram(&BLACK, 8, 8, 4).unwrap(),
        }
    }

    const BLACK: [u8; 8 * 8 * 4] = [0; 8 * 8 * 4];

    #[test]
    fn the_closest_jacket_wins() {
        let entries = vec![
            entry("song-b", u64::MAX),
            entry("near", 1),
            entry("song-a", 0),
        ];
        let matcher = JacketMatcher::new(Arc::new(entries), 0.75);
        let matched = matcher.match_jacket(&BLACK, 8, 8, 4).unwrap();
        assert_eq!(matched.image_id, "song-a");
        assert!(matched.similarity >= 0.9);
    }

    #[test]
    fn covered_parts_of_the_jacket_are_not_compared() {
        assert_eq!(JacketMatcher::HASH_MASK.count_ones(), 48);
        assert_eq!(JacketMatcher::COMPARED_BITS, 160);
        // 한 칸만 밝은 그림의 해시로, 비트의 자리가 그림의 자리와 맞는지 본다.
        for cell in 0..64 {
            let (x, y) = (cell % 8, cell / 8);
            let mut image = BLACK;
            image[cell * 4..][..4].fill(255);
            let (_, _, ahash) = overmax_cv::compute_image_hashes(&image, 8, 8, 4).unwrap();
            let covered = y == 0 || x == 7 || (x, y) == (0, 1);
            assert_eq!(ahash & JacketMatcher::HASH_MASK == 0, covered, "({x}, {y})");
        }
    }
}
