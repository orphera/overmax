use crate::color::Bgr;
use crate::error::CvError;

pub fn validate_image(
    data: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    name: &str,
) -> Result<(), CvError> {
    if width == 0 || height == 0 || !matches!(channels, 1 | 3 | 4) {
        return Err(CvError::new(format!("{name} received invalid image shape")));
    }
    if data.len() != width * height * channels {
        return Err(CvError::new(format!(
            "{name} received unexpected byte length"
        )));
    }
    Ok(())
}

pub fn to_gray(data: &[u8], channels: usize) -> Vec<u8> {
    if channels == 1 {
        return data.to_vec();
    }

    data.chunks_exact(channels)
        .map(Bgr::from_bgra_slice)
        .map(|bgr| bgr.luma(LumaMethod::Weighted))
        .collect()
}

pub fn compute_hashes(gray: &[u8], width: usize, height: usize) -> (u64, u64, u64) {
    (
        phash(gray, width, height),
        dhash(gray, width, height),
        ahash(gray, width, height),
    )
}

pub fn resize_area_u8(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    resize_area_f32(src, sw, sh, dw, dh)
        .iter()
        .map(|value| value.round().clamp(0.0, 255.0) as u8)
        .collect()
}

pub fn resize_area_f32(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<f32> {
    let mut dst = vec![0.0; dw * dh];
    let scale_x = sw as f32 / dw as f32;
    let scale_y = sh as f32 / dh as f32;

    for y in 0..dh {
        for x in 0..dw {
            dst[y * dw + x] = area_pixel(src, sw, x, y, scale_x, scale_y);
        }
    }
    dst
}

fn ahash(gray: &[u8], width: usize, height: usize) -> u64 {
    let resized = resize_area_f32(gray, width, height, 8, 8);
    let mean = resized.iter().sum::<f32>() / resized.len() as f32;
    bits_to_u64(resized.iter().map(|value| *value > mean))
}

fn dhash(gray: &[u8], width: usize, height: usize) -> u64 {
    let resized = resize_area_f32(gray, width, height, 9, 8);
    let mut bits = Vec::with_capacity(64);
    for y in 0..8 {
        let row = y * 9;
        for x in 0..8 {
            bits.push(resized[row + x + 1] > resized[row + x]);
        }
    }
    bits_to_u64(bits.into_iter())
}

fn phash(gray: &[u8], width: usize, height: usize) -> u64 {
    let resized = resize_area_f32(gray, width, height, 32, 32);
    let coeffs = dct_2d_32(&resized);
    let low = low_dct_values(&coeffs);
    let median = median_without_dc(&low);
    bits_to_u64(low.iter().map(|value| *value > median))
}

fn bits_to_u64(bits: impl Iterator<Item = bool>) -> u64 {
    let mut val = 0u64;
    for bit in bits {
        val = (val << 1) | u64::from(bit);
    }
    val
}

fn area_pixel(src: &[u8], sw: usize, dx: usize, dy: usize, sx: f32, sy: f32) -> f32 {
    let (x0, x1) = (dx as f32 * sx, (dx + 1) as f32 * sx);
    let (y0, y1) = (dy as f32 * sy, (dy + 1) as f32 * sy);
    let mut sum = 0.0;
    let mut area = 0.0;

    for y in y0.floor() as usize..y1.ceil() as usize {
        for x in x0.floor() as usize..x1.ceil() as usize {
            let weight = overlap(x0, x1, x as f32) * overlap(y0, y1, y as f32);
            sum += f32::from(src[y * sw + x]) * weight;
            area += weight;
        }
    }
    sum / area.max(f32::EPSILON)
}

fn overlap(start: f32, end: f32, idx: f32) -> f32 {
    end.min(idx + 1.0) - start.max(idx)
}

fn dct_2d_32(src: &[f32]) -> Vec<f32> {
    let mut tmp = vec![0.0; 32 * 32];
    let mut out = vec![0.0; 32 * 32];
    for y in 0..32 {
        dct_1d_32(&src[y * 32..y * 32 + 32], &mut tmp[y * 32..y * 32 + 32]);
    }
    for x in 0..32 {
        copy_dct_column(&tmp, &mut out, x);
    }
    out
}

fn copy_dct_column(tmp: &[f32], out: &mut [f32], x: usize) {
    let col = column_32(tmp, x);
    let mut coeffs = [0.0; 32];
    dct_1d_32(&col, &mut coeffs);
    for y in 0..32 {
        out[y * 32 + x] = coeffs[y];
    }
}

fn dct_1d_32(src: &[f32], out: &mut [f32]) {
    for (k, value) in out.iter_mut().enumerate().take(32) {
        let alpha = if k == 0 { 0.176_776_69 } else { 0.25 };
        *value = alpha * dct_sum(src, k);
    }
}

fn dct_sum(src: &[f32], k: usize) -> f32 {
    (0..32)
        .map(|n| {
            let angle = std::f32::consts::PI * (2 * n + 1) as f32 * k as f32 / 64.0;
            src[n] * angle.cos()
        })
        .sum()
}

fn column_32(src: &[f32], x: usize) -> [f32; 32] {
    let mut col = [0.0; 32];
    for y in 0..32 {
        col[y] = src[y * 32 + x];
    }
    col
}

fn low_dct_values(coeffs: &[f32]) -> Vec<f32> {
    (0..8)
        .flat_map(|y| (0..8).map(move |x| coeffs[y * 32 + x]))
        .collect()
}

fn median_without_dc(values: &[f32]) -> f32 {
    let mut sorted = values[1..].to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    sorted[sorted.len() / 2]
}

/// 이미지 가장자리에서 `margin`만큼 안쪽에 그린 사각형의 네 변에서 밝기 차이의 평균을 구한다.
/// 변의 양옆 1px을 비교하므로 `margin`은 2 이상이어야 한다. 사각형이 너무 작으면 0이다.
pub fn detect_rect_edges(
    data: &[u8],
    width: usize,
    height: usize,
    margin: usize,
) -> Result<f32, CvError> {
    validate_image(data, width, height, 4, "detect_rect_edges")?;
    if margin < 2 {
        return Err(CvError::new(
            "detect_rect_edges needs a margin of 2 or more",
        ));
    }
    if width <= margin * 2 + 4 || height <= margin * 2 + 4 {
        return Ok(0.0);
    }
    let gray = to_gray(data, 4);

    let mut sum_diff = 0.0;
    let mut count = 0;

    let x_left = margin;
    let x_right = width - margin;
    let y_top = margin;
    let y_bottom = height - margin;

    // 1. 좌측 및 우측 수직 경계선 엣지 감지
    for y in y_top..y_bottom {
        // 좌측 경계선
        let idx_left = y * width + x_left;
        let diff_left = (f32::from(gray[idx_left + 1]) - f32::from(gray[idx_left - 1])).abs();
        sum_diff += diff_left;
        count += 1;

        // 우측 경계선
        let idx_right = y * width + x_right;
        let diff_right = (f32::from(gray[idx_right + 1]) - f32::from(gray[idx_right - 1])).abs();
        sum_diff += diff_right;
        count += 1;
    }

    // 2. 상단 및 하단 수평 경계선 엣지 감지
    for x in x_left..x_right {
        // 상단 경계선
        let idx_top = y_top * width + x;
        let diff_top = (f32::from(gray[idx_top + width]) - f32::from(gray[idx_top - width])).abs();
        sum_diff += diff_top;
        count += 1;

        // 하단 경계선
        let idx_bottom = y_bottom * width + x;
        let diff_bottom =
            (f32::from(gray[idx_bottom + width]) - f32::from(gray[idx_bottom - width])).abs();
        sum_diff += diff_bottom;
        count += 1;
    }

    Ok(sum_diff / count as f32)
}

#[derive(Debug, Clone, Copy)]
pub struct CvTemplate<'a> {
    pub char_val: char,
    pub width: usize,
    pub height: usize,
    pub mask: &'a [u8],
}

pub fn resize_binary_nearest_into(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dw: usize,
    dh: usize,
) {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || dst.len() < dw * dh || src.len() < sw * sh {
        return;
    }
    for dy in 0..dh {
        let sy = (dy * sh) / dh;
        let sy_clamped = sy.min(sh - 1);
        let src_row = sy_clamped * sw;
        let dst_row = dy * dw;
        for dx in 0..dw {
            let sx = (dx * sw) / dw;
            let sx_clamped = sx.min(sw - 1);
            dst[dst_row + dx] = src[src_row + sx_clamped];
        }
    }
}

pub fn segment_characters(binary: &[u8], width: usize, height: usize) -> Vec<(usize, usize)> {
    if width == 0 || height == 0 || binary.len() < width * height {
        return Vec::new();
    }

    const MAX_STACK_WIDTH: usize = 512;
    let mut stack_proj = [0u32; MAX_STACK_WIDTH];
    let mut heap_proj;

    let col_proj: &mut [u32] = if width <= MAX_STACK_WIDTH {
        &mut stack_proj[..width]
    } else {
        heap_proj = vec![0u32; width];
        &mut heap_proj[..]
    };

    for x in 0..width {
        let mut sum = 0u32;
        for y in 0..height {
            if binary[y * width + x] > 0 {
                sum += 1;
            }
        }
        col_proj[x] = sum;
    }

    let mut segments = Vec::with_capacity(8);
    let mut in_char = false;
    let mut start_x = 0;

    // 켜진 픽셀 임계값 (노이즈 방지를 위해 1열당 높이에 비례한 최소 픽셀 활성화하여 배경 잔여 노이즈 컷)
    // 숫자 '1'의 하단 가로 받침대(Base Serif, 높이 ~6px)가 잘려나가지 않도록 height / 25 (최소 1px) 적용
    let col_threshold = ((height / 25).max(1)) as u32;

    for (x, &col_sum) in col_proj.iter().enumerate().take(width) {
        let active = col_sum >= col_threshold;
        if active && !in_char {
            start_x = x;
            in_char = true;
        } else if !active && in_char {
            let end_x = x;
            if end_x - start_x >= 2 {
                segments.push((start_x, end_x));
            }
            in_char = false;
        }
    }

    if in_char {
        let end_x = width;
        if end_x - start_x >= 2 {
            segments.push((start_x, end_x));
        }
    }

    segments
}

/// 글자는 32행 캔버스에 놓고 비교한다. 글꼴 템플릿은 가운데 24행에 글자 몸통이 있고
/// 위아래 4행은 비어 있다.
const CANVAS_H: usize = 32;
const BODY_TOP: usize = 4;
const BODY_H: usize = 24;

/// 캔버스에 놓인 글자. `width`는 비율에 맞춘 폭이고 최대 32다.
struct Glyph {
    canvas: [u8; CANVAS_H * 32],
    width: usize,
}

impl Glyph {
    /// 글자 칸(`char_w` x `char_h`)에서 `ink` 이상인 픽셀을 글자로 보고 캔버스에 놓는다.
    /// `fit_body`이면 글자 몸통의 높이를 템플릿에 맞춘다. 글자가 없으면 `None`.
    fn place(
        cell: &[u8],
        char_w: usize,
        char_h: usize,
        ink: u8,
        background: u8,
        fit_body: bool,
    ) -> Option<Self> {
        let has_ink = |y: &usize| cell[y * char_w..][..char_w].iter().any(|&v| v >= ink);
        let top = (0..char_h).find(has_ink)?;
        let bottom = (0..char_h).rfind(has_ink)?;
        let body_h = bottom - top + 1;

        // 원본의 (시작 행, 행 수)를 캔버스의 (시작 행, 행 수)로 옮긴다.
        let ((src_y, src_h), (dst_y, dst_h)) = if fit_body && body_h >= 10 {
            // 숫자: ROI의 여백과 상관없이 몸통끼리 비교한다.
            ((top, body_h), (BODY_TOP, BODY_H))
        } else {
            // 소수점처럼 작은 기호: 칸 안의 높이가 곧 뜻이므로 칸 전체를 그대로 옮긴다.
            ((0, char_h), (0, CANVAS_H))
        };
        let width = (char_w as f32 * dst_h as f32 / src_h as f32).round() as usize;
        let width = width.clamp(1, 32);

        let mut canvas = [background; CANVAS_H * 32];
        for y in 0..dst_h {
            let src = &cell[(src_y + y * src_h / dst_h) * char_w..][..char_w];
            let dst = &mut canvas[(dst_y + y) * width..][..width];
            for (x, pixel) in dst.iter_mut().enumerate() {
                *pixel = src[x * char_w / width];
            }
        }
        Some(Self { canvas, width })
    }

    fn pixels(&self) -> &[u8] {
        &self.canvas[..CANVAS_H * self.width]
    }

    /// 폭이 비슷한 템플릿 중 점수가 가장 높은 것을 고른다. `min_score`보다 낮으면 `None`.
    fn best_match(
        &self,
        templates: &[CvTemplate],
        min_score: f32,
        score: impl Fn(&CvTemplate) -> f32,
    ) -> Option<(char, f32)> {
        let mut best = None;
        let mut best_score = 0.0f32;
        for t in templates {
            if t.width.abs_diff(self.width) > 6
                || t.width == 0
                || t.height == 0
                || t.mask.len() < t.width * t.height
            {
                continue;
            }
            let score = score(t);
            if score > best_score {
                best_score = score;
                best = Some((t.char_val, score));
            }
        }
        best.filter(|_| best_score >= min_score)
    }
}

impl CvTemplate<'_> {
    /// 폭을 `width`로 맞춰 캔버스의 `y`행 자리를 읽은 전경 여부.
    fn row(&self, y: usize, width: usize) -> impl Iterator<Item = bool> + '_ {
        let row = &self.mask[(y * self.height / CANVAS_H) * self.width..][..self.width];
        (0..width).map(move |x| row[x * self.width / width] > 0)
    }
}

/// 템플릿들이 위아래를 비운 글꼴 템플릿인지 확인한다.
fn is_padded_font(templates: &[CvTemplate]) -> bool {
    templates.first().is_some_and(|t| {
        t.height == 32
            && t.mask.len() >= t.width * 32
            && t.mask[..t.width].iter().all(|&p| p == 0)
            && t.mask[31 * t.width..32 * t.width].iter().all(|&p| p == 0)
    })
}

/// 이진화한 글자 칸을 템플릿과 비교한다. 점수는 전경 여부가 같은 픽셀의 비율이다.
pub fn match_character(
    char_bin: &[u8],
    char_w: usize,
    char_h: usize,
    templates: &[CvTemplate],
) -> Option<(char, f32)> {
    let cell = char_bin.get(..char_w * char_h)?;
    let fit_body = char_h != 32 && is_padded_font(templates);
    let glyph = Glyph::place(cell, char_w, char_h, 1, 0, fit_body)?;
    let total = glyph.pixels().len() as f32;

    glyph.best_match(templates, 0.65, |t| {
        let mut same = 0usize;
        for (y, row) in glyph.pixels().chunks_exact(glyph.width).enumerate() {
            for (&pixel, ink) in row.iter().zip(t.row(y, glyph.width)) {
                same += usize::from((pixel > 0) == ink);
            }
        }
        same as f32 / total
    })
}

/// 이진화하지 않은 휘도로 글자 칸을 템플릿과 비교한다. 점수는 ZNCC(정규화 상관계수)다.
///
/// 획이 흐려져 옅어져도 밝기의 비율이 남으므로 '8'의 허리선이나 왼쪽 획이 약해진 글자를
/// '0'이나 '3'으로 읽지 않는다.
pub fn match_character_soft(
    char_luma: &[u8],
    char_w: usize,
    char_h: usize,
    templates: &[CvTemplate],
) -> Option<(char, f32)> {
    let cell = char_luma.get(..char_w * char_h)?;
    let min = *cell.iter().min()?;
    let contrast = cell.iter().max()? - min;
    if contrast < 15 {
        return None; // 글자와 배경을 구분할 수 없는 평탄한 영역
    }

    let ink = min + (contrast as f32 * 0.35).round() as u8;
    let fit_body = char_h != 32 && is_padded_font(templates);
    let glyph = Glyph::place(cell, char_w, char_h, ink, min, fit_body)?;

    // 칸의 가장 어두운 곳을 0, 가장 밝은 곳을 255로 편다.
    let scale = 255.0 / contrast as f32;
    let mut luma = [0.0f32; CANVAS_H * 32];
    let luma = &mut luma[..glyph.pixels().len()];
    for (value, &pixel) in luma.iter_mut().zip(glyph.pixels()) {
        *value = ((pixel - min) as f32 * scale).round();
    }

    let inv_n = 1.0 / luma.len() as f32;
    let mean = luma.iter().sum::<f32>() * inv_n;
    let var = luma.iter().map(|v| v * v).sum::<f32>() * inv_n - mean * mean;
    if var <= 1.0 {
        return None;
    }

    glyph.best_match(templates, 0.50, |t| {
        let mut ink_count = 0usize;
        let mut dot = 0.0f32;
        for (y, row) in luma.chunks_exact(glyph.width).enumerate() {
            for (&value, ink) in row.iter().zip(t.row(y, glyph.width)) {
                if ink {
                    ink_count += 1;
                    dot += value;
                }
            }
        }
        let t_mean = ink_count as f32 * inv_n;
        let t_var = t_mean * (1.0 - t_mean);
        if t_var <= 1e-5 {
            return 0.0;
        }
        (dot * inv_n - mean * t_mean) / (var.sqrt() * t_var.sqrt())
    })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LumaMethod {
    Weighted, // BT.601: ((77 * r + 150 * g + 29 * b + 128) >> 8)
    Average,  // (R + G + B) / 3
    MaxRGB,   // max(R, G, B)
}

impl LumaMethod {
    #[inline]
    pub fn calculate_luma(self, bgr: Bgr) -> u8 {
        match self {
            LumaMethod::Weighted => {
                ((29 * u16::from(bgr.b) + 150 * u16::from(bgr.g) + 77 * u16::from(bgr.r) + 128)
                    >> 8) as u8
            }
            LumaMethod::Average => bgr.average(),
            LumaMethod::MaxRGB => bgr.r.max(bgr.g).max(bgr.b),
        }
    }

    #[inline]
    pub fn calculate_luma_f64(self, bgr: Bgr<f64>) -> f64 {
        match self {
            LumaMethod::Weighted => 0.114 * bgr.b + 0.587 * bgr.g + 0.299 * bgr.r,
            LumaMethod::Average => bgr.average(),
            LumaMethod::MaxRGB => bgr.max_channel(),
        }
    }
}

/// [`binarize_by_global_contrast`]의 결과. 둘 다 `width * height` 바이트다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binarized {
    /// 전경은 1, 배경은 0
    pub binary: Vec<u8>,
    /// 이진화하기 전의 휘도
    pub luma: Vec<u8>,
}

/// 가장 어두운 휘도와 가장 밝은 휘도 사이의 65% 지점을 기준으로 이진화한다.
/// 대비가 거의 없는 이미지는 고정값 180을 기준으로 한다.
pub fn binarize_by_global_contrast(
    bgra: &[u8],
    width: usize,
    height: usize,
    method: LumaMethod,
) -> Result<Binarized, CvError> {
    validate_image(bgra, width, height, 4, "binarize_by_global_contrast")?;
    let luma = luma_values(bgra, method);
    let (min, max) = luma
        .iter()
        .fold((255u8, 0u8), |(min, max), &v| (min.min(v), max.max(v)));
    let threshold = if max > 40 && max - min > 15 {
        (min as f32 + (max - min) as f32 * 0.65) as u8
    } else {
        180
    };
    let binary = luma.iter().map(|&v| u8::from(v >= threshold)).collect();
    Ok(Binarized { binary, luma })
}

fn luma_values(bgra: &[u8], method: LumaMethod) -> Vec<u8> {
    bgra.chunks_exact(4)
        .map(|pixel| Bgr::from_bgra_slice(pixel).luma(method))
        .collect()
}
pub fn adaptive_threshold_bradley_roth(
    bgra: &[u8],
    width: usize,
    height: usize,
    method: LumaMethod,
    block_size: usize,
    t: f32,
) -> Result<Vec<u8>, CvError> {
    validate_image(bgra, width, height, 4, "adaptive_threshold_bradley_roth")?;
    let total = width * height;
    let luma_vals = luma_values(bgra, method);

    // 1. 적분 이미지 계산 (Integral Image)
    let mut integral = vec![0u64; total];
    for y in 0..height {
        let mut sum = 0u64;
        for x in 0..width {
            sum += luma_vals[y * width + x] as u64;
            if y == 0 {
                integral[y * width + x] = sum;
            } else {
                integral[y * width + x] = integral[(y - 1) * width + x] + sum;
            }
        }
    }

    // 2. 임계값 비교 및 이진화
    let mut binary = vec![0u8; total];
    let half_s = (block_size / 2) as isize;
    let factor = 1.0 - t;

    for y in 0..height {
        for x in 0..width {
            let x1 = (x as isize - half_s).max(0) as usize;
            let x2 = (x as isize + half_s).min(width as isize - 1) as usize;
            let y1 = (y as isize - half_s).max(0) as usize;
            let y2 = (y as isize + half_s).min(height as isize - 1) as usize;

            let count = (x2 - x1 + 1) * (y2 - y1 + 1);

            let mut sum = integral[y2 * width + x2] as i64;
            if x1 > 0 {
                sum -= integral[y2 * width + (x1 - 1)] as i64;
            }
            if y1 > 0 {
                sum -= integral[(y1 - 1) * width + x2] as i64;
            }
            if x1 > 0 && y1 > 0 {
                sum += integral[(y1 - 1) * width + (x1 - 1)] as i64;
            }

            let luma = luma_vals[y * width + x] as f32;
            let avg = sum.max(0) as f32 / count as f32;

            binary[y * width + x] = u8::from(luma >= avg * factor);
        }
    }

    Ok(binary)
}

pub fn stretch_contrast(gray: &mut [u8]) {
    if gray.is_empty() {
        return;
    }
    let mut min = 255u8;
    let mut max = 0u8;
    for &val in gray.iter() {
        if val < min {
            min = val;
        }
        if val > max {
            max = val;
        }
    }

    let range = max.saturating_sub(min);
    if range > 15 {
        let range_f = range as f32;
        for val in gray.iter_mut() {
            let stretched = ((*val as f32 - min as f32) / range_f * 255.0).round();
            *val = stretched.clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests;
