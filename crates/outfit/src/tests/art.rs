use super::{
    DEVELOPER, DEVELOPER_PASSWORD, Desk,
    made_up::{clip, game, jpeg, png, sha1},
    names,
    server::{Reply, Server, game_facts, user},
};
use crate::{
    AddStep, ArtFile, ArtProblem, ArtReport, ArtStep, ArtWanted, Cancel, Card, CardProblem, Limit, Login, LoginProblem,
    Outfit, Site, Stopped,
    screenscraper::{Developer, ScreenScraper},
};
use std::{
    fs,
    sync::Mutex,
    time::{Duration, Instant},
};

const NAME: &str = "somebody";
const WORD: &str = "their-secret&word";

fn login() -> Login {
    Login::new(NAME, WORD)
}

/// Alpha is on the SD card and Beta is not. Alpha has a cover and a screenshot at IGDB, and a logo and a clip at ScreenScraper.
struct Shop {
    desk: Desk,
    server: Server,
    logo: Vec<u8>,
    clip: Vec<u8>,
}

const ALL: [&str; 5] =
    ["igdb/cover.jpg", "igdb/shot.jpg", "posters/still.jpg", "screenscraper/11.mp4", "screenscraper/11_logo.png"];

impl Shop {
    fn new() -> Self {
        let (desk, server) = (Desk::new(), Server::new());
        let (cover, shot, logo, clip) = (jpeg(60, 80, 1), jpeg(64, 48, 2), png(400, 100, 1), clip(3, false));
        let cover_row = desk.has_art(1, "cover", "igdb/cover.jpg", ("igdb", "cover"), (60, 80), &cover);
        desk.has_art(1, "screenshot", "igdb/shot.jpg", ("igdb", "shot"), (64, 48), &shot);
        desk.has_art(1, "logo", "screenscraper/11_logo.png", ("screenscraper", "11/wheel(wor)"), (400, 100), &logo);
        let row = desk.has_art(1, "gameplay", "screenscraper/11.mp4", ("screenscraper", "11/video"), (64, 48), &clip);
        desk.has_clip(row, (500, 1900), "posters/still.jpg");
        desk.has_art(2, "logo", "screenscraper/22_logo.png", ("screenscraper", "22/wheel(wor)"), (400, 100), &logo);
        let db = rusqlite::Connection::open(desk.at("booty.db")).unwrap();
        db.execute("INSERT INTO crops VALUES(1,'cover',?,0,0,1,1,'rule')", [cover_row]).unwrap();
        db.execute("INSERT INTO crops VALUES(2,'cover',?,0,0,1,1,'rule')", [cover_row]).unwrap();
        server.on("t_cover_big_2x/cover.jpg", [Reply::File(cover)]);
        server.on("t_1080p/shot.jpg", [Reply::File(shot)]);
        server.on("11/wheel(wor)", [Reply::File(logo.clone())]);
        server.on("11/video", [Reply::File(clip.clone())]);
        fs::write(desk.at("sd/Games/alpha.bin"), game("ALPHA", 9000, 0)).unwrap();
        Self { desk, server, logo, clip }
    }

    fn card(&self) -> Card {
        self.desk.card_at(&self.desk.at("sd"), &self.server.address)
    }

    fn art(&self) -> Vec<String> {
        names(&self.desk.at("sd/Art"))
    }
}

fn fetch(card: &Card) -> ArtReport {
    card.fetch_art(Some(&login()), &Cancel::new(), &mut |_| {})
}

/// A game no site has: its pictures are Booty's own.
#[test]
fn bootys_own_art_comes_too_and_must_be_the_very_file() {
    let shop = Shop::new();
    let (own, other) = (png(300, 150, 4), png(300, 150, 5));
    shop.desk.has_art(1, "marquee", "ours/right.png", ("home made", "ours/right.png"), (300, 150), &own);
    shop.desk.has_art(1, "flyer", "ours/wrong.png", ("home made", "ours/wrong.png"), (300, 150), &own);
    shop.server.on("/art/ours/right.png", [Reply::File(own)]);
    shop.server.on("/art/ours/wrong.png", [Reply::File(other)]);
    let card = shop.card();
    card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    fetch(&card);
    let art = shop.art();
    assert!(art.contains(&"ours/right.png".to_owned()), "{art:?}");
    assert!(!art.iter().any(|name| name.contains("wrong")), "{art:?}");
}

#[test]
fn everything_for_the_games_there_and_nothing_else() {
    let shop = Shop::new();
    let card = shop.card();
    let before = card.scan(&Cancel::new(), &mut |_| {}).unwrap();
    assert_eq!((before.wanted.files, before.wanted.from_screenscraper), (5, 2));
    assert_eq!((before.games[0].art.have, before.games[0].art.of, before.games[0].art.video), (0, 5, Some(false)));
    assert_eq!(before.games[0].look.cover, None);
    let mut steps = Vec::new();
    let report = card.fetch_art(Some(&login()), &Cancel::new(), &mut |step| steps.push(step));
    assert_eq!((report.got, report.without, report.stopped, report.wanted), (5, vec![], vec![], ArtWanted::default()));
    assert_eq!(report.bytes, before.wanted.bytes);
    assert_eq!(report.account.unwrap().used_today, 102);
    assert_eq!(shop.art(), ALL);
    assert_eq!(fs::read(shop.desk.at("sd/Art/screenscraper/11.mp4")).unwrap(), shop.clip);
    assert_eq!(steps.iter().filter(|s| matches!(s, ArtStep::Got { file: ArtFile::Still, .. })).count(), 1);
    assert!(matches!(steps.last(), Some(ArtStep::GameDone { .. })));
    assert_eq!((shop.server.count("jeuid=22"), shop.server.count("media=")), (0, 2));
    let now = card.shelf();
    assert_eq!((now.games[0].art.have, now.games[0].art.video), (5, Some(true)));
    assert!(now.games[0].look.cover.is_some() && now.games[0].look.clip.as_ref().unwrap().poster.is_some());
    // A second time there is nothing to do, and nobody is asked.
    let asked = shop.server.asked().len();
    assert_eq!((fetch(&card).got, shop.server.asked().len()), (0, asked));
    // Another game that shares a picture needs only its own.
    fs::write(shop.desk.at("sd/Games/beta.bin"), game("BETA", 9000, 0)).unwrap();
    shop.server.on("22/wheel(wor)", [Reply::File(shop.logo.clone())]);
    assert_eq!(fetch(&card).got, 1);
    assert_eq!(shop.server.count("systemeid=227"), 1);
}

#[test]
fn a_broken_download_is_tried_again() {
    let shop = Shop::new();
    let wrong = png(400, 100, 9);
    shop.server
        .on("11/wheel(wor)", [Reply::CutOff(shop.logo.clone()), Reply::File(wrong), Reply::File(shop.logo.clone())]);
    shop.server.on("jeuInfos/11", [Reply::File(game_facts(&[("wheel", "wor", sha1(&shop.logo))]))]);
    shop.server.on("11/video", [Reply::Status(503, ""), Reply::Slow(shop.clip.clone())]);
    let report = fetch(&shop.card());
    assert_eq!((report.got, report.without, report.stopped), (5, vec![], vec![]));
    assert_eq!(
        report.bytes as usize,
        ["igdb/cover.jpg", "igdb/shot.jpg"]
            .iter()
            .map(|p| fs::read(shop.desk.at("sd/Art").join(p)).unwrap().len())
            .sum::<usize>()
            + shop.logo.len()
            + shop.clip.len()
    );
    assert_eq!(shop.art(), ALL);
}

#[test]
fn one_file_that_will_not_come_is_left_out() {
    let shop = Shop::new();
    shop.server.on("11/wheel(wor)", [Reply::File(b"NOMEDIA".to_vec())]);
    shop.server.on("11/video", [Reply::CutOff(shop.clip.clone())]);
    let card = shop.card();
    let report = fetch(&card);
    // Two come at once, so either may be given up first.
    assert_eq!(report.without.len(), 2);
    assert!([ArtProblem::Gone, ArtProblem::Damaged].iter().all(|why| report.without.contains(&("Alpha".into(), *why))));
    assert_eq!((report.got, report.stopped, report.wanted.files), (2, vec![], 0), "nothing more to try today");
    assert_eq!(shop.art(), ALL[..2]);
    let asked = shop.server.asked().len();
    fetch(&card);
    assert_eq!(shop.server.asked().len(), asked);
    // The app is started again another day, and the site has them.
    shop.server.on("11/wheel(wor)", [Reply::File(shop.logo.clone())]);
    shop.server.on("11/video", [Reply::File(shop.clip.clone())]);
    assert_eq!((fetch(&shop.card()).got, shop.art()), (3, ALL.map(String::from).to_vec()));
}

#[test]
fn a_picture_that_fails_is_fetched_later_in_the_same_session() {
    // A refusal is taken at its word until later. Everything else is tried three times at once.
    for (bad, times) in [(Reply::Status(503, ""), 5), (Reply::Status(403, ""), 3), (Reply::CutOff(jpeg(60, 80, 1)), 5)]
    {
        let shop = Shop::new();
        let mut replies = vec![bad; times];
        replies.push(Reply::File(jpeg(60, 80, 1)));
        shop.server.on("t_cover_big_2x/cover.jpg", replies);
        let report = fetch(&shop.card());
        assert_eq!((report.got, report.without, report.stopped), (5, vec![], vec![]));
        assert_eq!(shop.art(), ALL);
    }
}

#[test]
fn a_picture_that_never_comes_is_named_and_comes_with_the_next_opening() {
    let shop = Shop::new();
    shop.server.on("t_cover_big_2x/cover.jpg", [Reply::Status(503, "")]);
    let report = fetch(&shop.card());
    assert_eq!((report.got, report.stopped), (4, vec![]), "the others came, so the connection is there");
    assert_eq!(report.without, [("Alpha".to_owned(), ArtProblem::NoAnswer)]);
    assert_eq!(report.wanted.files, 1);
    shop.server.on("t_cover_big_2x/cover.jpg", [Reply::File(jpeg(60, 80, 1))]);
    assert_eq!((fetch(&shop.card()).got, shop.art()), (1, ALL.map(String::from).to_vec()));
}

#[test]
fn a_changed_file_is_taken_only_if_it_fits() {
    let try_with = |logo: Vec<u8>, new: Vec<u8>, shot: Vec<u8>| {
        let shop = Shop::new();
        shop.server.on("t_1080p/shot.jpg", [Reply::File(shot)]);
        shop.server.on("ssuserInfos", [Reply::File(user(1, 0, 100))]);
        let facts = game_facts(&[("wheel", "wor", sha1(&logo)), ("video", "", sha1(&new))]);
        shop.server.on("jeuInfos/11", [Reply::File(facts)]);
        shop.server.on("11/wheel(wor)", [Reply::File(logo)]);
        shop.server.on("11/video", [Reply::File(new)]);
        let report = fetch(&shop.card());
        assert_eq!(report.stopped, []);
        // The clip and the picture come from two sites at once, and either may be first.
        let mut why: Vec<_> = report.without.into_iter().map(|(_, why)| why).collect();
        why.sort_by_key(|why| *why == ArtProblem::Damaged);
        (report.got, why)
    };
    let shot = jpeg(64, 48, 5);
    assert_eq!(try_with(png(800, 200, 2), clip(8, false), shot.clone()), (5, vec![]));
    assert_eq!(try_with(png(300, 200, 2), clip(8, true), shot.clone()), (2, vec![ArtProblem::Changed; 2]));
    let cut = clip(8, false)[..3000].to_vec();
    assert_eq!(try_with(png(800, 200, 2), cut, jpeg(48, 64, 5)), (2, vec![ArtProblem::Changed, ArtProblem::Damaged]));
}

#[test]
fn each_refusal_stops_screenscraper_and_not_igdb() {
    let closed = "API totalement fermé";
    for (reply, why) in [
        (
            Reply::Status(430, "Votre quota de scrape est dépassé pour aujourd'hui !"),
            Stopped::DayUsedUp(Limit::Requests),
        ),
        (Reply::Status(431, "Faites du tri dans vos fichiers roms"), Stopped::DayUsedUp(Limit::Misses)),
        (Reply::Status(423, closed), LoginProblem::Closed.into()),
        (Reply::Status(401, "API fermé pour les non membres"), LoginProblem::Closed.into()),
        (Reply::Status(426, "Le logiciel de scrape utilisé a été blacklisté"), LoginProblem::TurnedAway.into()),
        (Reply::Status(500, ""), LoginProblem::NoConnection.into()),
    ] {
        let shop = Shop::new();
        shop.server.on("11/wheel(wor)", [reply.clone()]);
        shop.server.on("11/video", [reply]);
        let report = fetch(&shop.card());
        assert_eq!((report.got, &report.stopped[..]), (2, &[why][..]));
        assert_eq!((report.wanted.files, shop.art()), (3, ALL[..2].iter().map(|s| s.to_string()).collect()));
    }
}

#[test]
fn too_fast_is_a_pause_and_no_quota_is_no_request() {
    let shop = Shop::new();
    shop.server.on("11/wheel(wor)", [Reply::Status(429, "threads"), Reply::File(shop.logo.clone())]);
    let mut waits = 0;
    let report = shop
        .card()
        .fetch_art(Some(&login()), &Cancel::new(), &mut |s| waits += usize::from(matches!(s, ArtStep::Waiting { .. })));
    assert_eq!((report.got, waits), (5, 1));
    let shop = Shop::new();
    shop.server.on("ssuserInfos", [Reply::File(user(1, 100, 100))]);
    let report = fetch(&shop.card());
    assert_eq!((report.got, report.stopped), (2, vec![Stopped::DayUsedUp(Limit::Requests)]));
    assert_eq!(shop.server.count("jeuid="), 0);
}

#[test]
fn no_more_downloads_at_once_than_the_account_may_have() {
    for threads in [1, 2] {
        let shop = Shop::new();
        shop.server.on("ssuserInfos", [Reply::File(user(threads, 0, 1000))]);
        for n in 0..3 {
            let (id, file) = (30 + n as i64, png(400, 100, 20 + n));
            let (name, path) = (format!("{id}/wheel(wor)"), format!("screenscraper/{id}_logo.png"));
            shop.desk.has_game(id);
            shop.desk.has_art(id, "logo", &path, ("screenscraper", &name), (400, 100), &file);
            shop.server.on(&name, [Reply::Slow(file)]);
        }
        shop.server.on("11/wheel(wor)", [Reply::Slow(shop.logo.clone())]);
        shop.server.on("11/video", [Reply::Slow(shop.clip.clone())]);
        let report = fetch(&shop.card());
        assert_eq!((report.got, report.without, report.stopped), (8, vec![], vec![]));
        assert_eq!(shop.server.most_at_once(), threads as usize);
    }
}

#[test]
fn without_a_login_the_pictures_come() {
    let shop = Shop::new();
    let report = shop.card().fetch_art(None, &Cancel::new(), &mut |_| {});
    assert_eq!((report.got, report.stopped), (2, vec![Stopped::SignIn]));
    assert_eq!(shop.server.count("api2"), 0);
}

#[test]
fn cancelling_ends_a_stuck_download_at_once() {
    for page in ["11/video", "ssuserInfos"] {
        let shop = Shop::new();
        shop.server.on(page, [Reply::Stuck(shop.clip.clone())]);
        let cancel = Cancel::new();
        let start = Instant::now();
        let report = std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(700));
                cancel.cancel();
            });
            shop.card().fetch_art(Some(&login()), &cancel, &mut |_| {})
        });
        assert_eq!(report.stopped, [Stopped::Cancelled]);
        assert!(start.elapsed() < Duration::from_secs(4), "{page}: {:?}", start.elapsed());
        assert!(!shop.art().iter().any(|name| name.contains("part")));
        shop.server.on("ssuserInfos", [Reply::File(user(1, 0, 100))]);
        shop.server.on("11/video", [Reply::File(shop.clip.clone())]);
        fetch(&shop.card());
        assert_eq!(shop.art(), ALL);
    }
}

#[test]
fn an_sd_card_pulled_out_ends_it_and_the_rest_comes_later() {
    let shop = Shop::new();
    shop.desk.can_be_pulled_out();
    shop.server.on("11/video", [Reply::Slow(shop.clip.clone())]);
    let card = shop.card();
    let mut pulled = false;
    let report = card.fetch_art(Some(&login()), &Cancel::new(), &mut |step| {
        if matches!(step, ArtStep::Coming { done: 3, .. }) && !pulled {
            pulled = true;
            shop.desk.pull_out();
        }
    });
    assert_eq!(report.stopped, [Stopped::Card(CardProblem::Gone)]);
    shop.desk.put_in();
    let report = fetch(&card);
    assert_eq!((report.got, report.stopped, shop.art()), (2, vec![], ALL.map(String::from).to_vec()));
}

#[test]
fn art_comes_while_games_are_copied_and_leaves_them_their_room() {
    let shop = Shop::new();
    let card = shop.card();
    // A game on its way is not taken for a leftover, and its art comes before it is there.
    let new = shop.desk.drop("beta.bin", &game("BETA", 3_000_000, 0));
    let mut art = None;
    let report = card.add(&[new], &Cancel::new(), &mut |step| {
        if matches!(step, AddStep::Copying { written: 1.., .. }) && art.is_none() {
            art = Some(std::thread::scope(|scope| scope.spawn(|| fetch(&card)).join().unwrap()));
        }
    });
    assert_eq!((report.added.len(), report.stopped), (1, None));
    let art = art.unwrap();
    assert_eq!((art.got, art.stopped), (5, vec![]));
    assert_eq!((shop.art(), card.shelf().games.len()), (ALL.map(String::from).to_vec(), 2));
    // Nothing is taken from what a game still needs.
    let shop = Shop::new();
    let card = shop.card();
    card.reserve(u64::MAX);
    let report = fetch(&card);
    assert_eq!((report.got, report.stopped), (0, vec![Stopped::Cancelled]));
    card.reserve(0);
    assert_eq!(fetch(&card).got, 5);
}

#[test]
fn a_missing_still_is_made_without_a_download() {
    let shop = Shop::new();
    fetch(&shop.card());
    fs::remove_file(shop.desk.at("sd/Art/posters/still.jpg")).unwrap();
    let asked = shop.server.asked().len();
    let report = shop.card().fetch_art(None, &Cancel::new(), &mut |_| {});
    assert_eq!((report.got, report.stopped, shop.server.asked().len()), (1, vec![], asked));
    assert_eq!(shop.art(), ALL);
}

#[test]
fn signing_in_says_what_is_left_or_what_is_wrong() {
    let server = Server::new();
    let api = format!("{}api2/", server.address);
    let site = ScreenScraper::at(&api, Some(Developer { id: DEVELOPER.into(), password: DEVELOPER_PASSWORD.into() }));
    let account = site.sign_in(&login()).unwrap();
    assert_eq!((account.threads, account.left(), account.per_minute), (2, 19900, Some(3072)));
    assert!(
        server.asked()[0].contains("ssid=somebody") && server.asked()[0].contains("sspassword=their-secret%26word")
    );
    for (reply, problem) in [
        (Reply::Status(403, "Erreur de login : Vérifier les identifiants utilisateurs !"), LoginProblem::WrongLogin),
        (Reply::File("Erreur de login : Vérifier les identifiants utilisateurs !".into()), LoginProblem::WrongLogin),
        (Reply::Status(403, "Erreur de login : Vérifier vos identifiants développeur !"), LoginProblem::TurnedAway),
        (Reply::Status(423, ""), LoginProblem::Closed),
        (Reply::Status(502, ""), LoginProblem::NoConnection),
        (Reply::File(b"<html>".to_vec()), LoginProblem::Strange),
        (Reply::File(b"{}".to_vec()), LoginProblem::Strange),
    ] {
        server.on("ssuserInfos", [reply]);
        assert_eq!(site.sign_in(&login()), Err(problem));
    }
    let nowhere = ScreenScraper::at("http://127.0.0.1:1/", Some(Developer { id: "a".into(), password: "b".into() }));
    assert_eq!(nowhere.sign_in(&login()), Err(LoginProblem::NoConnection));
    let bare = ScreenScraper::at(&api, None);
    assert_eq!((bare.can_download(), bare.sign_in(&login())), (false, Err(LoginProblem::NotInThisBuild)));
}

/// Everything any part of the program logs, at the most talkative level there is.
struct Listener(Mutex<String>);
static HEARD: Listener = Listener(Mutex::new(String::new()));

impl log::Log for Listener {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        let mut heard = self.0.lock().unwrap();
        heard.push_str(&format!("{} {}\n", record.target(), record.args()));
    }

    fn flush(&self) {}
}

#[test]
fn no_login_is_ever_logged_or_shown() {
    log::set_logger(&HEARD).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let shop = Shop::new();
    shop.server.on("11/wheel(wor)", [Reply::Status(403, "Erreur de login")]);
    let card = shop.card();
    let mut shown = String::new();
    let report = card.fetch_art(Some(&login()), &Cancel::new(), &mut |step| shown.push_str(&format!("{step:?}")));
    shown.push_str(&format!(
        "{report:?} {:?} {:?}",
        login(),
        ScreenScraper::at("", Some(Developer { id: DEVELOPER.into(), password: DEVELOPER_PASSWORD.into() }))
    ));
    let heard = HEARD.0.lock().unwrap();
    assert!(heard.contains("ureq") && heard.contains("ScreenScraper answered 403"), "the listener hears");
    for secret in [DEVELOPER, DEVELOPER_PASSWORD, NAME, "their-secret"] {
        assert!(!heard.contains(secret) && !shown.contains(secret), "{secret}");
    }
}
