use crate::store::image_index::{ImageEntry, ImageMatch};
use overmax_cv::Bgr;
use std::borrow::Cow;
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
        let data = &*without_favorite_mark(data, width, height, channels);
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

/// 즐겨찾기 표시(왼쪽 위의 노란 삼각형)가 있으면 바로 바깥의 평균색으로 메운다.
///
/// phash는 비트마다 그림 전체를 보므로 [`JacketMatcher::HASH_MASK`]처럼 비트를 빼서는 표시를
/// 지울 수 없다. 표시의 두 변은 자켓 폭의 1/4이고, 흐린 가장자리까지 덮으려고 조금 넓게 메운다.
/// 그 자리가 원래 노란 자켓도 메우지만, 해시가 달라지는 정도는 작다.
fn without_favorite_mark(
    data: &[u8],
    width: usize,
    height: usize,
    channels: usize,
) -> Cow<'_, [u8]> {
    // 1080p의 자켓(60px)에서 잰 길이
    let scaled = |px: usize| px * width / 60;
    let (inside, filled, around) = (scaled(12), scaled(16), scaled(19));
    // 아주 작은 자켓에는 표시나 그 바깥을 볼 픽셀이 없다
    let too_small = inside == 0 || around <= filled || height < around;
    if channels < 3 || too_small || data.len() != width * height * channels {
        return Cow::Borrowed(data);
    }
    // x + y가 `from` 이상 `to` 미만인 픽셀의 자리
    let diagonal = |from: usize, to: usize| {
        (0..to).flat_map(move |y| {
            (from.saturating_sub(y)..to - y).map(move |x| (y * width + x) * channels)
        })
    };

    let (mut yellow, mut total) = (0, 0);
    for at in diagonal(0, inside) {
        let color = Bgr::from_bgra_slice(&data[at..]);
        total += 1;
        yellow += usize::from(is_mark_yellow(color));
    }
    if yellow * 10 < total * 6 {
        return Cow::Borrowed(data);
    }

    let (mut sum, mut count) = ([0u32; 3], 0);
    for at in diagonal(filled, around) {
        for (sum, &value) in sum.iter_mut().zip(&data[at..at + 3]) {
            *sum += u32::from(value);
        }
        count += 1;
    }
    let color = sum.map(|sum| (sum / count) as u8);
    let mut jacket = data.to_vec();
    for at in diagonal(0, filled) {
        jacket[at..at + 3].copy_from_slice(&color);
    }
    Cow::Owned(jacket)
}

fn is_mark_yellow(color: Bgr) -> bool {
    color.r > 170 && color.g > 120 && u16::from(color.b) + 50 < u16::from(color.g)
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

    /// 어두운 바탕에 가는 세로줄이 있는 60x60 자켓. 어두울수록 표시가 해시를 많이 바꾼다.
    fn dark_jacket() -> Vec<u8> {
        (0..60 * 60)
            .flat_map(|i| {
                let (x, y) = (i % 60, i / 60);
                let v = if x % 9 == 4 && (8..50).contains(&y) {
                    150
                } else {
                    (y / 4) as u8
                };
                [v, v, v, 255]
            })
            .collect()
    }

    fn draw_corner(jacket: &mut [u8], bgr: [u8; 3]) {
        for y in 0..15 {
            for x in 0..15 - y {
                jacket[(y * 60 + x) * 4..][..3].copy_from_slice(&bgr);
            }
        }
    }

    #[test]
    fn a_favorite_mark_does_not_hide_the_song() {
        let plain = dark_jacket();
        let (phash, dhash, ahash) = overmax_cv::compute_image_hashes(&plain, 60, 60, 4).unwrap();
        let song = ImageEntry {
            image_id: "song".to_string(),
            phash,
            dhash,
            ahash,
            grid_hist: overmax_cv::compute_grid_histogram(&plain, 60, 60, 4).unwrap(),
        };
        let similarity = |jacket: &[u8]| {
            JacketMatcher::new(Arc::new(vec![song.clone()]), 0.0)
                .match_jacket(jacket, 60, 60, 4)
                .map_or(0.0, |found| found.similarity)
        };
        let mut marked = plain.clone();
        draw_corner(&mut marked, [30, 200, 250]);
        let mut white = plain.clone();
        draw_corner(&mut white, [250, 250, 250]);

        assert!(similarity(&marked) > 0.9, "{}", similarity(&marked));
        assert!(similarity(&marked) > similarity(&white) + 0.05);
    }

    #[test]
    fn only_the_favorite_mark_is_filled() {
        let plain = dark_jacket();
        assert_eq!(*without_favorite_mark(&plain, 60, 60, 4), *plain);

        let mut marked = plain.clone();
        draw_corner(&mut marked, [30, 200, 250]);
        let filled = without_favorite_mark(&marked, 60, 60, 4);
        for (i, (a, b)) in filled.chunks(4).zip(plain.chunks(4)).enumerate() {
            if i % 60 + i / 60 >= 16 {
                assert_eq!(a, b);
            } else {
                assert!(!is_mark_yellow(Bgr::from_bgra_slice(a)));
            }
        }
    }

    #[test]
    fn a_yellow_jacket_of_any_size_is_read() {
        for size in 1..=64 {
            let yellow = [30, 200, 250, 255].repeat(size * size);
            // 메우는 색도 같은 노란색이라 그림이 그대로다
            assert_eq!(*without_favorite_mark(&yellow, size, size, 4), *yellow);
        }
    }
}
