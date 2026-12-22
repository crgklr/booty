use booty_standins::{can, cannot, place, save};
use std::{
    fs,
    io::Write,
    net::{SocketAddr, TcpStream, UdpSocket},
    os::unix::net::UnixListener,
    path::Path,
    time::Duration,
};

fn main() {
    let (socket, data, games) = (place("BOOTY_SOCKET"), place("BOOTY_DATA"), place("BOOTY_GAMES"));
    let _ = fs::remove_file(&socket);
    let listener = can("listen on the socket", UnixListener::bind(&socket));
    can("save cabinet.json", save(&data.join("cabinet.json"), "{}"));
    can("read the Games folder", fs::read_dir(&games));
    can("use the cabinet network", UdpSocket::bind("10.77.0.1:0"));
    let router: SocketAddr = ([1, 1, 1, 1], 443).into();
    cannot("reach past the cabinet", TcpStream::connect_timeout(&router, Duration::from_secs(2)));
    cannot("write to the Games folder", fs::write(games.join("x"), "x"));
    cannot("write to the system", fs::write("/opt/booty/x", "x"));
    cannot("open the screen", fs::File::open("/dev/tty0"));
    cannot("read the card directly", fs::File::open("/dev/mmcblk0"));
    cannot("read Booty's own records", fs::read_dir(Path::new("/data/system")));
    println!("stand-in cabinet service ready");
    for client in listener.iter().flat_map(|l| l.incoming()) {
        can("answer the door", client.and_then(|mut c| c.write_all(b"{\"is\":\"standin\"}\n")));
    }
}
