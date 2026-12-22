use booty_standins::{alive, can, cannot, devices, place, save};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    net::UdpSocket,
    os::unix::net::UnixStream,
    path::Path,
    process::Command,
    thread,
    time::Duration,
};

fn main() {
    let (socket, data) = (place("BOOTY_SOCKET"), place("BOOTY_DATA"));
    println!("up for {}", fs::read_to_string("/proc/uptime").unwrap_or_default().trim());
    if let Some(service) = can("reach the cabinet service", UnixStream::connect(&socket)) {
        let mut line = String::new();
        can("hear the cabinet service", BufReader::new(service).read_line(&mut line));
    }
    can("save owner.db", save(&data.join("owner.db"), "stand-in"));
    can("read how the card is", fs::read_to_string("/run/booty/card.json").inspect(|text| print!("{text}")));
    can("list games", fs::read_dir(place("BOOTY_GAMES")));
    can("list art", fs::read_dir(place("BOOTY_MEDIA")));
    for tty in ["/dev/tty0", "/dev/tty1"] {
        can(&format!("open {tty}"), File::options().read(true).write(true).open(tty));
    }
    devices("the screen", "/dev/dri", "card");
    devices("the graphics processor", "/dev/dri", "renderD");
    devices("touch and keys", "/dev/input", "event");
    devices("the video decoder", "/dev", "video");
    devices("the screen's brightness control", "/dev", "i2c-");
    can(
        "find the video decoder and MP4 reader",
        gstreamer("qtdemux").and(gstreamer("h264parse")).and(gstreamer("avdec_h264")),
    );

    cannot("use the network", UdpSocket::bind("192.168.1.250:0"));
    cannot("write to the shared section", fs::write("/games/Games/x", "x"));
    cannot("write to the system", fs::write("/opt/booty/x", "x"));
    cannot("replace the cabinet service's file", fs::remove_file(data.join("cabinet.json")));
    cannot("read the card directly", File::open("/dev/mmcblk0"));
    can("say that it is alive", alive());
    can("run the brightness program", run("ddcutil", &["--version"]));
    // There is no screen in the test, so this only shows what it says there.
    println!("ddcutil detect: {:?}", Command::new("ddcutil").arg("detect").output());
    cannot("ask systemd for anything but the power going off", run("systemctl", &["reboot"]));
    let mut settings: Vec<_> = std::env::vars().filter(|(name, _)| WATCHED.contains(&&**name)).collect();
    settings.sort();
    println!("test settings: {settings:?}");
    println!("stand-in door ready");
    loop {
        thread::sleep(Duration::from_secs(5));
        // Nor does the real one say anything while it cannot draw.
        if !Path::new("/run/booty/cannot-draw").exists() {
            let _ = alive();
        }
        // The test makes this file where the real door has its Shut Down button.
        if Path::new("/run/booty/press-shut-down").exists() {
            can("shut down", run("systemctl", &["poweroff"]));
        }
    }
}

/// Set by Test.txt on the card, and two that it must not be able to set.
const WATCHED: [&str; 5] = ["BOOTY_FPS", "BOOTY_DEV_SCREEN", "BOOTY_VIDEO", "LD_PRELOAD", "BOOTY_DATA"];

fn run(program: &str, arguments: &[&str]) -> Result<(), String> {
    let done = Command::new(program).args(arguments).output().map_err(|e| e.to_string())?;
    if done.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&done.stderr).trim().to_string()) }
}

fn gstreamer(element: &str) -> Result<(), String> {
    let found = Command::new("gst-inspect-1.0").arg("--exists").arg(element).status().map_err(|e| e.to_string())?;
    if found.success() { Ok(()) } else { Err(format!("{element} is missing")) }
}
