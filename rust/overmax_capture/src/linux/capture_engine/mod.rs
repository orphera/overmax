use crate::capture_engine::{CaptureEngine, CaptureErrorAction};
use crate::window_tracker::{WindowRect, WindowSnapshot};
use memmap2::{MmapMut, MmapOptions};
use overmax_frame::CapturedFrame;
use std::fs::File;
use x11rb::connection::Connection;
use x11rb::cookie::VoidCookie;
use x11rb::errors::{ConnectionError, ReplyOrIdError};
use x11rb::protocol::composite::{ConnectionExt as _, Redirect};
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{
    ChangeWindowAttributesAux, ConnectionExt as _, EventMask, ImageFormat, ImageOrder, MapState,
    VisualClass, Visualid, Window,
};
use x11rb::protocol::{ErrorKind, Event};
use x11rb::rust_connection::RustConnection;

const SHM_PROBE_SIZE: usize = 4096;
const PAGE_SIZE: usize = 4096;

pub struct AdaptiveCaptureEngine {
    conn: Option<RustConnection>,
    binding: Option<TargetBinding>,
    fatal: Option<String>,
    transient: Option<String>,
    reconnect: bool,
}

struct TargetBinding {
    window: Window,
    generation: Option<CaptureGeneration>,
}

struct CaptureGeneration {
    shmseg: u32,
    map: MmapMut,
    width: u16,
    height: u16,
    depth: u8,
    stride: usize,
    frame_len: usize,
}

#[derive(Clone, Copy)]
struct WindowInfo {
    window: Window,
    visual: Visualid,
    width: u16,
    height: u16,
    depth: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PixelLayout {
    stride: usize,
    size: usize,
    frame_len: usize,
}

#[derive(Debug)]
enum CaptureFailure {
    Transient(String),
    Reconnect(String),
    Permanent(String),
}

impl CaptureFailure {
    fn into_reason(self) -> String {
        match self {
            Self::Transient(reason) | Self::Reconnect(reason) | Self::Permanent(reason) => reason,
        }
    }
}

impl AdaptiveCaptureEngine {
    pub fn new() -> Result<Self, String> {
        let (conn, fatal) = match initialize() {
            Ok(conn) => (Some(conn), None),
            Err(error) => (None, Some(error)),
        };
        Ok(Self {
            conn,
            binding: None,
            fatal,
            transient: None,
            reconnect: false,
        })
    }

    fn latch(&mut self, message: String) -> String {
        if let (Some(conn), Some(binding)) = (self.conn.as_ref(), self.binding.take()) {
            release_binding(conn, binding);
        }
        self.transient = None;
        self.reconnect = false;
        self.fatal = Some(message.clone());
        message
    }

    fn reconnect(&mut self, message: String) -> String {
        self.binding = None;
        self.transient = None;
        self.reconnect = true;
        message
    }
}

impl CaptureEngine for AdaptiveCaptureEngine {
    fn set_target(&mut self, target: Option<WindowSnapshot>) -> Result<(), String> {
        if let Some(error) = self.fatal.clone() {
            return Err(error);
        }
        let requested = match snapshot_window(target) {
            Ok(window) => window,
            Err(error) => return Err(self.latch(error)),
        };
        let result = apply_target(
            self.conn.as_ref().expect("initialized X11 connection"),
            &mut self.binding,
            requested,
        );
        match result {
            Ok(transient) => {
                self.transient = transient;
                self.reconnect = false;
                Ok(())
            }
            Err(CaptureFailure::Transient(error)) => {
                self.transient = Some(error);
                self.reconnect = false;
                Ok(())
            }
            Err(CaptureFailure::Reconnect(error)) => Err(self.reconnect(error)),
            Err(CaptureFailure::Permanent(error)) => Err(self.latch(error)),
        }
    }

    fn capture_bgra_inplace(
        &mut self,
        _rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String> {
        if let Some(error) = self.fatal.clone() {
            return Err(error);
        }
        let result = capture_frame(
            self.conn.as_ref().expect("initialized X11 connection"),
            &mut self.binding,
            out_frame,
        );
        match result {
            Ok(()) => {
                self.transient = None;
                self.reconnect = false;
                Ok(())
            }
            Err(CaptureFailure::Transient(error)) => {
                let error = self.transient.clone().unwrap_or(error);
                self.transient = Some(error.clone());
                self.reconnect = false;
                Err(error)
            }
            Err(CaptureFailure::Reconnect(error)) => Err(self.reconnect(error)),
            Err(CaptureFailure::Permanent(error)) => Err(self.latch(error)),
        }
    }

    fn error_action(&self) -> CaptureErrorAction {
        if self.fatal.is_some() {
            CaptureErrorAction::Stop
        } else if self.reconnect {
            CaptureErrorAction::Reconnect
        } else {
            CaptureErrorAction::Retry
        }
    }
}

impl Drop for AdaptiveCaptureEngine {
    fn drop(&mut self) {
        if let (Some(conn), Some(binding)) = (self.conn.as_ref(), self.binding.take()) {
            release_binding(conn, binding);
        }
    }
}

fn initialize() -> Result<RustConnection, String> {
    let (conn, _) = x11rb::connect(None).map_err(|error| format!("X11 connect failed: {error}"))?;
    let composite = conn
        .composite_query_version(0, 2)
        .map_err(|error| format!("Composite query failed: {error}"))?
        .reply()
        .map_err(|error| format!("Composite query failed: {error}"))?;
    if (composite.major_version, composite.minor_version) < (0, 2) {
        return Err(format!(
            "Composite 0.2 required, server has {}.{}",
            composite.major_version, composite.minor_version
        ));
    }
    let shm = conn
        .shm_query_version()
        .map_err(|error| format!("MIT-SHM query failed: {error}"))?
        .reply()
        .map_err(|error| format!("MIT-SHM query failed: {error}"))?;
    if (shm.major_version, shm.minor_version) < (1, 2) {
        return Err(format!(
            "MIT-SHM 1.2 required, server has {}.{}",
            shm.major_version, shm.minor_version
        ));
    }
    let (probe, _) = create_segment(&conn, SHM_PROBE_SIZE).map_err(CaptureFailure::into_reason)?;
    release(&conn, conn.shm_detach(probe));
    Ok(conn)
}

/// Shared memory both this process and the X server can write to.
fn create_segment(conn: &RustConnection, size: usize) -> Result<(u32, MmapMut), CaptureFailure> {
    let shmseg = conn
        .generate_id()
        .map_err(|error| failure("allocate MIT-SHM segment ID", error))?;
    let request_size = u32::try_from(size).map_err(|_| {
        CaptureFailure::Permanent(format!("capture buffer too large: {size} bytes"))
    })?;
    let reply = conn
        .shm_create_segment(shmseg, request_size, false)
        .map_err(|error| failure("create MIT-SHM segment", error))?
        .reply()
        .map_err(|error| failure("create MIT-SHM segment", error))?;
    let file = File::from(reply.shm_fd);
    match unsafe { MmapOptions::new().len(size).map_mut(&file) } {
        Ok(map) => Ok((shmseg, map)),
        Err(error) => {
            release(conn, conn.shm_detach(shmseg));
            Err(CaptureFailure::Permanent(format!(
                "map MIT-SHM segment: {error}"
            )))
        }
    }
}

fn snapshot_window(target: Option<WindowSnapshot>) -> Result<Option<Window>, String> {
    target
        .map(|snapshot| {
            let window = u32::try_from(snapshot.window)
                .map_err(|_| format!("X11 window ID out of range: {}", snapshot.window))?;
            if window == 0 {
                return Err("X11 window ID must be non-zero".to_string());
            }
            Ok(window)
        })
        .transpose()
}

fn apply_target(
    conn: &RustConnection,
    binding: &mut Option<TargetBinding>,
    requested: Option<Window>,
) -> Result<Option<String>, CaptureFailure> {
    poll_lifecycle_events(conn, binding)?;
    if binding.as_ref().map(|bound| bound.window) == requested {
        let Some(bound) = binding.as_mut() else {
            return Ok(None);
        };
        return match ensure_generation(conn, bound) {
            Ok(()) => Ok(None),
            Err(CaptureFailure::Transient(error)) => Ok(Some(error)),
            Err(error) => Err(error),
        };
    }
    if let Some(bound) = binding.take() {
        release_binding(conn, bound);
    }
    let Some(window) = requested else {
        return Ok(None);
    };
    match create_binding(conn, window) {
        Ok((bound, transient)) => {
            *binding = Some(bound);
            Ok(transient)
        }
        Err(CaptureFailure::Transient(error)) => Ok(Some(error)),
        Err(error) => Err(error),
    }
}

fn create_binding(
    conn: &RustConnection,
    window: Window,
) -> Result<(TargetBinding, Option<String>), CaptureFailure> {
    let info = query_window_info(conn, window)?;
    conn.change_window_attributes(
        window,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
    )
    .map_err(|error| failure("select StructureNotify", error))?
    .check()
    .map_err(|error| failure("select StructureNotify", error))?;
    conn.composite_redirect_window(window, Redirect::AUTOMATIC)
        .map_err(|error| failure("redirect window", error))?
        .check()
        .map_err(|error| failure("redirect window", error))?;

    let mut binding = TargetBinding {
        window,
        generation: None,
    };
    match create_generation(conn, info) {
        Ok(generation) => {
            binding.generation = Some(generation);
            Ok((binding, None))
        }
        Err(CaptureFailure::Transient(error)) => Ok((binding, Some(error))),
        Err(error) => {
            release_binding(conn, binding);
            Err(error)
        }
    }
}

fn ensure_generation(
    conn: &RustConnection,
    binding: &mut TargetBinding,
) -> Result<(), CaptureFailure> {
    if binding.generation.is_some() {
        return Ok(());
    }
    let info = query_window_info(conn, binding.window)?;
    binding.generation = Some(create_generation(conn, info)?);
    Ok(())
}

fn query_window_info(conn: &RustConnection, window: Window) -> Result<WindowInfo, CaptureFailure> {
    let attrs = conn
        .get_window_attributes(window)
        .map_err(|error| failure("get window attributes", error))?
        .reply()
        .map_err(|error| failure("get window attributes", error))?;
    if attrs.map_state != MapState::VIEWABLE {
        return Err(CaptureFailure::Transient(
            "capture target is not viewable".to_string(),
        ));
    }
    let geometry = conn
        .get_geometry(window)
        .map_err(|error| failure("get window geometry", error))?
        .reply()
        .map_err(|error| failure("get window geometry", error))?;
    if geometry.border_width != 0 {
        return Err(CaptureFailure::Transient(format!(
            "capture target border width is {}",
            geometry.border_width
        )));
    }
    if geometry.width == 0 || geometry.height == 0 {
        return Err(CaptureFailure::Transient(
            "capture target has zero size".to_string(),
        ));
    }
    Ok(WindowInfo {
        window,
        visual: attrs.visual,
        width: geometry.width,
        height: geometry.height,
        depth: geometry.depth,
    })
}

fn create_generation(
    conn: &RustConnection,
    info: WindowInfo,
) -> Result<CaptureGeneration, CaptureFailure> {
    let layout = pixel_layout(conn, info)?;
    let (shmseg, map) = create_segment(conn, layout.size)?;
    let mut generation = CaptureGeneration {
        shmseg,
        map,
        width: info.width,
        height: info.height,
        depth: info.depth,
        stride: layout.stride,
        frame_len: layout.frame_len,
    };
    if let Err(error) = warmup(conn, info.window, &mut generation) {
        release(conn, conn.shm_detach(shmseg));
        return Err(error);
    }
    Ok(generation)
}

fn create_named_pixmap(conn: &RustConnection, window: Window) -> Result<u32, CaptureFailure> {
    let pixmap = conn
        .generate_id()
        .map_err(|error| failure("allocate named pixmap ID", error))?;
    conn.composite_name_window_pixmap(window, pixmap)
        .map_err(|error| failure("name window pixmap", error))?
        .check()
        .map_err(|error| failure("name window pixmap", error))?;
    Ok(pixmap)
}

fn pixel_layout(conn: &RustConnection, info: WindowInfo) -> Result<PixelLayout, CaptureFailure> {
    let setup = conn.setup();
    let format = setup
        .pixmap_formats
        .iter()
        .find(|format| format.depth == info.depth && format.bits_per_pixel == 32)
        .ok_or_else(|| {
            CaptureFailure::Permanent(format!(
                "unsupported pixel format: depth {} without 32 bpp",
                info.depth
            ))
        })?;
    let visual = setup
        .roots
        .iter()
        .flat_map(|screen| screen.allowed_depths.iter())
        .filter(|depth| depth.depth == info.depth)
        .flat_map(|depth| depth.visuals.iter())
        .find(|visual| visual.visual_id == info.visual)
        .ok_or_else(|| {
            CaptureFailure::Permanent(format!("X11 visual {} not found", info.visual))
        })?;
    if !pixel_format_supported(
        info.depth,
        format.bits_per_pixel,
        setup.image_byte_order,
        visual.class,
        visual.red_mask,
        visual.green_mask,
        visual.blue_mask,
    ) {
        return Err(CaptureFailure::Permanent(format!(
            "unsupported X11 pixel layout: depth={} bpp={} order={:?} class={:?} masks={:#010x}/{:#010x}/{:#010x}",
            info.depth,
            format.bits_per_pixel,
            setup.image_byte_order,
            visual.class,
            visual.red_mask,
            visual.green_mask,
            visual.blue_mask
        )));
    }
    calculate_layout(
        u32::from(info.width),
        u32::from(info.height),
        format.bits_per_pixel,
        format.scanline_pad,
    )
    .ok_or_else(|| {
        CaptureFailure::Permanent(format!(
            "capture layout overflow: {}x{} pad {}",
            info.width, info.height, format.scanline_pad
        ))
    })
}

fn pixel_format_supported(
    depth: u8,
    bits_per_pixel: u8,
    image_order: ImageOrder,
    visual_class: VisualClass,
    red_mask: u32,
    green_mask: u32,
    blue_mask: u32,
) -> bool {
    matches!(depth, 24 | 32)
        && bits_per_pixel == 32
        && image_order == ImageOrder::LSB_FIRST
        && visual_class == VisualClass::TRUE_COLOR
        && red_mask == 0x00ff_0000
        && green_mask == 0x0000_ff00
        && blue_mask == 0x0000_00ff
}

fn calculate_layout(
    width: u32,
    height: u32,
    bits_per_pixel: u8,
    scanline_pad: u8,
) -> Option<PixelLayout> {
    if width == 0 || height == 0 || bits_per_pixel != 32 || !matches!(scanline_pad, 8 | 16 | 32) {
        return None;
    }
    let pad = u32::from(scanline_pad);
    let row_bits = width.checked_mul(u32::from(bits_per_pixel))?;
    let stride_bits = row_bits.checked_add(pad - 1)?.checked_div(pad)? * pad;
    let stride = usize::try_from(stride_bits.checked_div(8)?).ok()?;
    let row = usize::try_from(width).ok()?.checked_mul(4)?;
    if stride < row {
        return None;
    }
    let height = usize::try_from(height).ok()?;
    Some(PixelLayout {
        stride,
        size: stride.checked_mul(height)?,
        frame_len: row.checked_mul(height)?,
    })
}

fn warmup(
    conn: &RustConnection,
    window: Window,
    generation: &mut CaptureGeneration,
) -> Result<(), CaptureFailure> {
    capture_raw(conn, window, generation)?;
    let mut touched = 0u8;
    for index in (0..generation.map.len()).step_by(PAGE_SIZE) {
        touched ^= generation.map[index];
    }
    if let Some(last) = generation.map.last() {
        touched ^= *last;
    }
    std::hint::black_box(touched);
    Ok(())
}

fn capture_frame(
    conn: &RustConnection,
    binding: &mut Option<TargetBinding>,
    out_frame: &mut CapturedFrame,
) -> Result<(), CaptureFailure> {
    poll_lifecycle_events(conn, binding)?;
    let Some(bound) = binding.as_mut() else {
        return Err(CaptureFailure::Transient(
            "capture target is not bound".to_string(),
        ));
    };
    ensure_generation(conn, bound)?;
    let window = bound.window;
    let result = capture_into(
        conn,
        window,
        bound.generation.as_mut().expect("capture generation"),
        out_frame,
    );
    if let Err(error) = result {
        release_generation(conn, bound);
        return Err(error);
    }
    Ok(())
}

fn capture_into(
    conn: &RustConnection,
    window: Window,
    generation: &mut CaptureGeneration,
    out_frame: &mut CapturedFrame,
) -> Result<(), CaptureFailure> {
    capture_raw(conn, window, generation)?;
    if out_frame.bgra.capacity() < generation.frame_len {
        out_frame
            .bgra
            .try_reserve_exact(generation.frame_len - out_frame.bgra.len())
            .map_err(|error| {
                CaptureFailure::Permanent(format!("allocate capture frame: {error}"))
            })?;
    }
    out_frame.bgra.resize(generation.frame_len, 0);
    let row = usize::from(generation.width) * 4;
    for (source, destination) in generation
        .map
        .chunks_exact(generation.stride)
        .zip(out_frame.bgra.chunks_exact_mut(row))
    {
        destination.copy_from_slice(&source[..row]);
        for alpha in destination[3..].iter_mut().step_by(4) {
            *alpha = 255;
        }
    }
    out_frame.width = i32::from(generation.width);
    out_frame.height = i32::from(generation.height);
    Ok(())
}

/// 매 캡처마다 named pixmap을 새로 잡는다. XWayland는 fullscreen 게임의 buffer
/// flip이나 swapchain 재생성 시 map/resize 이벤트 없이 창의 backing pixmap을
/// 교체할 수 있어, bind 시점 handle을 유지하면 frozen frame을 읽게 된다.
fn capture_raw(
    conn: &RustConnection,
    window: Window,
    generation: &CaptureGeneration,
) -> Result<(), CaptureFailure> {
    let pixmap = create_named_pixmap(conn, window)?;
    let result = shm_capture(conn, pixmap, generation);
    release(conn, conn.free_pixmap(pixmap));
    result
}

fn shm_capture(
    conn: &RustConnection,
    pixmap: u32,
    generation: &CaptureGeneration,
) -> Result<(), CaptureFailure> {
    let reply = conn
        .shm_get_image(
            pixmap,
            0,
            0,
            generation.width,
            generation.height,
            u32::MAX,
            ImageFormat::Z_PIXMAP.into(),
            generation.shmseg,
            0,
        )
        .map_err(|error| failure("MIT-SHM GetImage", error))?
        .reply()
        .map_err(|error| failure("MIT-SHM GetImage", error))?;
    if reply.depth != generation.depth
        || usize::try_from(reply.size).ok() != Some(generation.map.len())
    {
        // 크기 변경 직후 ConfigureNotify를 아직 처리하지 못한 race — 세대를 버리고
        // 다음 tick에서 새 geometry로 재구성한다.
        return Err(CaptureFailure::Transient(format!(
            "MIT-SHM reply layout mismatch: depth {} size {}, expected depth {} size {}",
            reply.depth,
            reply.size,
            generation.depth,
            generation.map.len()
        )));
    }
    Ok(())
}

fn poll_lifecycle_events(
    conn: &RustConnection,
    binding: &mut Option<TargetBinding>,
) -> Result<(), CaptureFailure> {
    while let Some(event) = conn
        .poll_for_event()
        .map_err(|error| failure("poll X11 events", error))?
    {
        let Some(bound) = binding.as_mut() else {
            continue;
        };
        // unmap/remap은 세대 무효화가 필요 없다: pixmap은 매 캡처마다 새로 잡고,
        // unmapped 동안의 naming 실패는 transient로 흡수된다. SHM 세대는 크기가
        // 바뀔 때(ConfigureNotify)만 재구성한다.
        match event {
            Event::ConfigureNotify(event) if event.window == bound.window => {
                if bound.generation.as_ref().is_some_and(|generation| {
                    (event.width, event.height) != (generation.width, generation.height)
                }) {
                    release_generation(conn, bound);
                }
            }
            Event::DestroyNotify(event) if event.window == bound.window => {
                if let Some(bound) = binding.take() {
                    release_binding(conn, bound);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn release_binding(conn: &RustConnection, mut binding: TargetBinding) {
    release_generation(conn, &mut binding);
    release(
        conn,
        conn.composite_unredirect_window(binding.window, Redirect::AUTOMATIC),
    );
}

fn release_generation(conn: &RustConnection, binding: &mut TargetBinding) {
    if let Some(generation) = binding.generation.take() {
        release(conn, conn.shm_detach(generation.shmseg));
    }
}

/// Sends a request that frees something on the server. The result does not matter: what is
/// already gone needs no cleanup, and a lost connection shows up at the next request.
fn release(
    conn: &RustConnection,
    request: Result<VoidCookie<'_, RustConnection>, ConnectionError>,
) {
    if let Ok(cookie) = request {
        cookie.ignore_error();
    }
    let _ = conn.flush();
}

/// Only a broken transport is worth a new connection. Errors about the window or its pixmap
/// pass when the window changes; everything else will fail again.
fn failure(context: &str, error: impl Into<ReplyOrIdError>) -> CaptureFailure {
    let error = error.into();
    let reason = format!("{context}: {error}");
    match error {
        ReplyOrIdError::ConnectionError(
            ConnectionError::IoError(_) | ConnectionError::UnknownError,
        ) => CaptureFailure::Reconnect(reason),
        ReplyOrIdError::X11Error(error)
            if matches!(
                error.error_kind,
                ErrorKind::Window | ErrorKind::Drawable | ErrorKind::Pixmap | ErrorKind::Match
            ) =>
        {
            CaptureFailure::Transient(reason)
        }
        _ => CaptureFailure::Permanent(reason),
    }
}

#[cfg(test)]
mod tests;
