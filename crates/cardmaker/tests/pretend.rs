//! What the window may rely on, tried with pretend drives.

use booty_cardmaker::{pretend::Pretend, *};
use std::{sync::mpsc, time::Duration};

fn image() -> Download {
    Download { from: Source::File("booty.img.xz".into()), sha256: Sha256([0; 32]) }
}

/// Everything a job says, to its end.
fn events(start: impl FnOnce(Box<dyn FnMut(Event) + Send>) -> Job) -> (Vec<Stage>, Result<Card, Problem>) {
    let (send, heard) = mpsc::channel();
    let _job = start(Box::new(move |event| send.send(event).unwrap()));
    let mut stages = Vec::new();
    for event in heard {
        match event {
            Event::Progress(now) if stages.last() != Some(&now.stage) => stages.push(now.stage),
            Event::Progress(_) => {}
            Event::Finished(end) => return (stages, end),
        }
    }
    panic!("a job ended without saying so");
}

fn pretend(name: &str) -> Pretend {
    Pretend::new(std::env::temp_dir().join(format!("booty-pretend-{name}-{}", std::process::id())), Duration::ZERO)
}

#[test]
fn a_new_sd_card_is_made_filled_updated_and_ejected() {
    let pretend = pretend("made");
    let maker = pretend.maker();
    pretend.insert("Generic SD Reader", 32);
    let drive = maker.drives().unwrap().remove(0);
    assert!(!drive.is_booty());
    assert_eq!(maker.card(&drive), Err(Problem::NotBooty));

    let (stages, end) = events(|on_event| maker.make(&drive, image(), on_event));
    use Stage::*;
    assert_eq!(stages, [CheckingFile, Asking, Writing, CheckingCard, Opening]);
    let card = end.unwrap();
    std::fs::write(card.games().join("a game.bin"), "game").unwrap();
    assert!(maker.drives().unwrap()[0].is_booty());

    let (stages, end) = events(|on_event| maker.update(&card, image(), on_event));
    assert_eq!((stages.as_slice(), end), ([CheckingFile, Writing, CheckingCard].as_slice(), Ok(card.clone())));
    assert!(card.games().join("a game.bin").exists());
    assert_eq!(card.version(), None);
    pretend.set_version(card.drive(), "0.1.0");
    assert_eq!(card.version(), Some("0.1.0".into()));
    maker.eject(card.drive()).unwrap();
    assert_eq!(maker.eject(card.drive()), Err(Problem::CardGone));
    std::fs::remove_dir_all(card.games_drive().parent().unwrap().parent().unwrap()).unwrap();
}

#[test]
fn problems_arrive_where_they_are_put() {
    let pretend = pretend("problems");
    let maker = pretend.maker();
    pretend.insert("Old", 1);
    pretend.insert("New", 32);
    let drives = maker.drives().unwrap();
    let (_, end) = events(|on_event| maker.make(&drives[0], image(), on_event));
    assert!(matches!(end, Err(Problem::TooSmall { .. })));

    pretend.fail(Stage::CheckingCard, 0.5, Problem::BadCard);
    let (stages, end) = events(|on_event| maker.make(&drives[1], image(), on_event));
    assert_eq!((stages.last(), end), (Some(&Stage::CheckingCard), Err(Problem::BadCard)));

    pretend.remove(&drives[1].id);
    let (_, end) = events(|on_event| maker.make(&drives[1], image(), on_event));
    assert_eq!(end, Err(Problem::CardGone));
}

#[test]
fn a_job_can_be_canceled_and_changes_are_seen() {
    let slow = Pretend::new(std::env::temp_dir(), Duration::from_secs(60));
    let maker = slow.maker();
    let (send, seen) = mpsc::channel();
    let _watch = maker.watch(move |drives| send.send(drives.unwrap().len()).unwrap());
    assert_eq!(seen.recv(), Ok(0));
    slow.insert("New", 32);
    assert_eq!(seen.recv_timeout(Duration::from_secs(5)), Ok(1));

    let drive = maker.drives().unwrap().remove(0);
    let (send, heard) = mpsc::channel();
    maker.make(&drive, image(), move |event| send.send(event).unwrap()).cancel();
    assert_eq!(heard.iter().last(), Some(Event::Finished(Err(Problem::Canceled))));
}

#[test]
fn a_checksum_is_read_as_sha256sum_writes_it() {
    let text = "91ae144dfb20707a36ec981c26ed2c2c94adfed3aa950750708c126d9d723880";
    let sum: Sha256 = format!("{text}  booty-0.0.1.img.xz\n").parse().unwrap();
    assert_eq!(sum.to_string(), text);
    for bad in ["", "91ae", &"g".repeat(64), &"é".repeat(32)] {
        assert_eq!(bad.parse::<Sha256>(), Err(Problem::FileDamaged));
    }
}
