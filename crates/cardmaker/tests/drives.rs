//! The real thing on drives that are files, on all three systems: written, checked, updated, ejected, refused, pulled
//! out. Runs only where `BOOTY_TEST_HOOK` names one of the programs in `tests/drives/`, which make and pull those
//! drives. Never on a computer that matters.

use booty_cardmaker::*;
use sha2::{Digest, Sha256 as Hash};
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

mod image;

use image::noise;

const MIB: usize = 1 << 20;

/// Asks the hook to do something. `None` if this system cannot.
fn hook(arguments: &[&str]) -> Option<String> {
    let program = env::var("BOOTY_TEST_HOOK").expect("BOOTY_TEST_HOOK");
    let words: Vec<_> = program.split(' ').chain(arguments.iter().copied()).collect();
    let done = Command::new(words[0]).args(&words[1..]).output().expect("the hook");
    const CANNOT: i32 = 3;
    if done.status.code() == Some(CANNOT) {
        return None;
    }
    assert!(done.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&done.stderr));
    Some(String::from_utf8(done.stdout).unwrap().trim().to_string())
}

struct Rig {
    maker: CardMaker,
    folder: PathBuf,
}

impl Rig {
    /// Puts the drive in and waits until it is offered.
    fn attach(&self, name: &str) -> Drive {
        self.try_attach(name).unwrap()
    }

    /// `None` if this system has no such drive to test with.
    fn try_attach(&self, name: &str) -> Option<Drive> {
        let path = PathBuf::from(hook(&["attach", name])?);
        Some(self.wait(&format!("{name} as {}", path.display()), |d| d.id.path == path))
    }

    fn detach(&self, name: &str) {
        hook(&["detach", name]).unwrap();
    }

    fn wait(&self, what: &str, right: impl Fn(&Drive) -> bool) -> Drive {
        let start = Instant::now();
        loop {
            let drives = self.maker.drives().unwrap();
            if let Some(found) = drives.iter().find(|d| right(d)) {
                return found.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(30), "waited for {what}, there is {drives:#?}");
            thread::sleep(Duration::from_millis(300));
        }
    }

    fn make(
        &self,
        drive: &Drive,
        image: &Download,
        at: impl FnMut(&Progress, &Job) + Send + 'static,
    ) -> Result<Card, Problem> {
        run(|on_event| self.maker.make(drive, image.clone(), on_event), at)
    }

    /// Takes the drive out and puts it in again, and has the system's own checker look at BOOTY GAMES.
    fn check_and_open(&self, name: &str) -> Card {
        self.detach(name);
        let path = self.attach(name).id.path;
        let drive = self.wait("it with its sections", |d| d.id.path == path && d.is_booty());
        println!("{}", hook(&["check", path.to_str().unwrap()]).unwrap());
        self.maker.card(&drive).unwrap()
    }

    fn image(&self, signature: u32, games: usize) -> Download {
        let disk = image::image(signature, games);
        let path = self.folder.join(format!("{signature:x}-{games}.img.xz"));
        let options = lzma_rust2::XzOptions::with_preset(0);
        let mut xz = lzma_rust2::XzWriter::new(File::create(&path).unwrap(), options).unwrap();
        // It cannot take 2 GB at once.
        for piece in disk.chunks(MIB) {
            xz.write_all(piece).unwrap();
        }
        xz.finish().unwrap();
        download(path)
    }
}

fn download(path: PathBuf) -> Download {
    let sha256 = Sha256(Hash::digest(fs::read(&path).unwrap()).into());
    Download { from: Source::File(path), sha256 }
}

/// Names as games have them, and as people type them.
const NAMES: [&str; 3] = [
    "eight888.bin",
    "Pokémon Übung ñ ÿ - Größe 100%.bin",
    "A very long name, as some games have it, with everything in it that somebody thought was worth knowing (World, Rev A, \
     2001-12-23) [NAOMI GD-ROM, GDS-0001].bin",
];

/// The games drive is as big as the SD card, but for what is before it and its own file table.
fn assert_full(card: &Card) {
    let folder = card.games_drive().to_str().unwrap().to_string();
    let (size, drive) = (hook(&["size", &folder]).unwrap().parse::<u64>().unwrap(), card.drive().size);
    println!("{folder} is {size} of {drive} bytes");
    assert!(size < drive && size + ((image::GAMES + 30) * MIB) as u64 > drive);
}

/// Waits for the end, and calls `at` with each step while the work itself waits.
fn run(
    start: impl FnOnce(Box<dyn FnMut(Event) + Send>) -> Job,
    mut at: impl FnMut(&Progress, &Job) + Send + 'static,
) -> Result<Card, Problem> {
    let (give_job, job) = mpsc::channel::<Job>();
    let (send, end) = mpsc::channel();
    let mut job_here = None;
    let started = start(Box::new(move |event| match event {
        Event::Progress(now) => at(&now, job_here.get_or_insert_with(|| job.recv().unwrap())),
        Event::Finished(end) => send.send(end).unwrap(),
    }));
    give_job.send(started).unwrap();
    end.recv_timeout(Duration::from_secs(600)).expect("the end of the job")
}

/// Does `act` once, when the work is a third through writing or at the start of another stage. Reading back can be over
/// before a third of it is ever told.
fn once(stage: Stage, act: impl FnOnce(&Job) + Send + 'static) -> impl FnMut(&Progress, &Job) + Send + 'static {
    let mut act = Some(act);
    move |now, job| {
        let there = now.stage == stage && (stage != Stage::Writing || now.share() > 0.33);
        if let Some(act) = act.take_if(|_| there) {
            act(job);
        }
    }
}

fn say(what: &str) {
    println!("--- {what}");
}

#[test]
#[ignore = "needs BOOTY_TEST_HOOK and a computer that does not matter"]
fn sd_cards_on_this_system() {
    // As in the finished app, the helper is beside the program that starts it.
    #[cfg(windows)]
    fs::copy(env!("CARGO_BIN_EXE_booty-sd-writer"), env::current_exe().unwrap().with_file_name("booty-sd-writer.exe"))
        .unwrap();

    let folder = env::temp_dir().join("booty-drives-test");
    fs::create_dir_all(&folder).unwrap();
    let rig = Rig { maker: CardMaker::new(folder.join("downloads")), folder };
    let (image, other_image) = (rig.image(image::BOOTY, image::GAMES), rig.image(0xb007_0002, image::GAMES));

    say("the computer's own drives are not offered, and refused when forced");
    let own = hook(&["own"]).unwrap();
    assert!(!own.is_empty());
    for path in own.lines().map(|line| PathBuf::from(line.trim())) {
        assert!(rig.maker.drives().unwrap().iter().all(|d| d.id.path != path), "{path:?} is offered");
        let id = DriveId { path, size: 1 << 40, model: String::new(), serial: String::new(), insertion: 0 };
        let forced = Drive { id, name: String::new(), volumes: Vec::new() };
        let end = rig.make(&forced, &image, |_, _| {});
        println!("{:?}: {end:?}", forced.id.path);
        assert!(matches!(end, Err(Problem::Refused(_))));
    }

    say("a watch sees an SD card come and go");
    let (send, seen) = mpsc::channel();
    let watch = rig.maker.watch(move |drives| send.send(drives.unwrap().len()).unwrap_or(()));
    let before = seen.recv_timeout(Duration::from_secs(20)).unwrap();
    let wait_for = |count| while seen.recv_timeout(Duration::from_secs(20)).expect("a change") != count {};
    let small = rig.attach("small");
    wait_for(before + 1);

    say("too small");
    let end = rig.make(&small, &image, |_, _| {});
    assert!(matches!(end, Err(Problem::TooSmall { .. })), "{end:?}");
    rig.detach("small");
    wait_for(before);
    drop(watch);

    say("locked");
    let locked = rig.attach("locked");
    assert_eq!(rig.make(&locked, &image, |_, _| {}), Err(Problem::Locked));
    rig.detach("locked");

    if let Some(slot) = rig.try_attach("slot") {
        say("in a slot for SD cards instead of a USB reader");
        // A short image: QEMU reads it back at 3 MB a second.
        let card = rig.make(&slot, &rig.image(image::BOOTY, 140), |_, _| {}).unwrap();
        println!("{card:?}");
        rig.maker.eject(card.drive()).unwrap();
    }

    say("a large one is full size at once, and a file far beyond the image's own end is kept");
    let large = rig.attach("large");
    let start = Instant::now();
    let card = rig.make(&large, &image, |_, _| {}).unwrap();
    println!("in {:.1?}: {card:?}", start.elapsed());
    assert_full(&card);
    // Takes the place up to there. Most systems write nothing for it.
    let filler = File::create(card.games().join("filler.bin")).unwrap();
    filler.set_len(((image::FIRST_END + 1000) * MIB) as u64).unwrap();
    drop(filler);
    for name in NAMES {
        fs::write(card.games().join(name), noise(20 * MIB)).unwrap();
    }
    fs::remove_file(card.games().join("filler.bin")).unwrap();
    rig.maker.eject(card.drive()).unwrap();
    let card = rig.check_and_open("large");
    for name in NAMES {
        assert!(fs::read(card.games().join(name)).unwrap() == noise(20 * MIB), "{name}");
    }
    let there = fs::read_dir(card.games()).unwrap().count();
    assert_eq!(there, NAMES.len());
    rig.maker.eject(card.drive()).unwrap();
    rig.detach("large");

    say("made, and open for games at once");
    let big = rig.attach("big");
    let (send, heard) = mpsc::channel();
    let start = Instant::now();
    let card = rig.make(&big, &image, move |now, _| send.send((now.stage, start.elapsed())).unwrap()).unwrap();
    println!("in {:.1?}: {card:?}", start.elapsed());
    let mut steps: Vec<_> = heard.iter().collect();
    steps.dedup_by_key(|step| step.0);
    println!("each stage began at {steps:.1?}");
    let stages: Vec<_> = steps.iter().map(|step| step.0).collect();
    use Stage::*;
    assert_eq!(stages, [CheckingFile, Asking, Writing, CheckingCard, Opening]);
    assert_eq!(card.version(), Some("0.1.0".into()));
    assert_full(&card);
    let game = card.games().join("a game.bin");
    fs::write(&game, noise(3 * MIB)).unwrap();
    let made = rig.wait("a Booty SD card", |d| d.id == *card.drive() && d.is_booty());
    if let Some(start) = made.volumes.iter().find(|v| v.name == "PI-SYSTEM").and_then(|v| v.mounted.clone()) {
        println!("PI-SYSTEM is open at {}", start.display());
        assert!(fs::read(start.join("kernel8.img")).unwrap() == noise(30 * MIB));
    }

    say("a damaged file never touches the SD card");
    let wrong = Download { sha256: Sha256([7; 32]), ..image.clone() };
    assert_eq!(rig.make(&made, &wrong, |_, _| {}), Err(Problem::FileDamaged));
    assert!(game.exists());

    say("an update keeps the games");
    let file = rig.folder.join("Booty-0.2.0.booty");
    fs::write(&file, noise(5 * MIB)).unwrap();
    let card = run(|on_event| rig.maker.update(&card, download(file.clone()), on_event), |_, _| {}).unwrap();
    assert_eq!(card.version(), Some("0.2.0".into()));
    assert!(fs::read(card.games_drive().join("Booty-0.2.0.booty")).unwrap() == noise(5 * MIB));
    assert!(fs::read(&game).unwrap() == noise(3 * MIB));

    let untouched = || rig.maker.card(&made).unwrap().games().join("a game.bin").exists();
    say("in use by another program");
    let mut held = File::open(&game).unwrap();
    assert_eq!(rig.make(&made, &image, |_, _| {}), Err(Problem::InUse));
    assert_eq!(rig.maker.eject(card.drive()), Err(Problem::InUse));
    held.read_exact(&mut [0; 9]).unwrap();
    drop(held);
    assert!(untouched());

    if hook(&["deny"]).is_some() {
        say("permission is not given");
        let end = rig.make(&made, &image, |_, _| {});
        hook(&["allow"]);
        assert_eq!(end, Err(Problem::NotAllowed));
        assert!(untouched());
    }

    say("canceled while writing: empty, not half");
    let end = rig.make(&made, &image, once(Writing, Job::cancel));
    assert_eq!(end, Err(Problem::Canceled));
    let mut next = rig.wait("an empty SD card", |d| d.id.path == big.id.path && d.volumes.is_empty());

    for stage in [Writing, CheckingCard, Opening] {
        say(&format!("pulled out while {stage:?}, then made again"));
        let start = Instant::now();
        let end = rig.make(&next, &image, once(stage, |_| drop(hook(&["detach", "big"]))));
        assert_eq!(end, Err(Problem::CardGone));
        println!("pulled out after {:.1?}", start.elapsed());
        let again = rig.attach("big");
        // Finished or empty, never half. The end of checking can come before the pull does, but not the end of writing.
        println!("it is {}", if again.is_booty() { "finished" } else { "empty" });
        if again.is_booty() {
            assert_ne!(stage, Writing);
            let card = rig.maker.card(&again).unwrap();
            assert!(card.games().is_dir() && card.version() == Some("0.1.0".into()));
        }
        let card = rig.make(&again, &image, |_, _| {}).unwrap();
        next = rig.wait("the new one", |d| d.id == *card.drive());
    }

    say("another SD card in its place");
    let picked = next;
    rig.detach("big");
    let other = rig.attach("other");
    let card = rig.make(&other, &other_image, |_, _| {}).unwrap();
    fs::write(card.games().join("mine.bin"), "mine").unwrap();
    println!("picked {:?}\nthere is {:?}", picked.id, card.drive());
    let refused = |end: Result<Card, Problem>| {
        println!("{end:?}");
        assert!(matches!(end, Err(Problem::CardChanged | Problem::CardGone)));
    };
    refused(rig.make(&picked, &image, |_, _| {}));
    refused(rig.maker.card(&picked));
    rig.maker.eject(card.drive()).unwrap();
    rig.detach("other");

    say("swapped just before the first byte");
    let picked = rig.attach("big");
    let swap = |_: &Job| {
        hook(&["detach", "big"]).unwrap();
        println!("now there is {}", hook(&["attach", "other"]).unwrap());
    };
    let size = picked.id.size;
    refused(rig.make(&picked, &image, once(Asking, swap)));
    let other = rig.wait("the other one", |d| d.is_booty() && d.id.size == size);
    let card = rig.maker.card(&other).unwrap();
    assert_eq!(fs::read_to_string(card.games().join("mine.bin")).unwrap(), "mine");

    say("ejected");
    rig.maker.eject(card.drive()).unwrap();
    let card = rig.check_and_open("other");
    rig.maker.eject(card.drive()).unwrap();
    println!("still listed: {}", rig.maker.drives().unwrap().iter().any(|d| d.id == *card.drive()));
    println!("still open: {}", card.games().exists());
    rig.detach("other");

    if let Some(real) = env::var_os("BOOTY_TEST_IMAGE").map(PathBuf::from).filter(|real| real.exists()) {
        say("the real image");
        let start = Instant::now();
        let card = rig.make(&rig.attach("large"), &download(real), |_, _| {}).unwrap();
        println!("in {:.1?}", start.elapsed());
        assert_full(&card);
        fs::write(card.games().join("a game.bin"), noise(3 * MIB)).unwrap();
        rig.maker.eject(card.drive()).unwrap();
        rig.maker.eject(rig.check_and_open("large").drive()).unwrap();
        rig.detach("large");
    }
}
