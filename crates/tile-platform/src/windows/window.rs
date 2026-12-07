//! Window enumeration and manipulation on Windows.

use std::ffi::c_void;

use tile_core::{Rect, Screen, WindowId, WindowSnapshot};

use windows::core::{Error as WinError, BOOL, HRESULT, PCWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW, ENUM_CURRENT_SETTINGS,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, SetWindowPos, ShowWindow,
    GWL_EXSTYLE, GWL_STYLE, MONITORINFOF_PRIMARY, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE,
    SWP_NOSENDCHANGING, SWP_NOZORDER, SW_RESTORE, WS_CAPTION, WS_CHILD, WS_EX_TOOLWINDOW,
    WS_THICKFRAME,
};

use crate::{AnimationSession, PermissionStatus, PlatformError, Result, WindowBackend};

use super::{ensure_dpi_awareness, hwnd_from_id, id_from_hwnd, rect_from_win};

/// The per-side difference, in pixels, between a window's *visible* frame
/// (`DWMWA_EXTENDED_FRAME_BOUNDS`) and its *outer* frame (`GetWindowRect`).
///
/// On Windows 10/11 the outer frame includes an invisible resize border of a
/// few pixels on the left, right and bottom. We read positions from the visible
/// frame but must drive `SetWindowPos`, which operates on the outer frame, so we
/// carry this delta to translate between the two spaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FrameDelta {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl FrameDelta {
    /// `visible - outer` on each edge. With the typical invisible border this
    /// yields roughly `{ left: +7, top: 0, right: -7, bottom: -7 }`.
    fn between(visible: Rect, outer: Rect) -> Self {
        FrameDelta {
            left: visible.x - outer.x,
            top: visible.y - outer.y,
            right: visible.max_x() - outer.max_x(),
            bottom: visible.max_y() - outer.max_y(),
        }
    }

    #[cfg(test)]
    fn zero() -> Self {
        FrameDelta {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        }
    }
}

/// Given the frame we *want the visible window to occupy* and the invisible
/// border `delta` for that specific window, returns the outer rectangle to feed
/// to `SetWindowPos` so the visible frame lands exactly on `target`.
///
/// Pure and HWND-free so it can be unit tested. Inverts [`FrameDelta::between`]:
/// `outer = visible - delta` on every edge.
pub(crate) fn apply_frame_delta(target: Rect, delta: FrameDelta) -> Rect {
    Rect::new(
        target.x - delta.left,
        target.y - delta.top,
        target.width + delta.left - delta.right,
        target.height + delta.top - delta.bottom,
    )
}

pub struct WindowsWindowBackend;

impl WindowsWindowBackend {
    pub fn new() -> Result<Self> {
        // Establish physical-pixel coordinates before any window/monitor query;
        // see the module-level comment for the full rationale.
        ensure_dpi_awareness();
        Ok(Self)
    }
}

impl WindowBackend for WindowsWindowBackend {
    fn focused_window(&self) -> Result<Option<WindowSnapshot>> {
        // SAFETY: `GetForegroundWindow` takes no arguments and returns either a
        // valid window handle or null; we validate everything before use.
        let hwnd = unsafe { GetForegroundWindow() };

        // When the user opens the tray menu, *Tile* becomes the foreground
        // application, so the foreground window is our own tray/menu window
        // rather than the window the user actually wants tiled. In that case
        // fall back to the top-most manageable window in Z-order, which is the
        // window that was active immediately before the menu opened.
        let target = if !hwnd.0.is_null() && is_usable_target(hwnd) {
            Some(hwnd)
        } else {
            topmost_manageable_window()
        };

        let Some(hwnd) = target else {
            // Not an error: no movable window anywhere (empty desktop, or only
            // shell/tool windows) simply means "nothing to do".
            return Ok(None);
        };

        let frame = window_frame(hwnd)?;
        Ok(Some(WindowSnapshot {
            id: id_from_hwnd(hwnd),
            frame,
        }))
    }

    fn screens(&self) -> Result<Vec<Screen>> {
        let mut screens: Vec<Screen> = Vec::new();
        // SAFETY: we pass a valid callback and hand it a pointer to our local
        // `screens` vec as the user data. The callback only runs synchronously
        // for the duration of this call, so the borrow is live throughout.
        unsafe {
            let _ = EnumDisplayMonitors(
                Some(HDC(std::ptr::null_mut())),
                None,
                Some(monitor_enum_proc),
                LPARAM(&mut screens as *mut Vec<Screen> as isize),
            );
        }
        if screens.is_empty() {
            return Err(PlatformError::os(
                "screens",
                "EnumDisplayMonitors reported no usable displays",
            ));
        }
        Ok(screens)
    }

    fn set_window_frame(&self, id: WindowId, target: Rect) -> Result<Rect> {
        let hwnd = hwnd_from_id(id);

        // SAFETY: `hwnd` came from `id_from_hwnd`; every call below is a plain
        // Win32 query/command on that handle. Individual reasoning inline.
        unsafe {
            restore_if_tiled_away(hwnd);
            let delta = measure_frame_delta(hwnd)?;

            // No `SWP_NOSENDCHANGING`: this is the frame that has to stick, so
            // the app must get its `WM_WINDOWPOSCHANGING` and be allowed to
            // clamp the result to its minimum size or size increments.
            move_window(hwnd, target, delta, SET_WINDOW_POS_FLAGS(0))?;

            // Return the ACTUAL visible frame: apps that enforce a minimum size
            // or size increments (terminals, for instance) will not honour the
            // request exactly, and callers need the truth for history/no-op
            // detection.
            let actual = extended_frame(hwnd).or_else(|| window_rect(hwnd).ok());
            Ok(actual.unwrap_or(target))
        }
    }

    fn begin_animation(&self, id: WindowId) -> Result<Option<Box<dyn AnimationSession>>> {
        let hwnd = hwnd_from_id(id);

        // SAFETY: `hwnd` came from `id_from_hwnd`. Both calls are the same
        // ones `set_window_frame` makes, hoisted out of the frame loop.
        let (delta, dpi) = unsafe {
            restore_if_tiled_away(hwnd);
            (measure_frame_delta(hwnd)?, GetDpiForWindow(hwnd))
        };

        Ok(Some(Box::new(WindowsAnimationSession { hwnd, delta, dpi })))
    }

    fn permission_status(&self, _prompt: bool) -> Result<PermissionStatus> {
        // Windows needs no up-front grant to move ordinary windows. Elevation is
        // handled per-window: moving an admin-owned window fails with
        // `PermissionDenied` from `set_window_frame`.
        Ok(PermissionStatus::NotRequired)
    }
}

/// An in-progress animation on one window.
///
/// Holds the two things [`WindowsWindowBackend::set_window_frame`] otherwise
/// recomputes on every call: the restore has already happened, and the
/// invisible-border delta has already been measured.
///
/// The delta is a function of the window's style *and* of its monitor's DPI —
/// the invisible resize border is physical pixels, so it grows on a higher-DPI
/// display. A cross-display throw can therefore invalidate it mid-animation,
/// which is what `dpi` guards: it is re-measured when the window's DPI changes,
/// rather than letting the animation run on a stale translation and jump by the
/// border difference when the final frame re-measures.
struct WindowsAnimationSession {
    hwnd: HWND,
    delta: FrameDelta,
    dpi: u32,
}

impl AnimationSession for WindowsAnimationSession {
    fn set_intermediate_frame(&mut self, target: Rect) -> Result<()> {
        // SAFETY: `self.hwnd` was validated when the session was opened; if the
        // window has since been destroyed `SetWindowPos` fails cleanly with an
        // error, which aborts the animation.
        unsafe {
            // One cheap query per frame to notice a DPI change. `GetDpiForWindow`
            // is a lookup on the window's monitor, far cheaper than the pair of
            // calls re-measuring the border would cost, so the common
            // same-display animation pays almost nothing.
            let dpi = GetDpiForWindow(self.hwnd);
            if dpi != 0 && dpi != self.dpi {
                self.delta = measure_frame_delta(self.hwnd)?;
                self.dpi = dpi;
            }

            // One call, no DWM read-back: the frame after this one is already
            // on its way, so nothing needs to know exactly where the window
            // landed. That takes an intermediate frame from four system calls
            // to two.
            //
            // `SWP_NOSENDCHANGING` is deliberately *only* used here. It stops
            // the app's `WM_WINDOWPOSCHANGING` handler from clamping each
            // in-between rectangle — welcome for a frame nobody is meant to
            // inspect, and it avoids a window with size increments juddering
            // as it snaps to a cell on every frame. It would be wrong on the
            // final frame, where the app's clamp is exactly the truth
            // `finish` has to report back.
            move_window(self.hwnd, target, self.delta, SWP_NOSENDCHANGING)
        }
    }

    fn finish(&mut self, target: Rect) -> Result<Rect> {
        // SAFETY: `self.hwnd` was validated when the session was opened.
        unsafe {
            // Re-check the native state. The restore ran when the session was
            // opened, but a window can be maximized or minimized *during* the
            // animation — by the app itself, or by a shell shortcut Tile does
            // not swallow — and `SetWindowPos` is a silent no-op on a maximized
            // window. Without this the final move would do nothing and the
            // read-back would cheerfully commit the unchanged frame.
            restore_if_tiled_away(self.hwnd);

            // Re-measure rather than trusting the cached delta. This is the
            // frame that has to be exact, and a cross-display throw or the
            // restore above may have just changed the window's DPI and with it
            // the invisible border.
            let delta = measure_frame_delta(self.hwnd)?;

            // No `SWP_NOSENDCHANGING` here, deliberately: this is the frame
            // that has to stick, so the app must get its
            // `WM_WINDOWPOSCHANGING` and be allowed to clamp the result to its
            // minimum size or size increments.
            move_window(self.hwnd, target, delta, SET_WINDOW_POS_FLAGS(0))?;

            // Report the ACTUAL visible frame. A failed read is an error
            // rather than an optimistic echo of `target`: the contract on
            // `finish` requires the result to be verified, and reporting an
            // unread rectangle would put a frame in history that may never
            // have been applied — and would hide a dead window handle.
            match extended_frame(self.hwnd) {
                Some(frame) => Ok(frame),
                None => window_rect(self.hwnd),
            }
        }
    }

    fn current_frame(&self) -> Result<Rect> {
        // SAFETY: `self.hwnd` was validated when the session was opened; both
        // calls are read-only queries that fail cleanly on a dead handle.
        unsafe {
            match extended_frame(self.hwnd) {
                Some(frame) => Ok(frame),
                None => window_rect(self.hwnd),
            }
        }
    }
}

/// Leaves a maximized or minimized state, which `SetWindowPos` cannot move out
/// of on its own.
///
/// A minimized window may take a beat to finish restoring, but the caller
/// reads the true resulting frame back afterwards, so nothing depends on the
/// restore having completed synchronously.
///
/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn restore_if_tiled_away(hwnd: HWND) {
    if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        let started = std::time::Instant::now();
        log::debug!(
            "Windows restore requested: target={:?}, foreground_before={:?}",
            hwnd,
            GetForegroundWindow()
        );
        let _ = ShowWindow(hwnd, SW_RESTORE);
        log::debug!(
            "Windows restore returned: target={:?}, foreground_after={:?}, elapsed_ms={}",
            hwnd,
            GetForegroundWindow(),
            started.elapsed().as_millis()
        );
    }
}

/// Measures this window's invisible-border delta.
///
/// It varies with window style, so it must be measured per window — reusing
/// another window's delta lands ~7px off.
///
/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn measure_frame_delta(hwnd: HWND) -> Result<FrameDelta> {
    let outer = window_rect(hwnd)?;
    let visible = extended_frame(hwnd).unwrap_or(outer);
    Ok(FrameDelta::between(visible, outer))
}

/// Places the window's *visible* frame on `target`, translating through the
/// invisible-border `delta` that `SetWindowPos` works in.
///
/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn move_window(
    hwnd: HWND,
    target: Rect,
    delta: FrameDelta,
    extra_flags: SET_WINDOW_POS_FLAGS,
) -> Result<()> {
    let outer_target = apply_frame_delta(target, delta).rounded();

    // Synchronous (no `SWP_ASYNCWINDOWPOS`) on purpose: callers read the
    // resulting frame back immediately, and the async flag would let
    // `SetWindowPos` return before the move is applied, so the read-back could
    // observe the old frame. `SWP_NOZORDER` keeps the stacking order;
    // `SWP_NOACTIVATE` avoids stealing focus.
    SetWindowPos(
        hwnd,
        Some(HWND(std::ptr::null_mut())),
        outer_target.x as i32,
        outer_target.y as i32,
        outer_target.width as i32,
        outer_target.height as i32,
        SWP_NOZORDER | SWP_NOACTIVATE | extra_flags,
    )
    .map_err(|e| classify_setpos_error(&e))
}

/// Reads the visible frame, falling back to the outer frame if DWM is
/// unavailable (e.g. classic theme / remote session).
fn window_frame(hwnd: HWND) -> Result<Rect> {
    // SAFETY: `hwnd` is a validated foreground window handle.
    unsafe {
        if let Some(r) = extended_frame(hwnd) {
            return Ok(r);
        }
        window_rect(hwnd)
    }
}

/// `GetWindowRect` wrapper (outer frame, includes the invisible border).
///
/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn window_rect(hwnd: HWND) -> Result<Rect> {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).map_err(|e| PlatformError::os("GetWindowRect", e.message()))?;
    Ok(rect_from_win(r))
}

/// `DWMWA_EXTENDED_FRAME_BOUNDS` wrapper (visible frame). Returns `None` on any
/// failure so the caller can fall back to `GetWindowRect`.
///
/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn extended_frame(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    let ok = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS,
        &mut r as *mut RECT as *mut c_void,
        std::mem::size_of::<RECT>() as u32,
    );
    ok.ok().map(|_| rect_from_win(r))
}

/// Decides whether the foreground window is something Tile should ever move.
/// A window Tile is willing to move: manageable, and not one of our own.
///
/// Excluding our own process matters because Tile's tray icon owns a real
/// top-level window. Without this check, opening the tray menu would make Tile
/// pick up its own window and "tile" an invisible 13x13 helper.
fn is_usable_target(hwnd: HWND) -> bool {
    !is_own_process(hwnd) && is_manageable(hwnd)
}

/// True when `hwnd` belongs to the current process.
fn is_own_process(hwnd: HWND) -> bool {
    let mut pid: u32 = 0;
    // SAFETY: `hwnd` is a caller-validated handle and `pid` is a valid out
    // pointer. The call only reads window metadata.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        pid == GetCurrentProcessId()
    }
}

/// The top-most window in Z-order that Tile could move, skipping our own.
///
/// `EnumWindows` walks top-level windows front-to-back, so the first match is
/// the window the user most recently worked with. This is what makes the tray
/// menu actions apply to the user's window rather than to Tile itself.
///
/// Public so the `which_window` diagnostic example can show what the tray path
/// would resolve to without having to trigger a real tray click.
pub fn topmost_manageable_window() -> Option<HWND> {
    let mut found: Option<HWND> = None;
    // SAFETY: the callback runs synchronously for the duration of this call, so
    // the pointer to `found` stays valid throughout.
    unsafe {
        let _ = EnumWindows(
            Some(enum_first_manageable),
            LPARAM(&mut found as *mut Option<HWND> as isize),
        );
    }
    found
}

/// `EnumWindows` callback: records the first usable window and stops.
unsafe extern "system" fn enum_first_manageable(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let found = &mut *(lparam.0 as *mut Option<HWND>);
    if is_usable_target(hwnd) {
        *found = Some(hwnd);
        return BOOL(0); // stop enumerating
    }
    BOOL(1)
}

fn has_manageable_style(style: u32) -> bool {
    // Custom-title-bar apps such as Copilot omit WS_CAPTION but retain their
    // resize frame. Neither flag makes a child window a standalone target.
    style & WS_CHILD.0 == 0
        && (style & WS_CAPTION.0 == WS_CAPTION.0 || style & WS_THICKFRAME.0 != 0)
}

fn is_manageable(hwnd: HWND) -> bool {
    // SAFETY: every call is a read-only query on `hwnd`, which the caller has
    // already checked is non-null.
    unsafe {
        if hwnd == GetShellWindow() {
            return false;
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }

        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if !has_manageable_style(style) {
            return false;
        }

        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex_style & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }

        if is_cloaked(hwnd) {
            // Cloaked windows are invisible UWP/store phantoms living on other
            // virtual desktops; picking one up would move something the user
            // cannot even see.
            return false;
        }

        if is_shell_class(hwnd) {
            return false;
        }

        true
    }
}

/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let ok = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut c_void,
        std::mem::size_of::<u32>() as u32,
    );
    ok.is_ok() && cloaked != 0
}

/// # Safety
/// `hwnd` must be a valid window handle.
unsafe fn is_shell_class(hwnd: HWND) -> bool {
    let mut buf = [0u16; 256];
    let len = GetClassNameW(hwnd, &mut buf);
    if len <= 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(name.as_str(), "Progman" | "WorkerW")
}

/// Maps a `SetWindowPos` failure to a `PlatformError`, recognising the elevated
/// window case (`ERROR_ACCESS_DENIED`) so the app can prompt the user to run as
/// administrator instead of showing an opaque OS error.
fn classify_setpos_error(e: &WinError) -> PlatformError {
    if e.code() == HRESULT::from_win32(ERROR_ACCESS_DENIED.0) {
        PlatformError::PermissionDenied(
            "the focused window belongs to a process running as administrator; \
             run Tile as administrator to manage it"
                .to_string(),
        )
    } else {
        PlatformError::os("SetWindowPos", e.message())
    }
}

/// Callback invoked once per monitor by `EnumDisplayMonitors`.
///
/// # Safety
/// `lparam` must carry a `*mut Vec<Screen>` that outlives the enumeration, as
/// guaranteed by [`WindowsWindowBackend::screens`].
unsafe extern "system" fn monitor_enum_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let screens = &mut *(lparam.0 as *mut Vec<Screen>);

    let mut mi: MONITORINFOEXW = std::mem::zeroed();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;

    if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
        // DPI is informational only (see module comment); default to 96 (100%)
        // if the query fails so we still report a sane scale factor.
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);

        screens.push(Screen {
            id: device_name(&mi.szDevice),
            frame: rect_from_win(mi.monitorInfo.rcMonitor),
            work_area: rect_from_win(mi.monitorInfo.rcWork),
            scale_factor: dpi_x as f64 / 96.0,
            is_primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            refresh_rate_hz: monitor_refresh_rate_hz(&mi.szDevice),
        });
    }

    // Keep enumerating remaining monitors.
    BOOL(1)
}

/// Queries the monitor's current vertical refresh rate in Hz via GDI.
///
/// Windows returns `0` or `1` to signify "hardware default"; those map to
/// `None` so callers fall back to the default frame rate.
unsafe fn monitor_refresh_rate_hz(device: &[u16; 32]) -> Option<u32> {
    let mut mode: DEVMODEW = std::mem::zeroed();
    mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
    if EnumDisplaySettingsW(PCWSTR(device.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool()
        && mode.dmDisplayFrequency > 1
    {
        Some(mode.dmDisplayFrequency)
    } else {
        None
    }
}

/// Extracts the NUL-terminated device name (e.g. `\\.\DISPLAY1`) from a
/// `MONITORINFOEXW::szDevice` buffer.
fn device_name(raw: &[u16; 32]) -> String {
    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captioned_windows_are_manageable_without_a_resize_frame() {
        assert!(has_manageable_style(WS_CAPTION.0));
    }

    #[test]
    fn custom_title_bar_windows_are_manageable_with_a_resize_frame() {
        assert!(has_manageable_style(WS_THICKFRAME.0));
        // Copilot's observed top-level style has no native caption.
        assert!(has_manageable_style(0x160F0000));
    }

    #[test]
    fn child_windows_are_not_manageable_even_with_caption_or_resize_frame() {
        for style in [
            WS_CAPTION.0,
            WS_THICKFRAME.0,
            WS_CAPTION.0 | WS_THICKFRAME.0,
        ] {
            assert!(!has_manageable_style(WS_CHILD.0 | style));
        }
    }

    #[test]
    fn borderless_helpers_are_not_manageable() {
        assert!(!has_manageable_style(0));
        assert!(!has_manageable_style(0x94000000));
        assert!(!has_manageable_style(
            windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
        ));
    }

    #[test]
    fn frame_delta_round_trips_through_apply() {
        // A window whose outer frame has a 7px invisible border on the sides and
        // bottom, no border on top (the Windows 10/11 default).
        let outer = Rect::new(93.0, 0.0, 814.0, 407.0);
        let visible = Rect::new(100.0, 0.0, 800.0, 400.0);
        let delta = FrameDelta::between(visible, outer);

        assert_eq!(delta.left, 7.0);
        assert_eq!(delta.top, 0.0);
        assert_eq!(delta.right, -7.0);
        assert_eq!(delta.bottom, -7.0);

        // Asking for the visible frame to sit exactly on `visible` must yield
        // back the original outer rect we would pass to SetWindowPos.
        assert_eq!(apply_frame_delta(visible, delta), outer);
    }

    #[test]
    fn apply_frame_delta_expands_to_cover_invisible_border() {
        // Target a clean left-half: 0,0 960x1040 in visible space.
        let target = Rect::new(0.0, 0.0, 960.0, 1040.0);
        let delta = FrameDelta {
            left: 7.0,
            top: 0.0,
            right: -7.0,
            bottom: -7.0,
        };
        let outer = apply_frame_delta(target, delta);

        // Outer must start 7px left and be 14px wider so the *visible* edges are
        // flush with the screen split, not inset by the border.
        assert_eq!(outer, Rect::new(-7.0, 0.0, 974.0, 1047.0));
    }

    #[test]
    fn zero_delta_is_identity() {
        let target = Rect::new(10.0, 20.0, 300.0, 400.0);
        assert_eq!(apply_frame_delta(target, FrameDelta::zero()), target);
    }

    #[test]
    fn device_name_stops_at_nul() {
        let mut raw = [0u16; 32];
        for (i, c) in "\\\\.\\DISPLAY1".encode_utf16().enumerate() {
            raw[i] = c;
        }
        assert_eq!(device_name(&raw), "\\\\.\\DISPLAY1");
    }
}
