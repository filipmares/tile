//! Tray icon and its menu.
//!
//! The menu offers the 9 window actions — Left, Right, Center Column,
//! Maximize, Restore, and the four directional display throws — each showing
//! its current shortcut. Clicking Left, Right, or Center Column repeatedly
//! steps through the configured size cycle.

use std::str::FromStr;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Runtime};
use tile_core::{Config, Hotkey, KeyCode, Modifiers, WindowAction};

use crate::build_kind::BuildKind;
use crate::state::{ActionRequest, AppState};
use crate::update::{UpdateManager, UpdateStatus};
use crate::window;

const TRAY_ID: &str = "tile-tray";

/// Monochrome menu bar glyph. macOS tints template images to match the menu
/// bar appearance, so the icon stays black on light and white on dark instead
/// of showing the full-color app icon.
#[cfg(target_os = "macos")]
const MENU_BAR_TEMPLATE: &[u8] = include_bytes!("../icons/menubar-template.png");

/// Full-color tray icon for non-macOS platforms (128x128 covers all Windows
/// tray DPI scales cleanly without carrying the 512px asset in memory).
#[cfg(not(target_os = "macos"))]
const TRAY_ICON: &[u8] = include_bytes!("../icons/128x128.png");

/// Deep plum-indigo badge outline harmonizing with the Morning Peach Prism
/// mark's shadow tone while keeping crisp separation on light and dark taskbars.
#[cfg(not(target_os = "macos"))]
const BADGE_RING_COLOR: [u8; 4] = [46, 20, 82, 255];
#[cfg(not(target_os = "macos"))]
const BLOCKED_BADGE_COLOR: [u8; 4] = [220, 38, 38, 255];
#[cfg(not(target_os = "macos"))]
const DEV_BADGE_COLOR: [u8; 4] = [245, 158, 11, 255];
#[cfg(not(target_os = "macos"))]
const UPDATE_BADGE_COLOR: [u8; 4] = [16, 185, 129, 255];

/// Menu item id for the "Settings…" entry.
const ID_SETTINGS: &str = "settings";
/// Menu item id for the "About Tile" entry.
const ID_ABOUT: &str = "about";
/// Menu item id for the "Quit" entry.
const ID_QUIT: &str = "quit";
/// Menu item id for checking for or installing an update.
const ID_UPDATE: &str = "update";
/// Menu item id for the Accessibility recovery entry shown while Tile is blocked.
const ID_PERMISSION: &str = "permission";
/// Menu item id for the disabled development-build header. It is never
/// clickable, so it deliberately matches nothing in the event handler.
const ID_DEV_HEADER: &str = "development-header";
/// Menu item id for the actionable warning shown while shortcuts are degraded.
/// Clicking it opens Settings so the user can inspect affected shortcuts.
const ID_HOTKEY_WARNING: &str = "hotkey-warning";
const HOTKEY_WARNING_LABEL: &str = "Some shortcuts aren't working…";
/// Prefix for menu item ids that perform a window action.
const ACTION_ID_PREFIX: &str = "action:";

/// One row of the window-action part of the menu.
enum Entry {
    Single(WindowAction),
    /// An action under a shorter label than its catalogue name, for use
    /// inside a submenu whose title already supplies the context.
    Labelled(&'static str, WindowAction),
    /// A submenu of further entries.
    Group(&'static str, &'static [Entry]),
    Separator,
}

const DISPLAYS: &[Entry] = &[
    Entry::Labelled("Left", WindowAction::DisplayLeft),
    Entry::Labelled("Right", WindowAction::DisplayRight),
    Entry::Labelled("Above", WindowAction::DisplayUp),
    Entry::Labelled("Below", WindowAction::DisplayDown),
];

const ACTION_ENTRIES: &[Entry] = &[
    Entry::Single(WindowAction::LeftHalf),
    Entry::Single(WindowAction::RightHalf),
    Entry::Single(WindowAction::CenterHalf),
    Entry::Separator,
    Entry::Single(WindowAction::Maximize),
    Entry::Single(WindowAction::Restore),
    Entry::Separator,
    Entry::Group("Displays", DISPLAYS),
];

/// The worker thread's queue, as seen by the tray.
///
/// The menu callback runs on Tauri's main event loop, and an animated action
/// holds the pipeline for the whole animation, so running it inline would
/// freeze the menu and the settings window. Queueing behind hotkeys also keeps
/// the two in order rather than racing for the locks.
pub struct MenuActions(Sender<ActionRequest>);

impl MenuActions {
    pub fn new(sender: Sender<ActionRequest>) -> Self {
        Self(sender)
    }

    /// Hands `action` to the worker. Fails only once the worker has exited,
    /// which the caller must tell the user about: the click did nothing.
    fn enqueue(&self, action: WindowAction) -> Result<(), String> {
        self.0
            .send(ActionRequest::from_menu(action))
            .map_err(|err| format!("could not queue {action}: the action worker is gone ({err})"))
    }
}

/// The hotkey in the accelerator syntax the menu library parses.
///
/// Only macOS uses this (see [`native_accelerator`]). Accelerators on a tray
/// menu are display-only: neither platform registers
/// them as shortcuts, so this never competes with Tile's own hotkeys. A string
/// the library cannot parse is dropped silently, leaving the item unlabelled
/// rather than missing.
fn accelerator(hotkey: Hotkey) -> String {
    let m = hotkey.modifiers;
    let mut text = String::new();
    for (modifier, token) in [
        (Modifiers::CONTROL, "Ctrl+"),
        (Modifiers::ALT, "Alt+"),
        (Modifiers::SHIFT, "Shift+"),
        (Modifiers::META, "Super+"),
    ] {
        if m.contains(modifier) {
            text.push_str(token);
        }
    }
    text.push_str(match hotkey.key {
        KeyCode::Backtick => "Backquote",
        KeyCode::Equals => "Equal",
        KeyCode::LeftBracket => "BracketLeft",
        KeyCode::RightBracket => "BracketRight",
        other => other.label(),
    });
    text
}

fn action_item<R: Runtime>(
    app: &AppHandle<R>,
    config: &Config,
    action: WindowAction,
    label: &str,
) -> tauri::Result<MenuItem<R>> {
    let hotkey = config.binding(action);
    MenuItem::with_id(
        app,
        format!("{ACTION_ID_PREFIX}{}", action.id()),
        item_text(label, hotkey),
        true,
        native_accelerator(hotkey),
    )
}

/// The item's text. Windows draws whatever follows a tab right-aligned as the
/// shortcut column, so the hotkey is written there in Tile's own notation
/// (`Win+Left`, as in Settings) instead of the menu library's `Windows+Left`.
fn item_text(label: &str, hotkey: Option<Hotkey>) -> String {
    match hotkey {
        Some(hotkey) if cfg!(windows) => format!("{label}\t{hotkey}"),
        _ => label.to_owned(),
    }
}

/// macOS renders a real key equivalent with its native glyphs (`⌃⌥←`), which
/// is the convention there. Windows uses [`item_text`] instead.
fn native_accelerator(hotkey: Option<Hotkey>) -> Option<String> {
    hotkey.filter(|_| !cfg!(windows)).map(accelerator)
}

/// Builds the window-action rows. Each is boxed so singles and submenus can
/// share one list.
fn action_items<R: Runtime>(
    app: &AppHandle<R>,
    config: &Config,
) -> tauri::Result<Vec<Box<dyn IsMenuItem<R>>>> {
    entry_items(app, config, ACTION_ENTRIES)
}

fn submenu<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    children: &[Box<dyn IsMenuItem<R>>],
) -> tauri::Result<Submenu<R>> {
    let refs: Vec<&dyn IsMenuItem<R>> = children.iter().map(|item| item.as_ref()).collect();
    Submenu::with_items(app, label, true, &refs)
}

fn entry_items<R: Runtime>(
    app: &AppHandle<R>,
    config: &Config,
    entries: &[Entry],
) -> tauri::Result<Vec<Box<dyn IsMenuItem<R>>>> {
    let mut items: Vec<Box<dyn IsMenuItem<R>>> = Vec::new();
    for entry in entries {
        match entry {
            Entry::Single(action) => {
                items.push(Box::new(action_item(app, config, *action, action.label())?));
            }
            Entry::Labelled(label, action) => {
                items.push(Box::new(action_item(app, config, *action, label)?));
            }
            Entry::Group(label, children) => {
                let children = entry_items(app, config, children)?;
                items.push(Box::new(submenu(app, label, &children)?));
            }
            Entry::Separator => items.push(Box::new(PredefinedMenuItem::separator(app)?)),
        }
    }
    Ok(items)
}

/// Builds the tray icon and installs its menu handler.
pub fn build_tray<R: Runtime>(app: &AppHandle<R>, kind: BuildKind) -> tauri::Result<()> {
    let snapshot = TraySnapshot::read(app);
    let status = &snapshot.update;
    let blocked = snapshot.blocked;
    let menu = build_menu(app, kind, &snapshot)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(with_hotkey_note(
            current_tooltip(kind, status, blocked),
            snapshot.degraded,
        ))
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, event| handle_menu_event(app, event.id.as_ref(), kind));

    if let Some(icon) = tray_icon(app, kind, status, blocked) {
        builder = builder.icon(icon);
    }

    #[cfg(target_os = "macos")]
    {
        builder = builder.icon_as_template(true);
    }

    builder.build(app)?;
    Ok(())
}

/// Everything the tray shows, read once so the menu, tooltip and icon of one
/// rebuild always agree with each other.
struct TraySnapshot {
    update: UpdateStatus,
    blocked: bool,
    degraded: bool,
}

impl TraySnapshot {
    fn read<R: Runtime>(app: &AppHandle<R>) -> Self {
        Self {
            update: app.state::<Arc<UpdateManager>>().status(),
            blocked: app.state::<Arc<AppState>>().permission_blocked(),
            degraded: hotkeys_degraded(app),
        }
    }
}

fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    kind: BuildKind,
    snapshot: &TraySnapshot,
) -> tauri::Result<Menu<R>> {
    // A development build says so at the top of its menu, so two running
    // copies are never confused for one another.
    let dev_header = match kind.tray_header() {
        Some(label) => Some((
            MenuItem::with_id(app, ID_DEV_HEADER, label, false, None::<&str>)?,
            PredefinedMenuItem::separator(app)?,
        )),
        None => None,
    };
    // Actionable: clicking opens Settings so the user can see which shortcuts
    // are affected while Tile keeps retrying in the background.
    let hotkey_warning = if snapshot.degraded {
        let (label, enabled) = hotkey_warning_menu_state();
        Some((
            MenuItem::with_id(app, ID_HOTKEY_WARNING, label, enabled, None::<&str>)?,
            PredefinedMenuItem::separator(app)?,
        ))
    } else {
        None
    };

    let settings = MenuItem::with_id(app, ID_SETTINGS, "Settings…", true, None::<&str>)?;
    let (update_label, update_enabled) = update_menu_state(&snapshot.update);
    let update = MenuItem::with_id(app, ID_UPDATE, update_label, update_enabled, None::<&str>)?;
    let about = MenuItem::with_id(app, ID_ABOUT, "About Tile", true, None::<&str>)?;
    let actions_separator = PredefinedMenuItem::separator(app)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, ID_QUIT, "Quit Tile", true, None::<&str>)?;
    let config = app.state::<Arc<AppState>>().config();
    let actions = action_items(app, &config)?;
    // While Accessibility is missing nothing below can work, so the way out
    // comes first.
    let permission = if snapshot.blocked {
        Some((
            MenuItem::with_id(
                app,
                ID_PERMISSION,
                PERMISSION_MENU_LABEL,
                true,
                None::<&str>,
            )?,
            PredefinedMenuItem::separator(app)?,
        ))
    } else {
        None
    };

    let mut items: Vec<&dyn IsMenuItem<R>> = Vec::new();
    if let Some((grant, grant_separator)) = &permission {
        items.push(grant);
        items.push(grant_separator);
    }
    if let Some((header, dev_separator)) = &dev_header {
        items.push(header);
        items.push(dev_separator);
    }
    if let Some((warning, warning_separator)) = &hotkey_warning {
        items.push(warning);
        items.push(warning_separator);
    }
    items.extend(actions.iter().map(|item| item.as_ref()));
    items.push(&actions_separator);
    items.push(&about);
    items.push(&settings);
    items.push(&update);
    items.push(&separator);
    items.push(&quit);

    Menu::with_items(app, &items)
}

const PERMISSION_MENU_LABEL: &str = "Grant Accessibility Permission…";

/// The tooltip, with a missing permission taking precedence over update and
/// development labelling: it is the one state in which Tile does nothing.
fn current_tooltip(kind: BuildKind, status: &UpdateStatus, blocked: bool) -> String {
    if blocked {
        "Tile — Accessibility permission needed".into()
    } else {
        tray_tooltip(kind, status)
    }
}

/// Whether the tray icon should carry a status badge.
fn needs_badge(kind: BuildKind, status: &UpdateStatus) -> bool {
    kind.is_development()
        || matches!(status, UpdateStatus::Available { .. })
        || ready_version(status).is_some()
}

/// Returns `(center_x, center_y, badge_radius, outer_radius)` for the colored
/// Windows/Linux tray badge, sized proportionally to the icon so the ring stays
/// legible after downscaling to 16–32 px tray metrics.
#[cfg(not(target_os = "macos"))]
fn colored_badge_geometry(width: u32, height: u32) -> (f64, f64, f64, f64) {
    let side = f64::from(width.min(height));
    let badge_radius = side * 0.175;
    let ring_width = (side * 0.055).max(1.5);
    let outer_radius = badge_radius + ring_width;
    let margin = side * 0.02;
    let center_x = f64::from(width) - outer_radius - margin;
    let center_y = f64::from(height) - outer_radius - margin;
    (center_x, center_y, badge_radius, outer_radius)
}

/// Porter-Duff source-over composite of an opaque RGB color with coverage
/// `src_alpha` onto an RGBA pixel.
#[cfg(not(target_os = "macos"))]
fn blend_over(dst: [u8; 4], src: [u8; 4], src_alpha: f64) -> [u8; 4] {
    let sa = src_alpha.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return dst;
    }
    if sa >= 1.0 {
        return [src[0], src[1], src[2], 255];
    }
    let da = f64::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return [0, 0, 0, 0];
    }
    let mix = |s: u8, d: u8| -> u8 {
        let num = f64::from(s) * sa + f64::from(d) * da * (1.0 - sa);
        (num / out_a).round().clamp(0.0, 255.0) as u8
    };
    [
        mix(src[0], dst[0]),
        mix(src[1], dst[1]),
        mix(src[2], dst[2]),
        (out_a * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Adds a status badge to the normal icon without requiring another asset.
#[cfg(not(target_os = "macos"))]
fn badged_icon(color: [u8; 4]) -> tauri::Result<tauri::image::Image<'static>> {
    let icon = tauri::image::Image::from_bytes(TRAY_ICON)?;
    let width = icon.width();
    let height = icon.height();
    let mut pixels = icon.rgba().to_vec();

    let (center_x, center_y, badge_radius, outer_radius) = colored_badge_geometry(width, height);
    let coverage = |distance: f64, radius: f64| (radius + 0.5 - distance).clamp(0.0, 1.0);

    let min_x = (center_x - outer_radius - 1.0).floor().max(0.0) as u32;
    let max_x = (center_x + outer_radius + 1.0)
        .ceil()
        .min(f64::from(width.saturating_sub(1))) as u32;
    let min_y = (center_y - outer_radius - 1.0).floor().max(0.0) as u32;
    let max_y = (center_y + outer_radius + 1.0)
        .ceil()
        .min(f64::from(height.saturating_sub(1))) as u32;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let distance = (f64::from(x) - center_x).hypot(f64::from(y) - center_y);
            if distance > outer_radius + 1.0 {
                continue;
            }
            let outer_cov = coverage(distance, outer_radius);
            if outer_cov <= 0.0 {
                continue;
            }
            let offset = ((y * width + x) * 4) as usize;
            let base = [
                pixels[offset],
                pixels[offset + 1],
                pixels[offset + 2],
                pixels[offset + 3],
            ];
            let with_ring = blend_over(base, BADGE_RING_COLOR, outer_cov);
            let inner_cov = coverage(distance, badge_radius);
            let final_pixel = blend_over(with_ring, color, inner_cov);
            pixels[offset..offset + 4].copy_from_slice(&final_pixel);
        }
    }

    Ok(tauri::image::Image::new_owned(pixels, width, height))
}

/// Returns `(center_x, center_y, badge_radius, outer_radius)` for the macOS
/// menu bar template badge cutout. The 2.5 px cutout gap and 1.5 px inset keep
/// the lower-right outlined ghost pane cleanly clipped without 1 px stroke
/// fragments.
#[cfg(target_os = "macos")]
fn template_badge_geometry(width: u32, height: u32) -> (f64, f64, f64, f64) {
    let badge_radius = f64::from(width.min(height)) / 8.0;
    let gap = 2.5;
    let center_x = f64::from(width) - badge_radius - 1.5;
    let center_y = f64::from(height) - badge_radius - 1.5;
    let outer_radius = badge_radius + gap;
    (center_x, center_y, badge_radius, outer_radius)
}

/// Adds a status badge to the template glyph. Template images are tinted by
/// macOS, so the badge is carved out with alpha rather than colour: a solid dot
/// separated from the glyph by a transparent ring.
#[cfg(target_os = "macos")]
fn template_badged_icon() -> tauri::Result<tauri::image::Image<'static>> {
    let icon = tauri::image::Image::from_bytes(MENU_BAR_TEMPLATE)?;
    let width = icon.width();
    let height = icon.height();
    let mut pixels = icon.rgba().to_vec();

    let (center_x, center_y, badge_radius, outer_radius) = template_badge_geometry(width, height);

    // Antialiased coverage: fully covered a half pixel inside the radius,
    // fully clear a half pixel outside it.
    let coverage = |distance: f64, radius: f64| (radius + 0.5 - distance).clamp(0.0, 1.0);

    for y in 0..height {
        for x in 0..width {
            let dx = f64::from(x) - center_x;
            let dy = f64::from(y) - center_y;
            let distance = dx.hypot(dy);
            if distance > outer_radius + 1.0 {
                continue;
            }
            let offset = ((y * width + x) * 4) as usize;
            let previous = f64::from(pixels[offset + 3]);
            let alpha = (previous * (1.0 - coverage(distance, outer_radius)))
                .max(coverage(distance, badge_radius) * 255.0);
            pixels[offset..offset + 4].copy_from_slice(&[0, 0, 0, alpha.round() as u8]);
        }
    }

    Ok(tauri::image::Image::new_owned(pixels, width, height))
}

#[cfg(target_os = "macos")]
fn tray_icon<R: Runtime>(
    _app: &AppHandle<R>,
    kind: BuildKind,
    status: &UpdateStatus,
    blocked: bool,
) -> Option<tauri::image::Image<'static>> {
    if blocked || needs_badge(kind, status) {
        template_badged_icon()
            .map_err(|err| log::warn!("could not create badged tray icon: {err}"))
            .ok()
    } else {
        tauri::image::Image::from_bytes(MENU_BAR_TEMPLATE)
            .map_err(|err| log::warn!("could not load tray icon: {err}"))
            .ok()
    }
}

#[cfg(not(target_os = "macos"))]
fn tray_icon<R: Runtime>(
    _app: &AppHandle<R>,
    kind: BuildKind,
    status: &UpdateStatus,
    blocked: bool,
) -> Option<tauri::image::Image<'static>> {
    let badge = if blocked {
        Some(BLOCKED_BADGE_COLOR)
    } else if !needs_badge(kind, status) {
        None
    } else if kind.is_development() {
        Some(DEV_BADGE_COLOR)
    } else {
        Some(UPDATE_BADGE_COLOR)
    };
    match badge {
        Some(color) => badged_icon(color)
            .map_err(|err| log::warn!("could not create badged tray icon: {err}"))
            .ok(),
        None => tauri::image::Image::from_bytes(TRAY_ICON)
            .map_err(|err| log::warn!("could not load tray icon: {err}"))
            .ok(),
    }
}

fn tray_tooltip(kind: BuildKind, status: &UpdateStatus) -> String {
    if let UpdateStatus::Available { version, .. } = status {
        format!("Tile — {version} available")
    } else if let Some(version) = ready_version(status) {
        format!("Tile — relaunch to finish {version}")
    } else if let UpdateStatus::Error { kind: cause } = status {
        format!(
            "{} — update failed ({})",
            kind.tray_tooltip(),
            cause.short_cause()
        )
    } else {
        kind.tray_tooltip().to_string()
    }
}

/// Whether the hotkey backend reports shortcuts it cannot serve right now.
fn hotkeys_degraded<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.state::<Arc<AppState>>()
        .hotkey_status()
        .report
        .is_some_and(|report| report.hook_unavailable)
}

fn with_hotkey_note(tooltip: String, degraded: bool) -> String {
    if degraded {
        format!("{tooltip} — some shortcuts aren't working")
    } else {
        tooltip
    }
}

fn ready_version(status: &UpdateStatus) -> Option<&str> {
    #[cfg(target_os = "macos")]
    if let UpdateStatus::ReadyToRelaunch { version } = status {
        return Some(version);
    }
    let _ = status;
    None
}

fn update_menu_state(status: &UpdateStatus) -> (String, bool) {
    if let Some(version) = ready_version(status) {
        return (format!("Relaunch Tile {version}"), true);
    }
    match status {
        UpdateStatus::Unavailable => (
            "Check for Updates (Unavailable in Development)".into(),
            false,
        ),
        UpdateStatus::Idle | UpdateStatus::Current => ("Check for Updates…".into(), true),
        UpdateStatus::Checking => ("Checking for Updates…".into(), false),
        UpdateStatus::Available { version, .. } => (format!("Update Tile to {version}…"), true),
        UpdateStatus::Downloading { version, .. } => {
            (format!("Downloading Tile {version}…"), false)
        }
        #[cfg(target_os = "macos")]
        UpdateStatus::ReadyToRelaunch { .. } => unreachable!("handled before match"),
        UpdateStatus::Error { kind } => (
            format!("Update Failed ({}) — Retry…", kind.short_cause()),
            true,
        ),
    }
}

/// Rebuilds the tray from the current update, permission and hotkey state.
///
/// Callers on any thread hand the rebuild to the main thread, so rebuilds run
/// one at a time, in order, and each reads the state as it is when it runs: a
/// rebuild queued earlier can never land after a newer one with older state.
pub fn sync_update_state<R: Runtime>(app: &AppHandle<R>) {
    let handle = app.clone();
    if let Err(err) = app.run_on_main_thread(move || rebuild(&handle)) {
        log::warn!("could not schedule a tray update: {err}");
    }
}

fn rebuild<R: Runtime>(app: &AppHandle<R>) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let kind = app.state::<Arc<AppState>>().build_kind();
    let snapshot = TraySnapshot::read(app);
    let status = &snapshot.update;
    let blocked = snapshot.blocked;
    match build_menu(app, kind, &snapshot) {
        Ok(menu) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                log::warn!("could not update tray menu: {err}");
            }
        }
        Err(err) => log::warn!("could not rebuild tray menu: {err}"),
    }
    if let Err(err) = tray.set_tooltip(Some(with_hotkey_note(
        current_tooltip(kind, status, blocked),
        snapshot.degraded,
    ))) {
        log::warn!("could not update tray tooltip: {err}");
    }
    if let Some(icon) = tray_icon(app, kind, status, blocked) {
        if let Err(err) = tray.set_icon(Some(icon)) {
            log::warn!("could not update tray icon: {err}");
        }
        #[cfg(target_os = "macos")]
        if let Err(err) = tray.set_icon_as_template(true) {
            log::warn!("could not keep tray icon as a template: {err}");
        }
    }
}

fn hotkey_warning_menu_state() -> (&'static str, bool) {
    (HOTKEY_WARNING_LABEL, true)
}

fn opens_settings_menu_id(id: &str) -> bool {
    matches!(id, ID_SETTINGS | ID_PERMISSION | ID_HOTKEY_WARNING)
}

fn handle_menu_event<R: Runtime>(app: &AppHandle<R>, id: &str, kind: BuildKind) {
    match id {
        ID_ABOUT => {
            if let Err(err) = window::open_about(app) {
                log::error!("failed to open about window: {err}");
            }
        }
        // Settings hosts the permission panel and per-shortcut status details.
        id if opens_settings_menu_id(id) => {
            if let Err(err) = window::open_settings(app, kind) {
                log::error!("failed to open settings window: {err}");
            }
        }
        ID_UPDATE => {
            let status = app.state::<Arc<UpdateManager>>().status();
            match status {
                #[cfg(target_os = "macos")]
                UpdateStatus::ReadyToRelaunch { .. } => {
                    if let Err(err) = crate::update::relaunch(app) {
                        log::error!("failed to relaunch Tile: {err}");
                    }
                }
                _ => {
                    let check_for_updates = !matches!(status, UpdateStatus::Available { .. });
                    if let Err(err) = window::open_updates(app, check_for_updates) {
                        log::error!("failed to open update window: {err}");
                    }
                }
            }
        }
        ID_QUIT => {
            log::info!("Quit chosen from the tray menu");
            app.state::<Arc<AppState>>().shutdown_hotkeys();
            app.exit(0);
        }
        other => match other
            .strip_prefix(ACTION_ID_PREFIX)
            .map(WindowAction::from_str)
        {
            Some(Ok(action)) => {
                if let Err(err) = app.state::<MenuActions>().enqueue(action) {
                    log::error!("{err}");
                    crate::feedback::show_menu_notice(app, crate::feedback::WORKER_GONE_MESSAGE);
                }
            }
            _ => log::warn!("unknown tray menu id: {other}"),
        },
    }
}

/// Rebuilds the menu so its shortcut labels follow the current bindings.
pub fn sync_bindings<R: Runtime>(app: &AppHandle<R>) {
    sync_update_state(app);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::UpdateErrorKind;

    #[test]
    fn accelerators_use_the_menu_library_tokens() {
        let base = Hotkey::new(Modifiers::META, KeyCode::Left);
        assert_eq!(accelerator(base), "Super+Left");
        assert_eq!(
            accelerator(Hotkey::new(
                Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT,
                KeyCode::Equals
            )),
            "Ctrl+Alt+Shift+Equal"
        );
    }

    #[test]
    fn windows_writes_the_shortcut_in_tiles_own_notation() {
        let hotkey = Hotkey::new(Modifiers::META | Modifiers::ALT, KeyCode::Left);
        if cfg!(windows) {
            assert_eq!(item_text("Left", Some(hotkey)), "Left\tAlt+Win+Left");
            assert_eq!(native_accelerator(Some(hotkey)), None);
        } else {
            assert_eq!(item_text("Left", Some(hotkey)), "Left");
            assert_eq!(
                native_accelerator(Some(hotkey)).as_deref(),
                Some("Alt+Super+Left")
            );
        }
        assert_eq!(item_text("Left", None), "Left");
        assert_eq!(item_text("Center Column", None), "Center Column");
        assert_eq!(native_accelerator(None), None);
    }

    #[test]
    fn every_menu_action_appears_once() {
        fn collect(entries: &[Entry], seen: &mut std::collections::HashSet<WindowAction>) {
            for entry in entries {
                match entry {
                    Entry::Single(action) | Entry::Labelled(_, action) => {
                        assert!(seen.insert(*action), "{action} appears twice in the menu");
                    }
                    Entry::Group(_, children) => collect(children, seen),
                    Entry::Separator => {}
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        collect(ACTION_ENTRIES, &mut seen);
        for action in WindowAction::ALL {
            assert!(seen.contains(&action), "{action} missing from the menu");
        }
    }

    #[test]
    fn update_menu_labels_follow_status() {
        assert_eq!(
            update_menu_state(&UpdateStatus::Checking),
            ("Checking for Updates…".into(), false)
        );
        assert_eq!(
            update_menu_state(&UpdateStatus::Available {
                version: "1.2.3".into(),
                notes: None,
                date: None,
            }),
            ("Update Tile to 1.2.3…".into(), true)
        );
        assert!(!update_menu_state(&UpdateStatus::Unavailable).1);
    }

    #[test]
    fn failed_updates_name_the_cause_and_stay_retryable() {
        let failed = UpdateStatus::Error {
            kind: UpdateErrorKind::Offline,
        };
        assert_eq!(
            update_menu_state(&failed),
            ("Update Failed (offline) — Retry…".into(), true)
        );
        assert_eq!(
            tray_tooltip(BuildKind::Installed, &failed),
            format!(
                "{} — update failed (offline)",
                BuildKind::Installed.tray_tooltip()
            )
        );
    }

    #[test]
    fn available_updates_change_the_tooltip() {
        assert_eq!(
            tray_tooltip(
                BuildKind::Installed,
                &UpdateStatus::Available {
                    version: "1.2.3".into(),
                    notes: None,
                    date: None,
                }
            ),
            "Tile — 1.2.3 available"
        );
    }

    #[test]
    fn degraded_shortcuts_add_a_note_to_the_tooltip_until_they_recover() {
        assert_eq!(
            with_hotkey_note("Tile".into(), true),
            "Tile — some shortcuts aren't working"
        );
        assert_eq!(with_hotkey_note("Tile".into(), false), "Tile");
    }

    #[test]
    fn hotkey_warning_menu_item_is_clickable_and_routes_to_settings() {
        let (label, enabled) = hotkey_warning_menu_state();
        assert_eq!(label, "Some shortcuts aren't working…");
        assert!(enabled, "hotkey warning item must be clickable");
        assert!(opens_settings_menu_id(ID_HOTKEY_WARNING));
        assert!(opens_settings_menu_id(ID_SETTINGS));
        assert!(opens_settings_menu_id(ID_PERMISSION));
        assert!(!opens_settings_menu_id(ID_ABOUT));
    }

    #[test]
    fn a_missing_permission_takes_over_the_tooltip() {
        let available = UpdateStatus::Available {
            version: "1.2.3".into(),
            notes: None,
            date: None,
        };
        for kind in [BuildKind::Installed, BuildKind::Development] {
            assert_eq!(
                current_tooltip(kind, &available, true),
                "Tile — Accessibility permission needed"
            );
            assert_eq!(
                current_tooltip(kind, &available, false),
                tray_tooltip(kind, &available)
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn menu_bar_glyph_carries_its_shape_in_alpha_only() {
        let icon = tauri::image::Image::from_bytes(MENU_BAR_TEMPLATE).expect("template loads");
        assert!(
            icon.rgba()
                .chunks_exact(4)
                .all(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0),
            "template images must carry shape in alpha only"
        );
        assert!(
            icon.rgba().chunks_exact(4).any(|pixel| pixel[3] > 0),
            "template must not be fully transparent"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn badge_is_opaque_and_confined_to_the_lower_right_corner() {
        let icon = tauri::image::Image::from_bytes(MENU_BAR_TEMPLATE).expect("template loads");
        let (width, height) = (icon.width(), icon.height());
        let plain = icon.rgba().to_vec();

        let badged = template_badged_icon().expect("badged template renders");
        assert_eq!((badged.width(), badged.height()), (width, height));
        let badged = badged.rgba();

        let (center_x, center_y, badge_radius, outer_radius) =
            template_badge_geometry(width, height);
        let touched_radius = outer_radius + 1.0;

        let mut badge_centre_alpha = None;
        let mut ring_pixels_checked = 0usize;
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                let pixel = &badged[offset..offset + 4];
                assert_eq!(
                    (pixel[0], pixel[1], pixel[2]),
                    (0, 0, 0),
                    "badging must keep the image a template"
                );

                let distance = (f64::from(x) - center_x).hypot(f64::from(y) - center_y);
                if distance > touched_radius {
                    assert_eq!(
                        pixel[3],
                        plain[offset + 3],
                        "badge changed pixel ({x}, {y}) outside its own region"
                    );
                } else if distance > badge_radius + 0.5 && distance < outer_radius - 0.5 {
                    assert_eq!(
                        pixel[3], 0,
                        "cutout ring pixel ({x}, {y}) must be fully transparent"
                    );
                    ring_pixels_checked += 1;
                } else if distance < 1.0 {
                    badge_centre_alpha = Some(pixel[3]);
                }
            }
        }

        assert!(
            ring_pixels_checked > 0,
            "cutout ring must clear pixels between badge and glyph"
        );
        assert_eq!(
            badge_centre_alpha,
            Some(255),
            "the badge dot itself must be solid"
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn colored_badge_draws_ring_and_dot_without_touching_rest_of_icon() {
        let plain_icon = tauri::image::Image::from_bytes(TRAY_ICON).expect("tray icon loads");
        let (width, height) = (plain_icon.width(), plain_icon.height());
        let plain = plain_icon.rgba().to_vec();

        let badged = badged_icon(UPDATE_BADGE_COLOR).expect("badged tray icon renders");
        assert_eq!((badged.width(), badged.height()), (width, height));
        let badged = badged.rgba();

        let (center_x, center_y, badge_radius, outer_radius) =
            colored_badge_geometry(width, height);
        let touched_radius = outer_radius + 1.0;

        let mut dot_pixels = 0usize;
        let mut ring_pixels = 0usize;
        for y in 0..height {
            for x in 0..width {
                let offset = ((y * width + x) * 4) as usize;
                let pixel = &badged[offset..offset + 4];
                let distance = (f64::from(x) - center_x).hypot(f64::from(y) - center_y);
                if distance > touched_radius {
                    assert_eq!(
                        pixel,
                        &plain[offset..offset + 4],
                        "badge changed pixel ({x}, {y}) outside its own region"
                    );
                } else if distance < badge_radius - 1.0 {
                    assert_eq!(pixel, &UPDATE_BADGE_COLOR, "badge interior pixel mismatch");
                    dot_pixels += 1;
                } else if distance > badge_radius + 1.0 && distance < outer_radius - 1.0 {
                    assert_eq!(pixel, &BADGE_RING_COLOR, "badge ring pixel mismatch");
                    ring_pixels += 1;
                }
            }
        }

        assert!(dot_pixels > 0, "badge must draw solid dot interior");
        assert!(ring_pixels > 0, "badge must draw solid separating ring");
    }

    #[test]
    fn badges_only_appear_for_development_or_pending_updates() {
        assert!(needs_badge(BuildKind::Development, &UpdateStatus::Current));
        assert!(needs_badge(
            BuildKind::Installed,
            &UpdateStatus::Available {
                version: "1.2.3".into(),
                notes: None,
                date: None,
            }
        ));
        assert!(!needs_badge(BuildKind::Installed, &UpdateStatus::Current));
    }

    /// A downloaded update waiting on a relaunch still deserves a badge, so the
    /// tray keeps nudging until the user restarts.
    #[cfg(target_os = "macos")]
    #[test]
    fn updates_waiting_on_a_relaunch_keep_their_badge() {
        assert!(needs_badge(
            BuildKind::Installed,
            &UpdateStatus::ReadyToRelaunch {
                version: "1.2.3".into(),
            }
        ));
    }
}
