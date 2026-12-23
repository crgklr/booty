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

    fn image(&self, signature: u32, far: bool) -> Download {
        let disk = image::image(signature, far);
        let path = self.folder.join(format!("{signature:x}-{far}.img.xz"));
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

/// The games drive is as big as the SD card, but for what is before it and its own file table.
fn assert_full(card: &Card, before_mib: usize) {
    let folder = card.games_drive().to_str().unwrap().to_string();
    let (size, drive) = (hook(&["size", &folder]).unwrap().parse::<u64>().unwrap(), card.drive().size);
    println!("{folder} is {size} of {drive} bytes");
    assert!(size < drive && size + ((before_mib + 150) * MIB) as u64 > drive);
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
    let (image, other_image) = (rig.image(image::BOOTY, false), rig.image(0xb007_0002, false));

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
        let card = rig.make(&slot, &image, |_, _| {}).unwrap();
        println!("{card:?}");
        rig.maker.eject(card.drive()).unwrap();
    }

    say("a large one is full size at once, and a file far beyond the image's own end is kept");
    let large = rig.attach("large");
    let (start, mut stage) = (Instant::now(), None);
    let made = rig.make(&large, &rig.image(image::BOOTY, true), move |now, _| {
        if stage.replace(now.stage) != Some(now.stage) {
            println!("{:?} after {:.1?}", now.stage, start.elapsed());
        }
    });
    println!("{made:?} after {:.1?}, there is {:#?}", start.elapsed(), rig.maker.drives());
    let card = made.unwrap();
    assert_full(&card, image::GAMES);
    fs::write(card.games().join("far.bin"), noise(40 * MIB)).unwrap();
    rig.maker.eject(card.drive()).unwrap();
    rig.detach("large");
    let large = rig.attach("large");
    let large = rig.wait("it with its sections", |d| d.id.path == large.id.path && d.is_booty());
    let card = rig.maker.card(&large).unwrap();
    assert!(fs::read(card.games().join("far.bin")).unwrap() == noise(40 * MIB));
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
    assert_full(&card, image::GAMES);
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
    println!("still listed: {}", rig.maker.drives().unwrap().iter().any(|d| d.id == *card.drive()));
    println!("still open: {}", card.games().exists());
    rig.detach("other");

    if let Some(real) = env::var_os("BOOTY_TEST_IMAGE").map(PathBuf::from).filter(|real| real.exists()) {
        say("the real image");
        let start = Instant::now();
        let card = rig.make(&rig.attach("large"), &download(real), |_, _| {}).unwrap();
        println!("in {:.1?}", start.elapsed());
        assert_full(&card, 1284);
        fs::write(card.games().join("a game.bin"), noise(3 * MIB)).unwrap();
        rig.maker.eject(card.drive()).unwrap();
        rig.detach("large");
    }
}

/// For finding out which images and sizes macOS does not open.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs BOOTY_TEST_HOOK and a computer that does not matter"]
fn look() {
    let folder = env::temp_dir().join("booty-look");
    fs::create_dir_all(&folder).unwrap();
    let rig = Rig { maker: CardMaker::new(folder.join("downloads")), folder };
    let mut images = vec![("near", rig.image(image::BOOTY, false)), ("far", rig.image(image::BOOTY, true))];
    if let Some(shared) = env::var_os("BOOTY_SHARED") {
        // As the real one is laid out, with BOOTY GAMES as card/image/make-shared.sh makes it.
        const START: usize = 1284;
        let mut whole = image::image(image::BOOTY, false);
        whole.truncate(image::GAMES * MIB);
        whole.resize(START * MIB, 0);
        whole.extend(fs::read(shared).unwrap());
        whole[470..474].copy_from_slice(&((START * MIB / 512) as u32).to_le_bytes());
        whole[474..478].copy_from_slice(&(((image::FIRST_END - START) * MIB / 512) as u32).to_le_bytes());
        let path = rig.folder.join("real.img.xz");
        let options = lzma_rust2::XzOptions::with_preset(0);
        let mut xz = lzma_rust2::XzWriter::new(File::create(&path).unwrap(), options).unwrap();
        whole.chunks(MIB).for_each(|piece| xz.write_all(piece).unwrap());
        xz.finish().unwrap();
        images.push(("real", download(path)));
    }
    for (name, image) in &images {
        for size in ["big", "large"] {
            say(&format!("LOOK {name} {size}"));
            let _ = fs::remove_file(PathBuf::from(env::var_os("BOOTY_DISKS").unwrap()).join(format!("{size}.img")));
            let drive = rig.attach(size);
            let start = Instant::now();
            let mut stage = None;
            let made = rig.make(&drive, image, move |now, _| {
                if stage.replace(now.stage) != Some(now.stage) {
                    println!("LOOK {:?} after {:.1?}", now.stage, start.elapsed());
                }
            });
            println!("LOOK {:?} after {:.1?}", made.as_ref().map(|c| c.games_drive().to_owned()), start.elapsed());
            if made.is_err() {
                let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/drives/mac-look.sh");
                let seconds = (start.elapsed().as_secs() + 5).to_string();
                let seen = Command::new(script).arg(&drive.id.path).arg(seconds).output().unwrap();
                println!("{}", String::from_utf8_lossy(&seen.stdout));
            }
            rig.detach(size);
        }
    }
}
