use super::normalizer::{D3d11Normalizer, NORMALIZED_HEIGHT, NORMALIZED_WIDTH};
use crate::window_tracker::WindowRect;
use overmax_frame::AtlasLayout;
use overmax_frame::CapturedFrame;

use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter, IDXGIDevice, IDXGIFactory1, IDXGIOutput1, IDXGIOutput5,
    IDXGIOutput6, IDXGIOutputDuplication, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};

pub struct DxgiCaptureEngine {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: IDXGIAdapter,
    duplication: IDXGIOutputDuplication,
    /// 캡처 방식(전체 프레임/아틀라스)이나 출력이 바뀌면 버리고 다시 만든다.
    staging: Option<Staging>,
    normalizer: Option<D3d11Normalizer>,
    enable_gpu_atlas: bool,
    atlas_layout: Option<AtlasLayout>,
    width: u32,
    height: u32,
    output_bounds: RECT,
    is_hdr_format: bool,
    device_name: [u16; 32],
    configured_sdr_white_level: Option<f32>,
    active_sdr_white_level: f32,
}

unsafe fn create_device_and_adapter(
) -> Result<(ID3D11Device, ID3D11DeviceContext, IDXGIAdapter), String> {
    // 1. 실제 디스플레이 출력이 연결된 하드웨어 어댑터를 우선 탐색 (듀얼 GPU 환경: iGPU vs 외장 그래픽 충돌 방지)
    if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
        let mut adapter_idx = 0;
        while let Ok(adapter1) = factory.EnumAdapters1(adapter_idx) {
            if adapter1.EnumOutputs(0).is_ok() {
                let mut device = None;
                let mut context = None;
                let mut level = D3D_FEATURE_LEVEL_11_0;
                let adapter: IDXGIAdapter = match adapter1.cast() {
                    Ok(a) => a,
                    Err(_) => {
                        adapter_idx += 1;
                        continue;
                    }
                };

                let res = D3D11CreateDevice(
                    &adapter,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    Some(&[D3D_FEATURE_LEVEL_11_0]),
                    windows::Win32::Graphics::Direct3D11::D3D11_SDK_VERSION,
                    Some(&mut device),
                    Some(&mut level),
                    Some(&mut context),
                );

                if res.is_ok() {
                    if let (Some(device), Some(context)) = (device, context) {
                        return Ok((device, context, adapter));
                    }
                }
            }
            adapter_idx += 1;
        }
    }

    // 2. 어댑터 열거 실패 시 기본 어댑터로 폴백
    let mut device = None;
    let mut context = None;
    let mut level = D3D_FEATURE_LEVEL_11_0;

    D3D11CreateDevice(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        D3D11_CREATE_DEVICE_FLAG(0),
        Some(&[D3D_FEATURE_LEVEL_11_0]),
        windows::Win32::Graphics::Direct3D11::D3D11_SDK_VERSION,
        Some(&mut device),
        Some(&mut level),
        Some(&mut context),
    )
    .map_err(|e| format!("D3D11CreateDevice failed: {e}"))?;

    let device = device.ok_or("D3D11 device not created")?;
    let context = context.ok_or("D3D11 context not created")?;
    let dxgi_device: IDXGIDevice = device
        .cast()
        .map_err(|e| format!("Query IDXGIDevice failed: {e}"))?;
    let adapter = dxgi_device
        .GetAdapter()
        .map_err(|e| format!("GetAdapter failed: {e}"))?;

    Ok((device, context, adapter))
}

impl DxgiCaptureEngine {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let (device, context, adapter) = create_device_and_adapter()?;

            let (duplication, width, height, output_bounds, is_hdr_format, device_name) =
                Self::find_output(&adapter, &device, None)?;

            let active_sdr_white_level = if is_hdr_format {
                Self::resolve_sdr_white_level(None, &device_name)
            } else {
                1.0
            };

            Ok(Self {
                device,
                context,
                adapter,
                duplication,
                staging: None,
                normalizer: None,
                enable_gpu_atlas: false,
                atlas_layout: None,
                width,
                height,
                output_bounds,
                is_hdr_format,
                device_name,
                configured_sdr_white_level: None,
                active_sdr_white_level,
            })
        }
    }

    fn resolve_sdr_white_level(configured: Option<f32>, device_name: &[u16; 32]) -> f32 {
        if let Some(cfg) = configured {
            if cfg > 0.0 {
                eprintln!(
                    "[DXGI HDR] Using configured SDR White Level: {:.4} ({:.1} nits)",
                    cfg,
                    cfg * 80.0
                );
                return cfg;
            }
        }
        #[cfg(windows)]
        if let Some(level) = super::hdr_pipeline::detect_monitor_sdr_white_level(Some(device_name))
        {
            eprintln!(
                "[DXGI HDR] Auto-detected OS SDR White Level via Win32 CCD: {:.4} ({:.1} nits)",
                level,
                level * 80.0
            );
            return level;
        }
        eprintln!(
            "[DXGI HDR] OS SDR White Level fallback to default: {:.4} ({:.1} nits)",
            super::hdr_pipeline::DEFAULT_SDR_WHITE_LEVEL,
            super::hdr_pipeline::DEFAULT_SDR_WHITE_LEVEL * 80.0
        );
        super::hdr_pipeline::DEFAULT_SDR_WHITE_LEVEL
    }

    pub fn set_hdr_sdr_white_level(&mut self, level: Option<f32>) {
        if self.configured_sdr_white_level == level {
            return;
        }
        self.configured_sdr_white_level = level;
        if self.is_hdr_format {
            self.active_sdr_white_level = Self::resolve_sdr_white_level(level, &self.device_name);
        }
    }

    fn find_output(
        adapter: &IDXGIAdapter,
        device: &ID3D11Device,
        rect_opt: Option<WindowRect>,
    ) -> Result<(IDXGIOutputDuplication, u32, u32, RECT, bool, [u16; 32]), String> {
        unsafe {
            let mut best_output = None;
            let mut first_output = None;

            let mut i = 0;
            while let Ok(output) = adapter.EnumOutputs(i) {
                if let Ok(desc) = output.GetDesc() {
                    let bounds = desc.DesktopCoordinates;
                    if first_output.is_none() {
                        first_output = Some((output.clone(), bounds, desc.DeviceName));
                    }
                    if let Some(rect) = rect_opt {
                        let center_x = rect.left + rect.width / 2;
                        let center_y = rect.top + rect.height / 2;
                        if center_x >= bounds.left
                            && center_x < bounds.right
                            && center_y >= bounds.top
                            && center_y < bounds.bottom
                        {
                            best_output = Some((output, bounds, desc.DeviceName));
                            break;
                        }
                    }
                }
                i += 1;
            }

            let (output, bounds, device_name) =
                best_output.or(first_output).ok_or("No DXGI output found")?;

            // HDR인지는 색 공간으로만 정한다. 비트 수는 HDR과 관계가 없다: SDR로 쓰는
            // 10비트 모니터도 많다.
            let output_is_hdr = match output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) {
                Ok(desc1) => {
                    eprintln!(
                        "[DXGI] ColorSpace: {:?}, BitsPerColor: {}, MaxLum: {} nits",
                        desc1.ColorSpace, desc1.BitsPerColor, desc1.MaxLuminance
                    );
                    desc1.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                        || desc1.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G10_NONE_P709
                }
                Err(_) => false,
            };

            // HDR 화면은 원래 형식(scRGB FP16)으로 받아 직접 복원하고, 그 밖에는 BGRA8로 받는다.
            let formats: &[DXGI_FORMAT] = if output_is_hdr {
                &[DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM]
            } else {
                &[DXGI_FORMAT_B8G8R8A8_UNORM]
            };
            let accepted = output.cast::<IDXGIOutput5>().ok().and_then(|output5| {
                formats.iter().find_map(|&format| {
                    match output5.DuplicateOutput1(device, 0, &[format]) {
                        Ok(duplication) => Some((duplication, format)),
                        Err(e) => {
                            eprintln!("[DXGI] {format:?} refused: 0x{:X}", e.code().0);
                            None
                        }
                    }
                })
            });
            let (duplication, format) = match accepted {
                Some(accepted) => accepted,
                // 옛 API는 언제나 BGRA8을 준다.
                None => {
                    let output1: IDXGIOutput1 = output
                        .cast()
                        .map_err(|e| format!("Query IDXGIOutput1 failed: {e}"))?;
                    let duplication = output1
                        .DuplicateOutput(device)
                        .map_err(|e| format!("DuplicateOutput failed: {e}"))?;
                    (duplication, DXGI_FORMAT_B8G8R8A8_UNORM)
                }
            };
            let desc = duplication.GetDesc();
            // 받은 형식이 기준이다. `ModeDesc.Format`은 화면 모드의 형식이라 다를 수 있다.
            let is_hdr = format == DXGI_FORMAT_R16G16B16A16_FLOAT;

            Ok((
                duplication,
                desc.ModeDesc.Width,
                desc.ModeDesc.Height,
                bounds,
                is_hdr,
                device_name,
            ))
        }
    }

    fn ensure_output_for_rect(&mut self, rect: WindowRect) -> Result<(), String> {
        let center_x = rect.left + rect.width / 2;
        let center_y = rect.top + rect.height / 2;
        let inside = center_x >= self.output_bounds.left
            && center_x < self.output_bounds.right
            && center_y >= self.output_bounds.top
            && center_y < self.output_bounds.bottom;

        if !inside {
            let (duplication, width, height, bounds, is_hdr, device_name) =
                Self::find_output(&self.adapter, &self.device, Some(rect))
                    .map_err(|e| format!("DXGI output swap for rect failed: {e}"))?;
            self.duplication = duplication;
            self.width = width;
            self.height = height;
            self.output_bounds = bounds;
            self.is_hdr_format = is_hdr;
            self.staging = None;
            self.normalizer = None;
            self.device_name = device_name;
            if is_hdr {
                self.active_sdr_white_level =
                    Self::resolve_sdr_white_level(self.configured_sdr_white_level, &device_name);
            } else {
                self.active_sdr_white_level = 1.0;
            }
        }
        Ok(())
    }

    pub fn set_enable_gpu_atlas(&mut self, enable: bool) {
        self.enable_gpu_atlas = enable;
        self.staging = None;
    }

    /// 아틀라스 모드에서 복사할 레이아웃을 정한다. `None`이면 아틀라스 모드를 켜도
    /// 전체 프레임으로 캡처한다.
    pub fn set_atlas_layout(&mut self, layout: Option<AtlasLayout>) {
        let size = |l: &Option<AtlasLayout>| l.as_ref().map(|l| (l.width, l.height));
        if size(&self.atlas_layout) != size(&layout) {
            self.staging = None;
        }
        self.atlas_layout = layout;
    }

    /// 화면을 받아 스테이징 텍스처로 옮기고, 스테이징 텍스처를 읽는다. 새 화면이 없으면
    /// 마지막에 옮긴 것을 다시 읽는다.
    pub fn capture(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String> {
        if !rect.is_valid() {
            return Err("Capture rect must have positive dimensions".to_string());
        }

        // 출력 교체가 실패하면 옛 duplication 을 유지한 채 새 모니터 좌표로
        // 크롭하게 되어 다른 모니터의 픽셀이 씬으로 유입된다. AcquireNextFrame
        // 이 성공하면 Ok 가 반환되어 오염된 프레임이 정상 입력으로 처리되므로,
        // 실패를 그대로 전파해 캡처를 중단시킨다.
        self.ensure_output_for_rect(rect)?;

        let format = if self.is_hdr_format {
            DXGI_FORMAT_R16G16B16A16_FLOAT
        } else {
            DXGI_FORMAT_B8G8R8A8_UNORM
        };
        let desktop = (self.width, self.height);
        let left = rect.left - self.output_bounds.left;
        let top = rect.top - self.output_bounds.top;
        let atlas = self.atlas_layout.as_ref().filter(|_| self.enable_gpu_atlas);

        let staging = match &mut self.staging {
            Some(staging) => staging,
            none => none.insert(match atlas {
                Some(atlas) => Staging::new(&self.device, format, (atlas.width, atlas.height), 2)?,
                None => Staging::new(&self.device, format, desktop, 1)?,
            }),
        };

        // 초기 프레임 미획득 시 50ms 대기하여 안정적으로 첫 프레임을 획득하고, 이후에는 0ms(논블로킹) 폴링
        let timeout_ms = if out_frame.bgra.is_empty() { 50 } else { 0 };
        let read = match AcquiredFrame::next(&self.duplication, timeout_ms)? {
            Some(frame) => {
                let (write, read) = staging.next_slots();
                let target = &staging.textures[write];
                match atlas {
                    None => unsafe { self.context.CopyResource(target, &frame.texture) },
                    // 1080p는 화면에서 바로 옮긴다 (그리기 호출 없음).
                    Some(atlas) if (rect.width, rect.height) == (1920, 1080) => {
                        let source = &frame.texture;
                        copy_slots(&self.context, source, (left, top), desktop, target, atlas);
                    }
                    Some(atlas) => {
                        let normalizer = match &mut self.normalizer {
                            Some(normalizer) => normalizer,
                            none => none.insert(D3d11Normalizer::new(&self.device, format)?),
                        };
                        let source = normalizer.normalize(
                            &self.context,
                            &frame.texture,
                            rect,
                            desktop.0,
                            desktop.1,
                            self.output_bounds,
                        )?;
                        let size = (NORMALIZED_WIDTH, NORMALIZED_HEIGHT);
                        copy_slots(&self.context, source, (0, 0), size, target, atlas);
                    }
                }
                // 옮기기를 바로 시작시켜 다음 틱에 기다리지 않고 읽게 한다.
                unsafe { self.context.Flush() };
                staging.newest = Some(write);
                read
            }
            None if out_frame.bgra.is_empty() => {
                return Err("DXGI initial frame timeout".to_string());
            }
            None => staging.newest.unwrap_or(0),
        };

        let (x, y, width, height) = match atlas {
            Some(atlas) => (0, 0, atlas.width, atlas.height),
            None => {
                let x = left.clamp(0, desktop.0 as i32) as u32;
                let y = top.clamp(0, desktop.1 as i32) as u32;
                let width = (rect.width as u32).min(desktop.0 - x);
                (x, y, width, (rect.height as u32).min(desktop.1 - y))
            }
        };
        read_texture(
            &self.context,
            &staging.textures[read],
            (x as usize, y as usize, width as usize, height as usize),
            self.is_hdr_format.then_some(self.active_sdr_white_level),
            out_frame,
        )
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
    /// `None`은 그동안 화면이 바뀌지 않았다는 뜻이다.
    fn next(
        duplication: &'a IDXGIOutputDuplication,
        timeout_ms: u32,
    ) -> Result<Option<Self>, String> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        match unsafe { duplication.AcquireNextFrame(timeout_ms, &mut info, &mut resource) } {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) => return Err(format!("AcquireNextFrame failed: {e}")),
        }
        let held = HeldFrame(duplication);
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
    (source_width, source_height): (u32, u32),
    target: &ID3D11Texture2D,
    layout: &AtlasLayout,
) {
    for copy in &layout.copies {
        let src = copy.src;
        if copy.dst_x < 0
            || copy.dst_y < 0
            || (copy.dst_x as u32 + src.width as u32) > layout.width
            || (copy.dst_y as u32 + src.height as u32) > layout.height
        {
            continue;
        }
        let (x, y) = (left + src.x, top + src.y);
        if x < 0
            || y < 0
            || (x as u32 + src.width as u32) > source_width
            || (y as u32 + src.height as u32) > source_height
        {
            continue;
        }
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
                    super::hdr_pipeline::convert_scrgb_fp16_to_bgra8_p3(src, dst, width, level);
                }
                None => std::ptr::copy_nonoverlapping(line.add(x * 4), dst.as_mut_ptr(), dst.len()),
            }
        }
        context.Unmap(texture, 0);
    }
    Ok(())
}
