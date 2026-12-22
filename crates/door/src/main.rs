fn main() -> anyhow::Result<()> {
    env_logger::init();
    booty_door::began();
    booty_door::run()
}
