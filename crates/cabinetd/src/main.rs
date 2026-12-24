//! The program that runs on the Pi. See ARCHITECTURE.md for the places it uses.

use anyhow::Context;
use booty_cabinetd::{Config, Service, Timing, ping::Icmp, prepare::GameFiles};
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The network on the cabinet cable, unless `BOOTY_CABINET_NETWORK` names another.
const DEFAULT_NETWORK: &str = "192.168.1.0/24";

fn place(name: &str, default: &str) -> PathBuf {
    env::var_os(name).unwrap_or_else(|| default.into()).into()
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let network = env::var("BOOTY_CABINET_NETWORK").unwrap_or_else(|_| DEFAULT_NETWORK.into());
    // Test.txt on the SD card makes this start a test.
    let look_inside = Path::new("/run/booty-test.env").exists();
    let config = Config {
        socket: place("BOOTY_SOCKET", booty_proto::DEFAULT_SOCKET),
        data: place("BOOTY_DATA", "/data"),
        network: network.parse().context("BOOTY_CABINET_NETWORK")?,
        port: booty_netdimm::PORT,
        send_timeout: None,
        boot: fs::read_to_string("/proc/sys/kernel/random/boot_id").context("which start of the computer is this")?,
        timing: Timing::default(),
        prepare: Arc::new(GameFiles),
        ping: Arc::new(Icmp::new().context("this program may not ping. Give it CAP_NET_RAW.")?),
        look_inside,
    };
    log::info!("cabinet network {}, socket {}, test {look_inside}", config.network, config.socket.display());
    Service::start(config).context("could not start")?.wait();
    anyhow::bail!("the service ended")
}
