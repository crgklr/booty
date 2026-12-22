use booty_standins::{can, cannot, place, save};
use std::{
    fs,
    io::Write,
    net::{SocketAddr, TcpStream, UdpSocket},
    os::unix::net::UnixListener,
    path::Path,
    thread,
    time::Duration,
};

fn main() {
    let (socket, data, games) = (place("BOOTY_SOCKET"), place("BOOTY_DATA"), place("BOOTY_GAMES"));
    let _ = fs::remove_file(&socket);
    let listener = can("listen on the socket", UnixListener::bind(&socket));
    thread::spawn(move || {
        for client in listener.iter().flat_map(|l| l.incoming()) {
            can("answer the door", client.and_then(|mut c| c.write_all(b"{\"is\":\"standin\"}\n")));
        }
    });
    can("save cabinet.json", save(&data.join("cabinet.json"), "{}"));
    can("read the Games folder", fs::read_dir(&games));
    // Nothing waits for the network at start, and a Pi 3's port is on its USB bus: it may appear after this does.
    let mut wire = UdpSocket::bind("192.168.1.250:0");
    for _ in 0..60 {
        if wire.is_ok() {
            break;
        }
        thread::sleep(Duration::from_secs(1));
        wire = UdpSocket::bind("192.168.1.250:0");
    }
    can("use the cabinet network", wire);
    let router: SocketAddr = ([1, 1, 1, 1], 443).into();
    cannot("reach past the cabinet", TcpStream::connect_timeout(&router, Duration::from_secs(2)));
    cannot("write to the Games folder", fs::write(games.join("x"), "x"));
    cannot("write to the system", fs::write("/opt/booty/x", "x"));
    cannot("open the screen", fs::File::open("/dev/tty0"));
    cannot("set the screen's brightness", fs::File::open("/dev/i2c-1"));
    cannot("read the card directly", fs::File::open("/dev/mmcblk0"));
    cannot("read Booty's own records", fs::read_dir(Path::new("/data/system")));
    println!("stand-in cabinet service ready");
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}
