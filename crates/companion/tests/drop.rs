//! Files dragged onto a window on X11, by a pretend file manager that is slow to say which files they are.
//! It needs Xvfb, and starts one of its own. Without it there is nothing to test with, and it says so.
#![cfg(target_os = "linux")]

use std::{
    io::Read,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    platform::{pump_events::EventLoopExtPumpEvents, x11::EventLoopBuilderExtX11},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowAttributes, WindowId},
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, Gravity, PropMode,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

struct Xvfb(Child);

impl Drop for Xvfb {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A display that nobody sees, and its name.
fn display() -> Option<(Xvfb, String)> {
    let mut server = Command::new("Xvfb")
        .args(["-displayfd", "1", "-screen", "0", "800x600x24", "-nolisten", "tcp"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = server.stdout.take()?;
    let server = Xvfb(server);
    let (mut name, mut byte) = (String::from(":"), [0]);
    while out.read(&mut byte).ok()? == 1 && byte[0] != b'\n' {
        name.push(byte[0] as char);
    }
    Some((server, name))
}

#[derive(Default)]
struct App {
    window: Option<Window>,
    hovered: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, on: &ActiveEventLoop) {
        self.window = on.create_window(WindowAttributes::default()).ok();
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::HoveredFile(file) => self.hovered.push(file),
            WindowEvent::DroppedFile(file) => self.dropped.push(file),
            _ => {}
        }
    }
}

/// The file manager, and the window it drags to.
struct Files {
    x: RustConnection,
    me: u32,
    to: u32,
    asked: Vec<SelectionRequestEvent>,
    welcomed: usize,
    finished: usize,
}

impl Files {
    fn new(display: &str, to: u32) -> Self {
        let (x, screen) = x11rb::connect(Some(display)).unwrap();
        let (me, root) = (x.generate_id().unwrap(), x.setup().roots[screen].root);
        x.create_window(0, me, root, 0, 0, 9, 9, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).unwrap();
        let files = Self { x, me, to, asked: Vec::new(), welcomed: 0, finished: 0 };
        files.x.set_selection_owner(me, files.atom("XdndSelection"), 0u32).unwrap();
        files
    }

    fn atom(&self, name: &str) -> u32 {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    fn tell(&self, what: &str, data: [u32; 4]) {
        let data = [self.me, data[0], data[1], data[2], data[3]];
        let message = ClientMessageEvent::new(32, self.to, self.atom(what), data);
        self.x.send_event(false, self.to, EventMask::NO_EVENT, message).unwrap();
        self.x.flush().unwrap();
    }

    fn enter(&self) {
        self.tell("XdndEnter", [5 << 24, self.atom("text/uri-list"), 0, 0]);
    }

    fn over(&self, time: u32) {
        self.tell("XdndPosition", [0, 0, time, self.atom("XdndActionCopy")]);
    }

    fn drop(&self, time: u32) {
        self.tell("XdndDrop", [0, time, 0, 0]);
        // GNOME says this as well.
        self.tell("XdndLeave", [0; 4]);
    }

    fn listen(&mut self) {
        while let Some(event) = self.x.poll_for_event().unwrap() {
            match event {
                Event::SelectionRequest(request) => self.asked.push(request),
                Event::ClientMessage(m) if m.type_ == self.atom("XdndFinished") => self.finished += 1,
                Event::ClientMessage(m) if m.type_ == self.atom("XdndStatus") => {
                    self.welcomed += (m.data.as_data32()[1] & 1) as usize;
                }
                _ => {}
            }
        }
    }

    /// Says at last which file it is, to every question so far.
    fn answer(&mut self, file: &str) {
        self.name(&format!("file://{file}\r\n"));
    }

    fn name(&mut self, names: &str) {
        for ask in std::mem::take(&mut self.asked) {
            self.x
                .change_property8(PropMode::REPLACE, ask.requestor, ask.property, ask.target, names.as_bytes())
                .unwrap();
            self.reply(&ask, ask.property);
        }
    }

    /// Cannot say it.
    fn refuse(&mut self) {
        for ask in std::mem::take(&mut self.asked) {
            self.reply(&ask, x11rb::NONE);
        }
    }

    fn reply(&self, ask: &SelectionRequestEvent, property: u32) {
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: ask.time,
            requestor: ask.requestor,
            selection: ask.selection,
            target: ask.target,
            property,
        };
        self.x.send_event(false, ask.requestor, EventMask::NO_EVENT, answer).unwrap();
        self.x.flush().unwrap();
    }
}

#[test]
fn files_that_are_dropped_before_their_names_come_are_not_lost_or_mixed_up() {
    let Some((_server, name)) = display() else {
        eprintln!("not tested: there is no Xvfb here");
        return;
    };
    // SAFETY: this is the only test in this program, and nothing else runs yet.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("DISPLAY", &name);
        std::env::remove_var("XAUTHORITY");
    }
    let mut events = EventLoop::builder().with_x11().with_any_thread(true).build().unwrap();
    let mut app = App::default();
    let _ = events.pump_app_events(Some(Duration::ZERO), &mut app);
    let RawWindowHandle::Xlib(window) = app.window.as_ref().unwrap().window_handle().unwrap().as_raw() else {
        panic!("not an X11 window");
    };
    let mut from = Files::new(&name, window.window as u32);
    let mut settle = |app: &mut App, from: &mut Files| {
        let end = Instant::now() + Duration::from_millis(150);
        while Instant::now() < end {
            let _ = events.pump_app_events(Some(Duration::from_millis(5)), app);
            from.listen();
        }
    };
    let folder = std::env::temp_dir().canonicalize().unwrap();
    let file = |name: &str| {
        let path = folder.join(format!("booty-drop-{}-{name}", std::process::id()));
        std::fs::write(&path, "game").unwrap();
        path
    };
    let (a, b) = (file("a.bin"), file("b.bin"));

    // The drop comes first, the name after it.
    from.enter();
    (1..=4).for_each(|time| from.over(time));
    from.drop(5);
    settle(&mut app, &mut from);
    assert_eq!(from.asked.len(), 1, "asked once, however often the mouse moved");
    assert_eq!((app.dropped.len(), from.finished), (0, 0), "the file manager must keep the name until it is read");
    from.answer(a.to_str().unwrap());
    settle(&mut app, &mut from);
    assert_eq!(app.dropped, std::slice::from_ref(&a));
    assert!(app.hovered.is_empty(), "nothing is over the window any more");
    assert_eq!(from.finished, 1);

    // A drag that only passed over the window, and whose name came when it was gone.
    from.enter();
    from.over(11);
    from.tell("XdndLeave", [0; 4]);
    settle(&mut app, &mut from);
    let mut late = std::mem::take(&mut from.asked);
    // The next one is not taken for it, also if the old name comes in the middle.
    from.enter();
    from.over(21);
    settle(&mut app, &mut from);
    let new = std::mem::replace(&mut from.asked, std::mem::take(&mut late));
    from.answer(a.to_str().unwrap());
    settle(&mut app, &mut from);
    assert!(app.hovered.is_empty());
    from.asked = new;
    from.welcomed = 0;
    from.answer(b.to_str().unwrap());
    settle(&mut app, &mut from);
    assert_eq!((from.asked.len(), from.welcomed), (1, 0), "asked again when the names are here");
    from.answer(b.to_str().unwrap());
    settle(&mut app, &mut from);
    assert_eq!((from.asked.len(), from.welcomed), (0, 1), "GNOME can have been told otherwise in the meantime");
    assert_eq!(app.hovered, std::slice::from_ref(&b));
    from.drop(22);
    settle(&mut app, &mut from);
    assert_eq!(app.dropped, [a.clone(), b.clone()]);
    assert_eq!(from.finished, 2);

    // One that cannot be named is asked for once more, and does not stand in the way of the next.
    from.enter();
    from.over(31);
    settle(&mut app, &mut from);
    from.refuse();
    settle(&mut app, &mut from);
    from.drop(32);
    settle(&mut app, &mut from);
    assert_eq!(from.asked.len(), 1);
    from.refuse();
    settle(&mut app, &mut from);
    assert_eq!((app.dropped.len(), from.finished), (2, 3));
    from.enter();
    from.over(41);
    settle(&mut app, &mut from);
    from.answer(a.to_str().unwrap());
    settle(&mut app, &mut from);
    from.drop(42);
    settle(&mut app, &mut from);
    assert_eq!(app.dropped, [a.clone(), b.clone(), a.clone()]);

    // What is not on this computer is handed over by its address, and the file next to it is not lost.
    from.enter();
    from.over(51);
    settle(&mut app, &mut from);
    from.name(&format!("smb://nas/games/a%20b.bin\r\nfile://nas/c.bin\r\nfile://{}\r\n", b.display()));
    settle(&mut app, &mut from);
    from.drop(52);
    settle(&mut app, &mut from);
    assert_eq!(app.dropped[3..], [PathBuf::from("smb://nas/games/a b.bin"), "file://nas/c.bin".into(), b.clone()]);

    // Not about drops, but there is a window here to ask: a new size must not start with an empty picture.
    let kept = from.x.get_window_attributes(from.to).unwrap().reply().unwrap().bit_gravity;
    assert_eq!(kept, Gravity::NORTH_WEST);

    [a, b].iter().for_each(|file| std::fs::remove_file(file).unwrap());
}
