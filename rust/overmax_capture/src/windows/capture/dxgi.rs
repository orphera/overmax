use super::hdr_pipeline::{
    convert_scrgb_fp16_to_bgra8_p3, detect_monitor_sdr_white_level, DEFAULT_SDR_WHITE_LEVEL,
};
use super::normalizer::{D3d11Normalizer, NORMALIZED_HEIGHT, NORMALIZED_WIDTH};
use crate::window_tracker::WindowRect;
use overmax_frame::{AtlasCopy, AtlasLayout, CapturedFrame};

use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter1, IDXGIFactory1, IDXGIOutput, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutput6, IDXGIOutputDuplication, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    DXGI_OUTPUT_DESC,
};
/// 모니터 하나를 받는 엔진. 창이 그 모니터를 벗어나면 새로 만든다([`Self::covers`]).
pub struct DxgiCaptureEngine {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    /// 받는 화면의 형식과 크기.
    format: DXGI_FORMAT,
    desktop: (u32, u32),
    /// 가상 화면에서 이 모니터의 자리.
    bounds: RECT,
    device_name: [u16; 32],
    /// 화면이 scRGB일 때 복원에 쓸 SDR 백색의 배율.
    scrgb_white_level: Option<f32>,
    atlas: Option<AtlasLayout>,
    /// 아틀라스를 바꾸면 버리고 다시 만든다.
    staging: Option<Staging>,
    normalizer: Option<D3d11Normalizer>,
}

fn contains(bounds: &RECT, rect: WindowRect) -> bool {
    rect.is_valid()
        && rect.left >= bounds.left
        && rect.top >= bounds.top
        && rect.left + rect.width <= bounds.right
        && rect.top + rect.height <= bounds.bottom
}

/// `rect`가 온전히 들어 있는 출력과 그 출력이 달린 어댑터를 찾는다. 그래픽 카드가 둘이면
/// 모니터마다 어댑터가 다를 수 있고, 다른 어댑터로는 그 모니터를 받을 수 없다.
fn find_output(rect: WindowRect) -> Result<(IDXGIAdapter1, IDXGIOutput, DXGI_OUTPUT_DESC), String> {
    unsafe {
        let factory: IDXGIFactory1 =
            CreateDXGIFactory1().map_err(|e| format!("CreateDXGIFactory1 failed: {e}"))?;
        for adapter in (0..).map_while(|i| factory.EnumAdapters1(i).ok()) {
            for output in (0..).map_while(|i| adapter.EnumOutputs(i).ok()) {
                let desc = output
                    .GetDesc()
                    .map_err(|e| format!("Output GetDesc failed: {e}"))?;
                if contains(&desc.DesktopCoordinates, rect) {
                    return Ok((adapter, output, desc));
                }
            }
        }
    }
    Err("the window is not inside one monitor".to_string())
}

fn create_device(adapter: &IDXGIAdapter1) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;
    device
        .zip(context)
        .ok_or_else(|| "D3D11 device not created".to_string())
}

/// 출력을 받기 시작한다. 받을 화면의 형식도 돌려준다.
fn duplicate(
    output: &IDXGIOutput,
    device: &ID3D11Device,
) -> Result<(IDXGIOutputDuplication, DXGI_FORMAT), String> {
    // HDR인지는 색 공간으로만 정한다. 비트 수는 HDR과 관계가 없다: SDR로 쓰는
    // 10비트 모니터도 많다.
    let is_hdr = match unsafe { output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) } {
        Ok(desc) => {
            eprintln!(
                "[DXGI] ColorSpace: {:?}, BitsPerColor: {}, MaxLum: {} nits",
                desc.ColorSpace, desc.BitsPerColor, desc.MaxLuminance
            );
            desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                || desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709
        }
        Err(_) => false,
    };

    // HDR 화면은 원래 형식(scRGB FP16)으로 받아 직접 복원하고, 그 밖에는 BGRA8로 받는다.
    let formats: &[DXGI_FORMAT] = if is_hdr {
        &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM]
    } else {
        &[DXGI_FORMAT_B8G8R8A8_UNORM]
    };
    if let Ok(output) = output.cast::<IDXGIOutput5>() {
        for &format in formats {
            match unsafe { output.DuplicateOutput1(device, 0, &[format]) } {
                Ok(duplication) => return Ok((duplication, format)),
                Err(e) => eprintln!("[DXGI] {format:?} refused: {e}"),
            }
        }
    }
    // 옛 API는 언제나 BGRA8을 준다.
    let duplication = output
        .cast::<IDXGIOutput1>()
        .and_then(|output| unsafe { output.DuplicateOutput(device) })
        .map_err(|e| format!("DuplicateOutput failed: {e}"))?;
    Ok((duplication, DXGI_FORMAT_B8G8R8A8_UNORM))
}

fn resolve_sdr_white_level(configured: Option<f32>, device_name: &[u16; 32]) -> f32 {
    let (level, source) = match configured.filter(|level| *level > 0.0) {
        Some(level) => (level, "configured"),
        None => match detect_monitor_sdr_white_level(Some(device_name)) {
            Some(level) => (level, "detected"),
            None => (DEFAULT_SDR_WHITE_LEVEL, "default"),
        },
    };
    let nits = level * 80.0;
    eprintln!("[DXGI] SDR white level: {level:.4} ({nits:.1} nits, {source})");
    level
}

/// 범위를 벗어난 사각형을 GPU로 복사하면 결과가 정해져 있지 않다.
fn check_layout(layout: &AtlasLayout) -> Result<(), String> {
    let fits = |x: i32, y: i32, copy: &AtlasCopy, width: u32, height: u32| {
        x >= 0
            && y >= 0
            && x + copy.src.width <= width as i32
            && y + copy.src.height <= height as i32
    };
    let ok = layout.copies.iter().all(|c| {
        fits(c.src.x, c.src.y, c, NORMALIZED_WIDTH, NORMALIZED_HEIGHT)
            && fits(c.dst_x, c.dst_y, c, layout.width, layout.height)
    });
    ok.then_some(())
        .ok_or_else(|| "the atlas layout has a rectangle out of range".to_string())
}

impl DxgiCaptureEngine {
    /// `rect`가 온전히 들어 있는 모니터를 받는 엔진을 만든다. 그런 모니터가 없으면 실패한다.
    pub fn new(
        rect: WindowRect,
        atlas: Option<AtlasLayout>,
        sdr_white_level: Option<f32>,
    ) -> Result<Self, String> {
        let (adapter, output, desc) = find_output(rect)?;
        let (device, context) = create_device(&adapter)?;
        let (duplication, format) = duplicate(&output, &device)?;
        let mode = unsafe { duplication.GetDesc() }.ModeDesc;
        let scrgb_white_level = (format == DXGI_FORMAT_R16G16B16A16_FLOAT)
            .then(|| resolve_sdr_white_level(sdr_white_level, &desc.DeviceName));
        Ok(Self {
            device,
            context,
            duplication,
            format,
            desktop: (mode.Width, mode.Height),
            bounds: desc.DesktopCoordinates,
            device_name: desc.DeviceName,
            scrgb_white_level,
            atlas,
            staging: None,
            normalizer: None,
        })
    }

    /// 이 엔진이 받는 모니터에 `rect`가 온전히 들어 있는가.
    pub fn covers(&self, rect: WindowRect) -> bool {
        contains(&self.bounds, rect)
    }

    pub fn set_hdr_sdr_white_level(&mut self, level: Option<f32>) {
        if let Some(current) = &mut self.scrgb_white_level {
            *current = resolve_sdr_white_level(level, &self.device_name);
        }
    }

    /// 화면에서 모아 올 사각형들. `None`이면 창 전체를 캡처한다.
    pub fn set_atlas(&mut self, atlas: Option<AtlasLayout>) {
        self.atlas = atlas;
        self.staging = None;
    }

    /// 화면을 받아 스테이징 텍스처로 옮기고, 스테이징 텍스처를 읽는다. 새 화면이 없으면
    /// 마지막에 옮긴 것을 다시 읽는다. `rect`는 [`Self::covers`]가 참이어야 한다.
    ///
    /// `Ok(false)`면 아직 받은 화면이 하나도 없어 `out_frame`을 채우지 않은 것이다.
    /// 엔진을 새로 만든 직후가 그렇다.
    pub fn capture(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<bool, String> {
        if !self.covers(rect) {
            return Err("the window is not inside the captured monitor".to_string());
        }
        let left = rect.left - self.bounds.left;
        let top = rect.top - self.bounds.top;

        let staging = match &mut self.staging {
            Some(staging) => staging,
            none => none.insert(match &self.atlas {
                Some(atlas) => {
                    check_layout(atlas)?;
                    let size = (atlas.width, atlas.height);
                    Staging::new(&self.device, self.format, size, 2)?
                }
                None => Staging::new(&self.device, self.format, self.desktop, 1)?,
            }),
        };

        let read = match AcquiredFrame::next(&self.duplication)? {
            Some(frame) => {
                let (write, read) = staging.next_slots();
                let target = &staging.textures[write];
                match &self.atlas {
                    None => unsafe { self.context.CopyResource(target, &frame.texture) },
                    // 1080p는 화면에서 바로 옮긴다 (그리기 호출 없음).
                    Some(atlas) if (rect.width, rect.height) == (1920, 1080) => {
                        copy_slots(&self.context, &frame.texture, (left, top), target, atlas);
                    }
                    Some(atlas) => {
                        let normalizer = match &mut self.normalizer {
                            Some(normalizer) => normalizer,
                            none => none.insert(D3d11Normalizer::new(&self.device, self.format)?),
                        };
                        let source = normalizer.normalize(
                            &self.context,
                            &frame.texture,
                            rect,
                            self.desktop.0,
                            self.desktop.1,
                            self.bounds,
                        )?;
                        copy_slots(&self.context, source, (0, 0), target, atlas);
                    }
                }
                // 옮기기를 바로 시작시켜 다음 틱에 기다리지 않고 읽게 한다.
                unsafe { self.context.Flush() };
                staging.newest = Some(write);
                read
            }
            None => match staging.newest {
                Some(newest) => newest,
                None => return Ok(false),
            },
        };

        let area = match &self.atlas {
            Some(atlas) => (0, 0, atlas.width as usize, atlas.height as usize),
            None => (
                left as usize,
                top as usize,
                rect.width as usize,
                rect.height as usize,
            ),
        };
        let texture = &staging.textures[read];
        read_texture(
            &self.context,
            texture,
            area,
            self.scrgb_white_level,
            out_frame,
        )?;
        Ok(true)
    }
}

/// CPU가 읽을 수 있는 같은 크기의 텍스처들.
///
/// 전체 프레임은 하나를 쓴다. 아틀라스는 둘을 번갈아 쓴다: GPU가 이번 화면을 옮기는 동안
/// 지난 화면을 읽으므로 기다리지 않는다.
struct Staging {
    textures: Vec<ID3D11Texture2D>,
    /// 마지막으로 옮긴 텍스처.
    newest: Option<usize>,
}

impl Staging {
    fn new(
        device: &ID3D11Device,
        format: DXGI_FORMAT,
        (width, height): (u32, u32),
        count: usize,
    ) -> Result<Self, String> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let create = |_| {
            let mut texture = None;
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }
                .map_err(|e| format!("Create staging texture failed: {e}"))?;
            texture.ok_or_else(|| "Staging texture is None".to_string())
        };
        Ok(Self {
            textures: (0..count).map(create).collect::<Result<_, _>>()?,
            newest: None,
        })
    }

    /// 새 화면을 옮길 칸과 이번에 읽을 칸. 읽을 칸은 지난번에 옮긴 것이고, 처음이면
    /// 지금 옮기는 것이다.
    fn next_slots(&self) -> (usize, usize) {
        let write = self.newest.map_or(0, |n| (n + 1) % self.textures.len());
        (write, self.newest.unwrap_or(write))
    }
}

/// 받아 온 화면. 버리면 돌려준다: 돌려주지 않으면 다음 화면을 받을 수 없다.
struct AcquiredFrame<'a> {
    texture: ID3D11Texture2D,
    _held: HeldFrame<'a>,
}

struct HeldFrame<'a>(&'a IDXGIOutputDuplication);

impl Drop for HeldFrame<'_> {
    fn drop(&mut self) {
        let _ = unsafe { self.0.ReleaseFrame() };
    }
}

impl<'a> AcquiredFrame<'a> {
    /// 기다리지 않는다. `None`은 지난번 뒤로 화면이 바뀌지 않았다는 뜻이다.
    fn next(duplication: &'a IDXGIOutputDuplication) -> Result<Option<Self>, String> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        match unsafe { duplication.AcquireNextFrame(0, &mut info, &mut resource) } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) => return Err(format!("AcquireNextFrame failed: {e}")),
        }
        let held = HeldFrame(duplication);
        // 화면이 아니라 마우스만 바뀐 것이다. 엔진을 만든 뒤 처음 받는 것도 이런데, 그때는
        // 그림이 새까맣다.
        if info.LastPresentTime == 0 {
            return Ok(None);
        }
        let texture = resource
            .ok_or("AcquireNextFrame gave no texture")?
            .cast()
            .map_err(|e| format!("Query ID3D11Texture2D failed: {e}"))?;
        Ok(Some(Self {
            texture,
            _held: held,
        }))
    }
}

/// `layout`의 사각형들을 `source`의 (`left`, `top`)을 원점으로 삼아 `target`으로 옮긴다.
fn copy_slots(
    context: &ID3D11DeviceContext,
    source: &ID3D11Texture2D,
    (left, top): (i32, i32),
    target: &ID3D11Texture2D,
    layout: &AtlasLayout,
) {
    for copy in &layout.copies {
        let src = copy.src;
        let (x, y) = (left + src.x, top + src.y);
        let area = D3D11_BOX {
            left: x as u32,
            top: y as u32,
            front: 0,
            right: (x + src.width) as u32,
            bottom: (y + src.height) as u32,
            back: 1,
        };
        let (dst_x, dst_y) = (copy.dst_x as u32, copy.dst_y as u32);
        unsafe {
            context.CopySubresourceRegion(target, 0, dst_x, dst_y, 0, source, 0, Some(&area));
        }
    }
}

/// 스테이징 텍스처에서 `area`(x, y, 너비, 높이)를 BGRA8로 읽는다. `area`는 텍스처 안이어야 한다.
///
/// `scrgb_white_level`이 있으면 텍스처는 scRGB FP16이고 그 SDR 백색으로 복원한다.
fn read_texture(
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    (x, y, width, height): (usize, usize, usize, usize),
    scrgb_white_level: Option<f32>,
    out_frame: &mut CapturedFrame,
) -> Result<(), String> {
    out_frame.width = width as i32;
    out_frame.height = height as i32;
    out_frame.bgra.resize(width * height * 4, 0);

    unsafe {
        let mut mapped = Default::default();
        context
            .Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
            .map_err(|e| format!("Map texture failed: {e}"))?;
        let pixels = mapped.pData as *const u8;
        let pitch = mapped.RowPitch as usize;
        for (row, dst) in out_frame.bgra.chunks_exact_mut(width * 4).enumerate() {
            let line = pixels.add((y + row) * pitch);
            match scrgb_white_level {
                Some(level) => {
                    let (src, dst) = (line.add(x * 8), dst.as_mut_ptr());
                    convert_scrgb_fp16_to_bgra8_p3(src, dst, width, level);
                }
                None => std::ptr::copy_nonoverlapping(line.add(x * 4), dst.as_mut_ptr(), dst.len()),
            }
        }
        context.Unmap(texture, 0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use overmax_frame::RawRoiRect;

    #[test]
    fn a_monitor_contains_only_whole_windows() {
        // The second monitor, to the left of the first.
        let bounds = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let window = |left, top, width, height| WindowRect {
            left,
            top,
            width,
            height,
        };
        assert!(contains(&bounds, window(-1920, 0, 1920, 1080)));
        assert!(contains(&bounds, window(-1500, 100, 1280, 720)));
        assert!(!contains(&bounds, window(-1919, 0, 1920, 1080)));
        assert!(!contains(&bounds, window(-1920, -1, 1920, 1080)));
        assert!(!contains(&bounds, window(0, 0, 1920, 1080)));
        assert!(!contains(&bounds, window(-1000, 0, 0, 0)));
    }

    #[test]
    fn an_atlas_layout_has_to_stay_in_range() {
        let layout = |x, dst_x| AtlasLayout {
            width: 64,
            height: 64,
            copies: vec![AtlasCopy {
                src: RawRoiRect {
                    x,
                    y: 0,
                    width: 32,
                    height: 32,
                },
                dst_x,
                dst_y: 0,
            }],
        };
        assert!(check_layout(&layout(1888, 32)).is_ok());
        assert!(check_layout(&layout(1889, 32)).is_err());
        assert!(check_layout(&layout(1888, 33)).is_err());
        assert!(check_layout(&layout(-1, 0)).is_err());
    }
}
