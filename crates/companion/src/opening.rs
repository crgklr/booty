//! How large the window opens, and where: whole on the screen, clear of the taskbar, the Dock and the like.

use slint::{
    LogicalSize, PhysicalPosition,
    winit_030::winit::{event_loop::ActiveEventLoop, monitor::MonitorHandle},
};

/// What the screens were drawn at, and the least they fit in, without the window's frame.
const FULL: (f64, f64) = (1200.0, 760.0);
const LEAST: (f64, f64) = (900.0, 600.0);

/// The part of a screen that windows may use, in its own pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Room {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    /// Its pixels to one of the app's.
    scale: f64,
    /// What the window's frame adds to its width and height.
    frame: (f64, f64),
}

impl Room {
    fn opening(&self) -> (LogicalSize, PhysicalPosition) {
        let fit =
            |room: f64, frame: f64, full: f64, least: f64| ((room - frame) / self.scale).floor().clamp(least, full);
        let width = fit(self.width, self.frame.0, FULL.0, LEAST.0);
        let height = fit(self.height, self.frame.1, FULL.1, LEAST.1);
        // Where even the smallest does not fit, its top left corner stays in sight.
        let middle = |start: f64, room: f64, size: f64, frame: f64| {
            (start + ((room - size * self.scale - frame) / 2.0).max(0.0)).round() as i32
        };
        let left = middle(self.left, self.width, width, self.frame.0);
        let top = middle(self.top, self.height, height, self.frame.1);
        (LogicalSize::new(width as f32, height as f32), PhysicalPosition::new(left, top))
    }
}

/// `None` where the system does not say: the window then opens as the system likes. A Mac centers it by itself.
pub fn opening(event_loop: &ActiveEventLoop) -> Option<(LogicalSize, Option<PhysicalPosition>)> {
    let screen = event_loop.primary_monitor().or_else(|| event_loop.available_monitors().next())?;
    let room = room(&screen)?;
    let (size, position) = room.opening();
    log::info!("{room:?}: opens at {size:?}, {position:?}");
    Some((size, (!cfg!(target_os = "macos")).then_some(position)))
}

#[cfg(target_os = "linux")]
fn room(screen: &MonitorHandle) -> Option<Room> {
    let scale = screen.scale_factor();
    let (at, size) = (screen.position(), screen.size());
    let whole = [at.x, at.y, at.x + size.width as i32, at.y + size.height as i32].map(f64::from);
    // A desktop has one work area for all its screens together, so it only counts where it is on this one.
    let work = work_area().unwrap_or(whole);
    let [left, top] = [0, 1].map(|n| whole[n].max(work[n]));
    let [right, bottom] = [2, 3].map(|n| whole[n].min(work[n]));
    // The frame is only known once the window is there. This is as much as the usual desktops have.
    Some(Room { left, top, width: right - left, height: bottom - top, scale, frame: (2.0 * scale, 40.0 * scale) })
        .filter(|room| room.width > 0.0 && room.height > 0.0)
}

/// Left, top, right and bottom, as the window manager says it for the desktop that is in front.
#[cfg(target_os = "linux")]
fn work_area() -> Option<[f64; 4]> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    let (x, screen) = x11rb::connect(None).ok()?;
    let root = x.setup().roots.get(screen)?.root;
    let numbers = |name: &str| -> Option<Vec<u32>> {
        let name = x.intern_atom(true, name.as_bytes()).ok()?.reply().ok()?.atom;
        let said = x.get_property(false, root, name, AtomEnum::CARDINAL, 0, 256).ok()?.reply().ok()?;
        Some(said.value32()?.collect())
    };
    let desktop = numbers("_NET_CURRENT_DESKTOP").and_then(|n| n.first().copied()).unwrap_or(0) as usize;
    let areas = numbers("_NET_WORKAREA")?;
    let &[left, top, width, height] = areas.as_chunks().0.get(desktop)?;
    Some([left, top, left + width, top + height].map(f64::from))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn room(screen: &MonitorHandle) -> Option<Room> {
    use slint::winit_030::winit::platform::windows::MonitorHandleExtWindows;
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MONITORINFO},
        UI::{HiDpi::AdjustWindowRectExForDpi, WindowsAndMessaging::WS_OVERLAPPEDWINDOW},
    };
    const NOTHING: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let size = |r: &RECT| (f64::from(r.right - r.left), f64::from(r.bottom - r.top));
    let scale = screen.scale_factor();
    let mut about =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: NOTHING, rcWork: NOTHING, dwFlags: 0 };
    let mut frame = NOTHING;
    // SAFETY: both calls only fill in the structure they are given, which outlives them and says its own size.
    let known = unsafe {
        GetMonitorInfoW(screen.hmonitor() as _, &mut about) != 0
            && AdjustWindowRectExForDpi(&mut frame, WS_OVERLAPPEDWINDOW, 0, 0, (96.0 * scale) as u32) != 0
    };
    let (work, (width, height)) = (about.rcWork, size(&about.rcWork));
    let room = Room { left: work.left.into(), top: work.top.into(), width, height, scale, frame: size(&frame) };
    known.then_some(room)
}

#[cfg(target_os = "macos")]
fn room(_: &MonitorHandle) -> Option<Room> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWindow, NSWindowStyleMask};
    let main = MainThreadMarker::new()?;
    let area = NSScreen::mainScreen(main)?.visibleFrame();
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let framed = NSWindow::frameRectForContentRect_styleMask(area, style, main);
    let frame = (framed.size.width - area.size.width, framed.size.height - area.size.height);
    // A Mac measures all this in points, as the app does.
    Some(Room {
        left: area.origin.x,
        top: area.origin.y,
        width: area.size.width,
        height: area.size.height,
        scale: 1.0,
        frame,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(room: [f64; 4], scale: f64, frame: (f64, f64)) -> ((f32, f32), (i32, i32)) {
        let [left, top, width, height] = room;
        let (size, at) = Room { left, top, width, height, scale, frame }.opening();
        ((size.width, size.height), (at.x, at.y))
    }

    #[test]
    fn it_opens_whole_and_in_the_middle() {
        // Windows: a taskbar of 48, and a frame of 16 by 39.
        let windows = |width: f64, height: f64, scale: f64| {
            opens([0.0, 0.0, width, height - 48.0 * scale], scale, ((16.0 * scale).round(), (39.0 * scale).round()))
        };
        assert_eq!(windows(1920.0, 1080.0, 1.0), ((1200.0, 760.0), (352, 117)));
        assert_eq!(windows(1920.0, 1080.0, 1.25), ((1200.0, 760.0), (200, 11)));
        assert_eq!(windows(1920.0, 1080.0, 1.5), ((1200.0, 632.0), (48, 1)));
        assert_eq!(windows(1366.0, 768.0, 1.0), ((1200.0, 681.0), (75, 0)));
        assert_eq!(windows(1024.0, 768.0, 1.0), ((1008.0, 681.0), (0, 0)));
    }

    #[test]
    fn it_is_never_smaller_than_its_screens_fit_in() {
        assert_eq!(opens([0.0, 0.0, 1366.0, 708.0], 1.25, (20.0, 49.0)), ((1076.0, 600.0), (1, 0)));
        assert_eq!(opens([0.0, 0.0, 1024.0, 696.0], 1.5, (24.0, 59.0)), ((900.0, 600.0), (0, 0)));
    }

    #[test]
    fn it_stays_clear_of_a_bar_at_the_left_or_top_and_on_its_own_screen() {
        assert_eq!(opens([1990.0, 32.0, 1850.0, 1048.0], 1.0, (2.0, 40.0)), ((1200.0, 760.0), (2314, 156)));
    }
}
