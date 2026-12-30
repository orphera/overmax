/// 비율이 다른 창 안에 `ref_w`x`ref_h` 화면이 꽉 차게 놓인 자리.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f32,
    /// 화면 왼쪽 위의 창 안 위치. 남는 곳(검은 띠)의 절반이다
    pub offset_x: f32,
    pub offset_y: f32,
}

/// 게임은 비율을 지키며 창에 맞춰 커지고 가운데에 놓인다.
pub fn fit_centered(ref_size: (f32, f32), window: (f32, f32)) -> Fit {
    let scale = (window.0 / ref_size.0).min(window.1 / ref_size.1);
    Fit {
        scale,
        offset_x: (window.0 - ref_size.0 * scale) / 2.0,
        offset_y: (window.1 - ref_size.1 * scale) / 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_split_evenly_on_the_side_with_room() {
        let fit = |w, h| {
            let f = fit_centered((1920.0, 1080.0), (w, h));
            (f.scale, f.offset_x, f.offset_y)
        };
        assert_eq!(fit(1920.0, 1080.0), (1.0, 0.0, 0.0));
        assert_eq!(fit(3840.0, 2160.0), (2.0, 0.0, 0.0));
        assert_eq!(fit(2560.0, 1080.0), (1.0, 320.0, 0.0)); // 21:9
        assert_eq!(fit(1920.0, 1200.0), (1.0, 0.0, 60.0)); // 16:10
    }
}
