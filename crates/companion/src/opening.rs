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
    /// What a Mac's title bar adds to the window. The others have no frame.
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
    let room = room(event_loop, &screen)?;
    let (size, position) = room.opening();
    log::info!("{room:?}: opens at {size:?}, {position:?}");
    Some((size, (!cfg!(target_os = "macos")).then_some(position)))
}

#[cfg(target_os = "linux")]
fn room(event_loop: &ActiveEventLoop, screen: &MonitorHandle) -> Option<Room> {
    let (at, size) = (screen.position(), screen.size());
    let said = [at.x, at.y, at.x + size.width as i32, at.y + size.height as i32].map(f64::from);
    let (all, work) = desktop().unwrap_or((said, None));
    let lone = event_loop.available_monitors().count() == 1;
    let [left, top, right, bottom] = usable(if lone { all } else { said }, work);
    Some(Room { left, top, width: right - left, height: bottom - top, scale: screen.scale_factor(), frame: (0.0, 0.0) })
        .filter(|room| room.width > 0.0 && room.height > 0.0)
}

/// What the desktop's bars leave of a screen. A desktop has one work area for all its screens together, so it only
/// counts where it is on this one.
#[cfg(target_os = "linux")]
fn usable(screen: [f64; 4], work: Option<[f64; 4]>) -> [f64; 4] {
    let work = work.unwrap_or(screen);
    [screen[0].max(work[0]), screen[1].max(work[1]), screen[2].min(work[2]), screen[3].min(work[3])]
}

/// Left, top, right and bottom of all screens together, and of the work area of the desktop that is in front, if the
/// window manager says it.
///
/// A lone screen is as large as all of them. Its own word is not good enough: on a Wayland desktop at 125%, where
/// windows like this one are drawn larger and then shrunk, it has given its size without that.
#[cfg(target_os = "linux")]
fn desktop() -> Option<([f64; 4], Option<[f64; 4]>)> {
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt},
    };
    let (x, screen) = x11rb::connect(None).ok()?;
    let screen = x.setup().roots.get(screen)?;
    let numbers = |name: &str| -> Option<Vec<u32>> {
        let name = x.intern_atom(true, name.as_bytes()).ok()?.reply().ok()?.atom;
        let said = x.get_property(false, screen.root, name, AtomEnum::CARDINAL, 0, 256).ok()?.reply().ok()?;
        Some(said.value32()?.collect())
    };
    let front = numbers("_NET_CURRENT_DESKTOP").and_then(|n| n.first().copied()).unwrap_or(0) as usize;
    let work = numbers("_NET_WORKAREA").and_then(|areas| {
        let &[left, top, width, height] = areas.as_chunks().0.get(front)?;
        Some([left, top, left + width, top + height].map(f64::from))
    });
    Some(([0.0, 0.0, screen.width_in_pixels.into(), screen.height_in_pixels.into()], work))
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn room(_: &ActiveEventLoop, screen: &MonitorHandle) -> Option<Room> {
    use slint::winit_030::winit::platform::windows::MonitorHandleExtWindows;
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetMonitorInfoW, MONITORINFO},
    };
    const NOTHING: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut about =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: NOTHING, rcWork: NOTHING, dwFlags: 0 };
    // SAFETY: the call only fills in the structure it is given, which outlives it and says its own size.
    let known = unsafe { GetMonitorInfoW(screen.hmonitor() as _, &mut about) } != 0;
    let [left, top, right, bottom] =
        [about.rcWork.left, about.rcWork.top, about.rcWork.right, about.rcWork.bottom].map(f64::from);
    let scale = screen.scale_factor();
    let room = Room { left, top, width: right - left, height: bottom - top, scale, frame: (0.0, 0.0) };
    known.then_some(room)
}

#[cfg(target_os = "macos")]
fn room(_: &ActiveEventLoop, _: &MonitorHandle) -> Option<Room> {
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

    const NO_FRAME: (f64, f64) = (0.0, 0.0);

    #[test]
    fn it_opens_whole_and_in_the_middle() {
        // Windows, with a taskbar of 48.
        let windows =
            |width: f64, height: f64, scale: f64| opens([0.0, 0.0, width, height - 48.0 * scale], scale, NO_FRAME);
        assert_eq!(windows(1920.0, 1080.0, 1.0), ((1200.0, 760.0), (360, 136)));
        assert_eq!(windows(1920.0, 1080.0, 1.25), ((1200.0, 760.0), (210, 35)));
        assert_eq!(windows(1920.0, 1080.0, 1.5), ((1200.0, 672.0), (60, 0)));
        assert_eq!(windows(1366.0, 768.0, 1.0), ((1200.0, 720.0), (83, 0)));
        assert_eq!(windows(1024.0, 768.0, 1.0), ((1024.0, 720.0), (0, 0)));
    }

    #[test]
    fn a_macs_title_bar_counts() {
        assert_eq!(opens([0.0, 25.0, 1440.0, 775.0], 1.0, (0.0, 28.0)).0, (1200.0, 747.0));
    }

    #[test]
    fn it_is_never_smaller_than_its_screens_fit_in() {
        assert_eq!(opens([0.0, 0.0, 1366.0, 708.0], 1.25, NO_FRAME), ((1092.0, 600.0), (1, 0)));
        assert_eq!(opens([0.0, 0.0, 1024.0, 696.0], 1.5, NO_FRAME), ((900.0, 600.0), (0, 0)));
    }

    #[test]
    fn it_stays_clear_of_a_bar_at_the_left_or_top_and_on_its_own_screen() {
        assert_eq!(opens([1990.0, 32.0, 1850.0, 1048.0], 1.0, NO_FRAME), ((1200.0, 760.0), (2315, 176)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_work_area_counts_where_it_is_on_the_screen() {
        // GNOME at 125% on 1920x1200, as X11 programs are told it.
        let [left, top, right, bottom] = usable([0.0, 0.0, 3072.0, 1920.0], Some([0.0, 64.0, 3072.0, 1920.0]));
        assert_eq!(opens([left, top, right - left, bottom - top], 2.0, NO_FRAME), ((1200.0, 760.0), (336, 232)));
        assert_eq!(
            usable([1920.0, 0.0, 3840.0, 1080.0], Some([70.0, 32.0, 3840.0, 2160.0])),
            [1920.0, 32.0, 3840.0, 1080.0]
        );
        assert_eq!(usable([0.0, 0.0, 1024.0, 768.0], None), [0.0, 0.0, 1024.0, 768.0]);
    }
}
