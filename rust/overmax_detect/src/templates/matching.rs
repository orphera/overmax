use overmax_frame::ImageView;
use overmax_core::{Difficulty, Mode};

/// Rate 영역을 Pure Rust CV 템플릿 매칭으로 감지합니다.
pub fn detect_rate(rate: &ImageView) -> Option<f32> {
    match read_rate(rate) {
        RateReading::Valid(value) => Some(value),
        RateReading::Zero | RateReading::Unreadable => None,
    }
}

/// Rate 영역 판독 결과. 선곡 화면은 기록 없는 패턴을 `0.00%`로 표시하므로,
/// 이를 "읽기 실패"와 구분해 돌려준다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RateReading {
    /// 유효 범위(`MIN_VALID_RATE`..=100) 안의 Rate
    Valid(f32),
    /// 정확히 `0.00`으로 읽힘 (기록 없음)
    Zero,
    /// 그 외 (매칭 실패, 범위 밖 값, 불완전한 문자열)
    Unreadable,
}

/// Rate 영역을 템플릿 매칭 1회로 판독한다.
pub fn read_rate(rate: &ImageView) -> RateReading {
    let Some(matched_str) = match_digits_template(rate, super::digit::DIGIT_TEMPLATES_RATE) else {
        return RateReading::Unreadable;
    };
    classify_rate_text(&matched_str)
}

fn classify_rate_text(matched_str: &str) -> RateReading {
    if matched_str.is_empty() {
        return RateReading::Unreadable;
    }
    // 템플릿 매칭 결과에서 ?를 제거하고 파싱 시도
    let clean_str = matched_str.replace('?', "");
    if let Some(value) = parse_rate_text(&clean_str) {
        return RateReading::Valid(value);
    }
    // `?`가 섞인 불완전한 판독은 0으로 단정하지 않는다
    if !matched_str.contains('?') && matched_str.trim_end_matches('%') == "0.00" {
        return RateReading::Zero;
    }
    RateReading::Unreadable
}

/// Score 영역을 템플릿 매칭을 통해 정수로 직접 누적하여 파싱합니다 (Zero String Allocation).
pub fn detect_score(score: &ImageView) -> Option<u32> {
    let w = score.width;
    let h = score.height;
    let region = score.to_image_region();
    let overmax_cv::Binarized { binary, luma } = overmax_cv::binarize_by_global_contrast(
        &region.bgra,
        w,
        h,
        overmax_cv::LumaMethod::MaxRGB,
    )
    .ok()?;

    let segments = overmax_cv::segment_characters(&binary, w, h);
    if segments.len() != 6 && segments.len() != 7 {
        return None;
    }

    let mut score_val = 0u32;
    let mut char_luma = Vec::with_capacity(32 * h);

    for &(x1, x2) in &segments {
        let char_w = x2 - x1;
        let char_h = h;
        char_luma.resize(char_w * char_h, 0);
        for y in 0..char_h {
            for x in 0..char_w {
                char_luma[y * char_w + x] = luma[y * w + (x1 + x)];
            }
        }

        let matched = overmax_cv::match_character_soft(
            &char_luma,
            char_w,
            char_h,
            super::digit::DIGIT_TEMPLATES_SCORE,
        )?;

        let digit = matched.0.to_digit(10)?;
        score_val = score_val * 10 + digit;
    }

    if score_val <= 1_000_000 {
        Some(score_val)
    } else {
        None
    }
}

/// Freestyle 결과창 모드 영역을 템플릿 매칭으로 판독합니다.
pub fn detect_freestyle_mode(mode_img: &ImageView) -> Option<Mode> {
    let binary = binarize_by_contrast(mode_img)?;
    let size = (mode_img.width, mode_img.height);
    match_mask(&binary, size, &super::result_mode::RESULT_MODE_TEMPLATES, 0.75)
}

/// 결과 화면 전용 난이도 패널 영역을 템플릿 매칭으로 감지합니다.
pub fn detect_result_difficulty(diff_img: &ImageView) -> Option<Difficulty> {
    let binary = binarize_by_contrast(diff_img)?;
    let size = (diff_img.width, diff_img.height);
    match_mask(&binary, size, &super::result_diff::RESULT_DIFF_TEMPLATES, 0.80)
}

/// 스크린샷 33장을 720p~4K로 읽으면 언제나 맞는 난이도가 가장 높고, 다른 난이도는 0.67 이하다
const OPEN_DIFF_MIN: f32 = 0.70;

/// 오픈매치 결과 화면 전용 난이도 영역을 템플릿 매칭으로 감지합니다.
/// 배경이 비치는 자리라 주변 밝기를 기준으로 이진화한다.
pub fn detect_openmatch_result_difficulty(diff_img: &ImageView) -> Option<Difficulty> {
    let binary = overmax_cv::adaptive_threshold_bradley_roth(
        &diff_img.to_image_region().bgra,
        diff_img.width,
        diff_img.height,
        overmax_cv::LumaMethod::Average,
        80,
        0.03,
    )
    .ok()?;
    let size = (diff_img.width, diff_img.height);
    match_mask(&binary, size, &super::result_diff::RESULT_DIFF_OPEN_TEMPLATES, OPEN_DIFF_MIN)
}

fn binarize_by_contrast(img: &ImageView) -> Option<Vec<u8>> {
    let region = img.to_image_region();
    let method = overmax_cv::LumaMethod::Average;
    overmax_cv::binarize_by_global_contrast(&region.bgra, img.width, img.height, method)
        .ok()
        .map(|image| image.binary)
}

pub fn match_digits_template(
    img: &ImageView,
    cv_templates: &[overmax_cv::CvTemplate],
) -> Option<String> {
    let w = img.width;
    let h = img.height;

    let region = img.to_image_region();
    let binary = overmax_cv::binarize_by_global_contrast(
        &region.bgra,
        w,
        h,
        overmax_cv::LumaMethod::MaxRGB,
    )
    .ok()?
    .binary;

    let segments = overmax_cv::segment_characters(&binary, w, h);

    let mut matched_str = String::with_capacity(segments.len());
    let mut char_bin = Vec::with_capacity(32 * h);
    for &(x1, x2) in &segments {
        let char_w = x2 - x1;
        let char_h = h;
        char_bin.resize(char_w * char_h, 0);
        for y in 0..char_h {
            for x in 0..char_w {
                char_bin[y * char_w + x] = binary[y * w + (x1 + x)];
            }
        }

        if let Some((ch, _score)) =
            overmax_cv::match_character(&char_bin, char_w, char_h, cv_templates)
        {
            if ch.is_ascii_digit() || ch == '.' || ch == '%' {
                matched_str.push(ch);
            }
        } else {
            matched_str.push('?');
        }
    }

    Some(matched_str)
}

/// 이진화한 이미지를 템플릿 크기로 맞춰 가장 비슷한 것을 고른다. 점수는 같은 픽셀의 비율이다.
fn match_mask<T: Copy + std::fmt::Display>(
    binary: &[u8],
    (width, height): (usize, usize),
    templates: &[super::MaskTemplate<T>],
    min_score: f32,
) -> Option<T> {
    // 글자가 없는 화면은 글자가 가는 템플릿(SC)과 90% 넘게 같다
    if binary.iter().filter(|&&pixel| pixel == 1).count() < 20 {
        return None;
    }
    let score = |t: &super::MaskTemplate<T>| {
        let mut resized = vec![0u8; t.width * t.height];
        overmax_cv::resize_binary_nearest_into(
            binary, width, height, &mut resized, t.width, t.height,
        );
        let rows = resized.chunks_exact(t.width).zip(t.mask.chunks_exact(t.width));
        let pixels = rows.flat_map(|(a, b)| a.iter().zip(b).skip(t.skip_left));
        let same = pixels.filter(|(a, b)| a == b).count();
        same as f32 / ((t.width - t.skip_left) * t.height) as f32
    };
    let (value, score) = templates
        .iter()
        .map(|t| (t.value, score(t)))
        .reduce(|best, next| if next.1 > best.1 { next } else { best })?;
    if score <= min_score {
        debug_println!(
            "      [detect] no result mode/diff: best \"{}\" {:.3} (needs {})",
            value, score, min_score
        );
        return None;
    }
    Some(value)
}

/// 점수에서 구한 rate (소수 둘째 자리 아래는 버린다). 유효 범위 밖이면 `None`.
pub(crate) fn rate_from_score(score: u32) -> Option<f32> {
    rate_from_hundredths(score / 100)
}

fn rate_from_hundredths(hundredths: u32) -> Option<f32> {
    let rate = hundredths as f32 / 100.0;
    (crate::play_state::MIN_VALID_RATE..=100.0).contains(&rate).then_some(rate)
}

fn parse_rate_text(text: &str) -> Option<f32> {
    let mut cleaned = String::new();
    let mut dot_seen = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            cleaned.push(ch);
        } else if ch == '.' && !dot_seen {
            cleaned.push(ch);
            dot_seen = true;
        }
    }
    // 소수 둘째 자리까지를 정수로 읽는다. 소수점을 놓친 "9943"은 99.43이다.
    let hundredths = match cleaned.split_once('.') {
        Some((whole, fraction)) => {
            let digits = fraction.chars().chain("00".chars()).take(2);
            format!("{whole}{}", digits.collect::<String>()).parse().ok()?
        }
        None => match cleaned.parse().ok()? {
            whole if whole <= 100 => whole * 100,
            hundredths => hundredths,
        },
    };
    rate_from_hundredths(hundredths)
}

#[cfg(test)]
mod tests {
    use super::{
        classify_rate_text, detect_rate, detect_score, match_mask, parse_rate_text,
        rate_from_hundredths, rate_from_score, RateReading, OPEN_DIFF_MIN,
    };

    #[test]
    fn classifies_zero_rate_separately_from_unreadable() {
        assert_eq!(classify_rate_text("0.00%"), RateReading::Zero);
        assert_eq!(classify_rate_text("0.00"), RateReading::Zero);
        assert_eq!(classify_rate_text("99.43%"), RateReading::Valid(99.43));
        assert_eq!(classify_rate_text(""), RateReading::Unreadable);
        assert_eq!(classify_rate_text("0.?0%"), RateReading::Unreadable);
        assert_eq!(classify_rate_text("0.0%"), RateReading::Unreadable);
        assert_eq!(classify_rate_text("75.12%"), RateReading::Unreadable);
    }

    #[test]
    fn parses_rate_text_like_python_path() {
        assert_eq!(parse_rate_text("99.43%"), Some(99.43));
        assert_eq!(parse_rate_text("100.00"), Some(100.0));
        assert_eq!(parse_rate_text("101.0"), None);
        assert_eq!(parse_rate_text("9412%"), Some(94.12));
        assert_eq!(parse_rate_text("10000"), Some(100.0));
        assert_eq!(parse_rate_text("100"), Some(100.0));
        assert_eq!(parse_rate_text("99.4"), Some(99.4));
        assert_eq!(parse_rate_text("99.289%"), Some(99.28));
        assert_eq!(parse_rate_text("99.281"), Some(99.28));
        assert_eq!(parse_rate_text("99.280"), Some(99.28));
    }

    /// 글자가 흐려도 배경 열을 많이 빼는 난이도(SC)로 기울면 안 된다.
    #[test]
    fn a_worn_difficulty_is_still_itself() {
        for t in &crate::templates::result_diff::RESULT_DIFF_OPEN_TEMPLATES {
            // 다섯 줄마다 한 줄이 지워진 글자: 같은 픽셀이 80% 안팎
            let mut worn = t.mask.to_vec();
            for row in worn.chunks_exact_mut(t.width).skip(2).step_by(5) {
                row.iter_mut().for_each(|pixel| *pixel ^= 1);
            }
            let templates = &crate::templates::result_diff::RESULT_DIFF_OPEN_TEMPLATES;
            let size = (t.width, t.height);
            assert_eq!(match_mask(&worn, size, templates, OPEN_DIFF_MIN), Some(t.value));
        }
    }

    /// f32로 나누고 버리면 80.02가 80.01이 되는 값이 있다.
    #[test]
    fn every_rate_text_keeps_its_last_digit() {
        for hundredths in 8000..=10000u32 {
            let text = format!("{}.{:02}%", hundredths / 100, hundredths % 100);
            let rate = parse_rate_text(&text).unwrap();
            assert_eq!(format!("{rate:.2}%"), text);
            assert_eq!(rate_from_score(hundredths * 100), Some(rate));
            assert_eq!(rate_from_score(hundredths * 100 + 99), rate_from_hundredths(hundredths));
        }
        assert_eq!(rate_from_score(799_999), None);
    }

    fn read_gray<T>(gray: &[u8], width: usize, read: fn(&overmax_frame::ImageView) -> T) -> T {
        let bgra: Vec<u8> = gray.iter().flat_map(|&v| [v, v, v, 255]).collect();
        read(&overmax_frame::ImageView {
            data: &bgra,
            width,
            height: gray.len() / width,
            stride: width * 4,
            offset: 0,
        })
    }

    /// 1080p 화면을 1600x900으로 줄인 점수 칸. 템플릿의 몸통 높이가 제각각이면 8을 0으로 읽는다.
    #[test]
    fn an_8_is_not_a_0_on_a_900p_song_select_screen() {
        let freestyle = include_bytes!("digit/freestyle_900p-989800-086x020.gray");
        let open_match = include_bytes!("digit/open_match_900p-998400-088x016.gray");
        assert_eq!(read_gray(freestyle, 86, detect_score), Some(989_800));
        assert_eq!(read_gray(open_match, 88, detect_score), Some(998_400));
    }

    /// 위와 같은 화면의 rate 칸
    #[test]
    fn the_rate_is_read_on_a_900p_song_select_screen() {
        let freestyle = include_bytes!("digit/freestyle_900p_rate-9898-087x019.gray");
        let open_match = include_bytes!("digit/open_match_900p_rate-9928-086x016.gray");
        assert_eq!(read_gray(freestyle, 87, detect_rate), Some(98.98));
        assert_eq!(read_gray(open_match, 86, detect_rate), Some(99.28));
    }
    #[test]
    fn masks_match_their_declared_size() {
        fn check<T>(templates: &[crate::templates::MaskTemplate<T>]) {
            for t in templates {
                assert_eq!(t.mask.len(), t.width * t.height);
            }
        }
        check(&crate::templates::result_mode::RESULT_MODE_TEMPLATES);
        check(&crate::templates::result_diff::RESULT_DIFF_TEMPLATES);
        check(&crate::templates::result_diff::RESULT_DIFF_OPEN_TEMPLATES);
    }

    #[test]
    fn matches_digit_templates_accurately() {
        for &template_set in &[
            crate::templates::digit::DIGIT_TEMPLATES_SCORE,
            crate::templates::digit::DIGIT_TEMPLATES_RATE,
        ] {
            for t in template_set {
                // CvTemplate의 규칙: 32행이고 위아래가 비어 있다
                assert_eq!((t.height, t.mask.len()), (32, t.width * 32));
                let blank = |y: usize| t.mask[y * t.width..][..t.width].iter().all(|&p| p == 0);
                assert!(blank(0) && blank(31), "Template without padding: '{}'", t.char_val);

                let matched = overmax_cv::match_character(t.mask, t.width, t.height, template_set);
                assert!(matched.is_some(), "Failed to match digit template: '{}'", t.char_val);
                let (matched_char, score) = matched.unwrap();
                assert_eq!(matched_char, t.char_val, "Mismatched char for template '{}'", t.char_val);
                assert!((score - 1.0).abs() < 1e-4, "Score for perfect template should be 1.0");
            }
        }
    }
}
