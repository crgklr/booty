//! One game's page, its options, and sending it to the cabinet.

use super::*;
use crate::{
    Face, OptionRow, PageView, ReplaceView, RosterName,
    flip::Flip,
    ink::{self, CAP},
    slam::Rect,
};
use booty_library::{GameKey, Highlight, Need, Options};
use booty_proto::{FailedOption, Now, Problem, Request};

/// The room for words on the card, and where the last of them stand.
const ROOM: f32 = 432.0;
const BOTTOM: f32 = 568.0;

#[derive(Default)]
pub struct PageScreen {
    game: Option<GameKey>,
    /// Which side of the card is up: false the facts, true the options.
    card: Option<Flip<bool>>,
    /// The send that waits for an answer to "replace the game?".
    asked: Option<booty_proto::Game>,
}

/// What the file that will be sent can be given. No other option is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Unlock,
    FreePlay,
    AttractSound,
}

fn choices(page: &GamePage) -> Vec<Choice> {
    let takes = &page.takes;
    let all = [
        (takes.unlock, Choice::Unlock),
        (takes.free_play, Choice::FreePlay),
        (takes.mute_attract, Choice::AttractSound),
    ];
    all.into_iter().filter(|(taken, _)| *taken).map(|(_, choice)| choice).collect()
}

pub fn connect(door: &Door) {
    let view = door.global::<PageView>();
    view.on_back(|| with_app(App::back));
    view.on_like(|| with_app(App::like));
    view.on_turn(|| {
        with_app(|app| {
            if let Some(card) = &mut app.page.card {
                card.turn_to(!card.wanted(), 0.0);
                app.wake();
            }
        });
    });
    view.on_play(|| {
        with_app(|app| {
            if let Some(n) = app.page_game() {
                app.play(n, Rect::new(800.0, 600.0, 480.0, 200.0));
            }
        });
    });
    view.on_choose(|row, choice| with_app(|app| app.choose(row as usize, choice == 1)));
    let view = door.global::<ReplaceView>();
    view.on_keep(|| with_app(App::back));
    view.on_play(|| {
        with_app(|app| {
            if let Some(game) = app.page.asked.take() {
                app.send(game, Rect::new(640.0, 600.0, 640.0, 200.0));
            }
        });
    });
}

impl App {
    pub(super) fn open_page(&mut self, n: usize) {
        let Some(game) = self.stock.game(n) else { return };
        let key = game.key.clone();
        self.page.game = Some(key.clone());
        self.page.card = Some(Flip::showing(false));
        if let Some(door) = self.door() {
            let from =
                if self.stage.now() == Kind::Shelf { slam::OPEN_BOOK } else { Rect::new(0.0, 0.0, 800.0, 600.0) };
            let view = door.global::<PageView>();
            view.set_from_x(from.x);
            view.set_from_y(from.y);
            view.set_from_width(from.width);
            view.set_from_height(from.height);
        }
        self.open(Screen::Page(key));
    }

    pub(super) fn page_game(&self) -> Option<usize> {
        self.stock.find(self.page.game.as_ref()?)
    }

    pub(super) fn show_page(&mut self) {
        let (Some(door), Some(n)) = (self.door(), self.page_game()) else { return };
        let page = self.stock.games[n].clone();
        #[cfg(feature = "dev")]
        let page = crate::dev::change_line(page);
        let (view, say) = (door.global::<PageView>(), door.global::<Say>());
        view.set_look(self.look(n));
        view.set_still(self.first_frame(n, 800, 600));
        view.set_favorite(page.game.favorite);
        let measure = self.ink.clone();
        let title = measure.name_lines(&page.game.main_title);
        let mut facts = Vec::new();
        let rest = rest_of_title(&page);
        facts.extend(measure.wrap(&rest, ROOM, 28.0));
        let made = walls::maker_and_year(&say, &page.game);
        facts.extend(measure.wrap(&made, ROOM, 28.0));
        let players = page.players.map(|n| say.invoke_players(n.into()).to_string());
        let style_at = facts.len();
        facts.extend(page.play_style.clone().or(players));
        if page.takes.unlock && page.options.unlock {
            facts.push(say.invoke_unlocked().into());
        }
        let missing = self.missing(n);
        let needs = missing.map_or_else(|| self.needs(&page, &say), |system| self.wrong_system(system, &say));
        facts.extend(measure.wrap(&needs, ROOM, 28.0));
        // What is left of the card goes to what the game is.
        let tall: f32 = title.iter().map(|line| measure.fit(line, ROOM, 92.0).size * CAP + 14.0).sum();
        let left = |facts: usize| BOTTOM - (32.0 + tall + 14.0 + facts as f32 * 38.0);
        if let Some(Highlight::Roster(rows)) = &page.highlight {
            // The names are the picture here: how it is played gives way before they shrink or touch the facts.
            if page.play_style.is_some() && roster_height(&measure, rows) + 19.0 > left(facts.len()) {
                facts.remove(style_at);
            }
        }
        let free = left(facts.len());
        let (mut names, mut line, mut about) = (Vec::new(), Vec::new(), Vec::new());
        match &page.highlight {
            Some(Highlight::Roster(rows)) => names = roster(&measure, rows, free),
            Some(Highlight::Line(text)) => {
                let (wrapped, size) = loud_line(&measure, text, free);
                line = wrapped;
                view.set_line_size(size);
            }
            None => {
                let text = page.description.as_deref().unwrap_or_default();
                about = sentences(&measure, text, ROOM, (free / 32.0).max(0.0) as usize);
            }
        }
        view.set_roster(model(names));
        view.set_line(lines(line));
        view.set_about(lines(about));
        view.set_title(lines(title));
        view.set_facts(lines(facts));
        view.set_needs(self.lacking(n));
        let rows = choices(&page).into_iter().map(|choice| {
            let (label, on) = match choice {
                Choice::Unlock => (say.invoke_unlocked(), page.options.unlock),
                Choice::FreePlay => (say.invoke_free_play(), page.options.free_play),
                Choice::AttractSound => (say.invoke_attract_sound(), !page.options.mute_attract),
            };
            OptionRow { label, choices: say.invoke_off_on(), chosen: on.into() }
        });
        view.set_options(model(rows.collect()));
        self.place_card();
    }

    /// What a game asks for that a plain cabinet does not have, in one sentence.
    fn needs(&self, page: &GamePage, say: &Say<'_>) -> String {
        let vertical =
            page.needs.fit.contains(&Need::VerticalMonitor) && self.stock.setting("monitor") != Some("vertical");
        // Every cabinet has a joystick and buttons.
        let controls =
            page.needs.controls.as_ref().filter(|_| page.needs.fit.iter().any(|n| *n != Need::VerticalMonitor));
        match (&page.needs.note, controls) {
            (Some(note), _) if page.game.special => note.clone(),
            (_, Some(controls)) => say.invoke_needs_controls(controls.as_str().into()).into(),
            (Some(note), None) => note.clone(),
            _ if self.is_refused_here(page) => say.invoke_refused_here().into(),
            _ if vertical => say.invoke_needs_vertical().into(),
            _ => String::new(),
        }
    }

    /// Some games do not start on a cabinet set to one region.
    fn is_refused_here(&self, page: &GamePage) -> bool {
        let region = self.state.as_ref().and_then(|s| s.cabinet.as_ref()).map(|c| c.region);
        matches!(
            (page.needs.refused_by, region),
            (Some(booty_library::Region::Japan), Some(booty_proto::Region::Japan))
                | (Some(booty_library::Region::Usa), Some(booty_proto::Region::Usa))
        )
    }

    pub(super) fn wrong_system(&self, needs: System, say: &Say<'_>) -> String {
        let has = self.state.as_ref().and_then(|s| s.cabinet.as_ref()).map_or("", |c| system_name(c.system));
        say.invoke_needs_system(system_name(needs).into(), has.into()).into()
    }

    /// The system this game needs, if the cabinet is known to be another.
    fn missing(&self, n: usize) -> Option<System> {
        let needs = self.stock.game(n)?.system?;
        let has = self.state.as_ref()?.cabinet.as_ref()?.system;
        (!runs(has, needs)).then_some(needs)
    }

    /// What stands in place of PLAY when the cabinet cannot run the game: "NEEDS CHIHIRO".
    pub(super) fn lacking(&self, n: usize) -> SharedString {
        let (Some(door), Some(system)) = (self.door(), self.missing(n)) else { return SharedString::default() };
        door.global::<Say>().invoke_needs(system_name(system).to_uppercase().into())
    }

    fn place_card(&self) {
        let (Some(door), Some(card)) = (self.door(), &self.page.card) else { return };
        let view = door.global::<PageView>();
        view.set_turned(*card.shown());
        view.set_face(card.face());
    }

    pub(super) fn page_frame(&mut self, time: Duration) -> bool {
        let Some(card) = self.page.card.as_mut().filter(|card| card.moving()) else { return false };
        card.frame(time);
        self.place_card();
        true
    }

    fn like(&mut self) {
        let Some(n) = self.page_game() else { return };
        let game = &self.stock.games[n].game;
        let (key, on) = (game.key.clone(), !game.favorite);
        self.stock.like(n, on);
        self.change(move |library| library.set_favorite(&key, on));
        self.refresh();
    }

    fn choose(&mut self, row: usize, on: bool) {
        let Some(n) = self.page_game() else { return };
        let page = &mut self.stock.games[n];
        let Some(choice) = choices(page).get(row).copied() else { return };
        match choice {
            Choice::Unlock => page.options.unlock = on,
            Choice::FreePlay => page.options.free_play = on,
            Choice::AttractSound => page.options.mute_attract = !on,
        }
        let (key, options) = (page.game.key.clone(), page.options.clone());
        self.change(move |library| library.set_options(&key, &options));
        self.refresh();
    }

    /// Turns the option off that could not be applied, for this send and the next ones.
    pub(super) fn without(&mut self, mut game: booty_proto::Game, problem: &Problem) -> booty_proto::Game {
        let options = &mut game.options;
        match problem {
            Problem::OptionFailed { option: FailedOption::FreePlay } => options.free_play = false,
            Problem::OptionFailed { option: FailedOption::MuteAttract } => options.mute_attract = false,
            Problem::OptionFailed { option: FailedOption::Setting { name } } => {
                options.settings.remove(name);
            }
            _ => options.unlock = false,
        }
        if let Some(n) = self.stock.find_sent(&game) {
            let page = &mut self.stock.games[n];
            page.options = game.options.clone();
            let (key, options) = (page.game.key.clone(), page.options.clone());
            self.change(move |library| library.set_options(&key, &options));
        }
        game
    }

    pub(super) fn change(
        &self,
        change: impl FnOnce(&booty_library::Library) -> Result<(), booty_library::OwnerError> + Send + 'static,
    ) {
        if let Some(store) = &self.store {
            store.change(change);
        }
    }

    // ---- sending

    pub(super) fn to_send(&self, n: usize) -> Option<booty_proto::Game> {
        let page = self.stock.games.get(n)?;
        let id = if let GameKey::Catalog(id) = page.game.key { Some(id) } else { None };
        // A file that does not say what it is for is taken to be for the cabinet it is sent to.
        let own = self.state.as_ref().and_then(|s| s.cabinet.as_ref()).map_or(System::Naomi, |c| c.system);
        // The service refuses a game with an option its file cannot take.
        let takes = &page.takes;
        let options = Options {
            unlock: page.options.unlock && takes.unlock,
            free_play: page.options.free_play && takes.free_play,
            mute_attract: page.options.mute_attract && takes.mute_attract,
            ..page.options.clone()
        };
        Some(booty_proto::Game {
            id,
            title: page.game.title.clone(),
            system: page.game.system.unwrap_or(own),
            file: page.files.first()?.path.clone(),
            options,
        })
    }

    /// PLAY was hit on a game, at `from` on the screen.
    pub(super) fn play(&mut self, n: usize, from: Rect) {
        if self.missing(n).is_some() {
            // Its page says why.
            if self.stage.now() != Kind::Page {
                self.open_page(n);
            }
            return;
        }
        let Some(game) = self.to_send(n) else { return };
        match self.state.as_ref().map(|s| &s.now) {
            // It is there already, exactly as asked for.
            Some(Now::Loaded { game: there, .. }) if (&there.file, &there.options) == (&game.file, &game.options) => {
                self.loading.forget();
                self.open(Screen::Cabinet);
            }
            Some(Now::Loaded { may_be_in_use: true, .. }) => {
                self.page.asked = Some(game);
                if let Some(key) = self.stock.game(n).map(|g| g.key.clone()) {
                    self.open(Screen::Replace(key));
                }
            }
            // One at a time: this shows how far the other one is.
            Some(Now::Starting { .. } | Now::Preparing { .. } | Now::Sending { .. } | Now::Checking { .. }) => {
                self.open(Screen::Cabinet);
            }
            _ => self.send(game, from),
        }
    }

    pub(super) fn send(&mut self, game: booty_proto::Game, from: Rect) {
        self.loading.ask(game.clone(), from);
        self.ask(Request::Send { game });
        self.nav.forget(Kind::Replace);
        self.open(Screen::Cabinet);
    }

    pub(super) fn ask(&self, request: Request) {
        if let Some(service) = &self.service {
            service.ask(request);
        }
    }

    pub(super) fn show_replace(&mut self) {
        let (Some(door), Some(new)) = (self.door(), self.page.asked.clone()) else { return };
        let Some(Now::Loaded { game: old, .. }) = self.state.as_ref().map(|s| s.now.clone()) else { return };
        let view = door.global::<ReplaceView>();
        view.set_old(self.look_of(&old));
        view.set_new(self.look_of(&new));
        let main = |game| self.stock.find_sent(game).map(|n| self.stock.games[n].game.main_title.as_str());
        let name = main(&new).filter(|name| Some(*name) != main(&old)).unwrap_or(&new.title);
        view.set_name(name.into());
        view.set_old_art(self.sent_poster(&old, 640, 600));
        view.set_new_art(self.sent_poster(&new, 640, 600));
    }

    pub(super) fn sent_still(&mut self, game: &booty_proto::Game, width: u32, height: u32) -> slint::Image {
        let n = self.stock.find_sent(game).unwrap_or(usize::MAX);
        self.still(n, width, height)
    }

    /// The service would not take a game made for another system. Its page says so.
    pub(super) fn refuse_system(&mut self, game: &booty_proto::Game, needs: System) {
        log::warn!("{} needs a {}", game.title, system_name(needs));
        self.nav.forget(Kind::Cabinet);
        match self.stock.find_sent(game) {
            Some(n) => self.open_page(n),
            None => self.go_home(),
        }
    }
}

/// Which games a system plays. The service has the last word; this only keeps a hopeless PLAY off the screen.
fn runs(cabinet: System, game: System) -> bool {
    match cabinet {
        System::Naomi => matches!(game, System::Naomi | System::Atomiswave),
        System::Naomi2 => matches!(game, System::Naomi | System::Naomi2 | System::Atomiswave),
        _ => cabinet == game,
    }
}

/// Who is in a game: each row as wide as the card, its names in turn in the accent and the text color. The last row
/// stands on the card's lower margin, with `free` above that. Rows of few letters stay lower when it is not enough.
fn roster(measure: &ink::Ink, rows: &[Vec<String>], free: f32) -> Vec<RosterName> {
    let width = |names: &[String]| row_width(measure, names);
    let sizes: Vec<f32> = rows.iter().map(|row| ROOM / width(row)).collect();
    let tall = |most: f32| sizes.iter().map(|size| size.min(most) * CAP + GAP).sum::<f32>() - GAP;
    let mut most = sizes.iter().copied().fold(0.0, f32::max);
    while most > 24.0 && tall(most) > free {
        most -= 1.0;
    }
    let mut y = BOTTOM - tall(most);
    let mut names = Vec::new();
    for (r, (row, size)) in rows.iter().zip(&sizes).enumerate() {
        let size = size.min(most);
        for (n, name) in row.iter().enumerate() {
            let x = (width(row) - width(&row[n..])) * size;
            names.push(RosterName { name: name.into(), x, y, size, accent: (r + n) % 2 == 0 });
        }
        y += size * CAP + GAP;
    }
    names
}

/// Of a row of names in letters of size 1.
fn row_width(measure: &ink::Ink, names: &[String]) -> f32 {
    measure.of(&names.join(" "), Face::Poster).width.max(0.1)
}

/// With every row as wide as the card.
fn roster_height(measure: &ink::Ink, rows: &[Vec<String>]) -> f32 {
    rows.iter().map(|row| ROOM / row_width(measure, row) * CAP + GAP).sum::<f32>() - GAP
}

/// Between two rows of names.
const GAP: f32 = 12.0;

/// One to three short sentences, in the largest letters that leave the facts above them alone.
fn loud_line(measure: &ink::Ink, text: &str, free: f32) -> (Vec<String>, f32) {
    let set = |size: f32| (measure.wrap_in(Face::Label, text, ROOM, size), size);
    let fits = |(lines, size): &(Vec<String>, f32)| lines.len() as f32 * size * LEAD <= free;
    (30..=44).rev().step_by(2).map(|size| set(size as f32)).find(fits).unwrap_or_else(|| set(28.0))
}

/// From one line to the next, per unit of type size.
const LEAD: f32 = 52.0 / 44.0;

/// As many whole sentences as fit in `most` lines of small type.
pub fn sentences(measure: &ink::Ink, text: &str, room: f32, most: usize) -> Vec<String> {
    let mut fitting = Vec::new();
    for (end, _) in text.match_indices(['.', '!', '?']) {
        let end = end + 1;
        if text[end..].chars().next().is_some_and(|c| !c.is_whitespace()) {
            continue;
        }
        // "Marvel vs. Capcom" is not over at "vs."
        let word = text[..end - 1].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
        if word.len() < 2
            || ["vs", "ver", "Vs", "Ver", "Dr", "Mr", "No", "St", "Vol", "Inc", "Co", "Ltd"].contains(&word)
        {
            continue;
        }
        let wrapped = measure.wrap(&text[..end], room, 24.0);
        if wrapped.len() > most {
            break;
        }
        fitting = wrapped;
    }
    fitting
}

pub fn too_big(problem: &Problem) -> (i32, i32) {
    let megabytes = |bytes: u64| i32::try_from(bytes >> 20).unwrap_or(i32::MAX);
    if let Problem::TooBig { needs, has } = problem { (megabytes(*needs), megabytes(*has)) } else { (0, 0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whole_sentences_are_shown() {
        let sentences = |text, room, most| super::sentences(&ink::Ink::default(), text, room, most);
        let text = "One short one. Marvel vs. Capcom 2.5 is long and takes some lines. The end!";
        assert_eq!(sentences(text, 400.0, 1), ["One short one."]);
        assert_eq!(sentences(text, 400.0, 9).join(" "), text);
        assert!(sentences("No end in sight", 400.0, 9).is_empty());
        assert!(sentences(text, 400.0, 0).is_empty());
    }

    #[test]
    fn a_roster_fills_the_card_and_never_reaches_the_facts() {
        let ink = ink::Ink::default();
        let rows = [vec!["SPIDER-MAN".into(), "HULK".into()], vec!["X-MEN".into()]];
        let names = roster(&ink, &rows, 400.0);
        assert_eq!(names.iter().map(|n| n.accent).collect::<Vec<_>>(), [true, false, false]);
        let right = |n: &RosterName| n.x + ink.of(&n.name, Face::Poster).width * n.size;
        assert!((right(&names[1]) - ROOM).abs() < 2.0, "{}", right(&names[1]));
        assert!(names[0].x < names[1].x && names[1].y < names[2].y);
        for free in [90.0, 150.0, 400.0] {
            let names = roster(&ink, &rows, free);
            assert!(names[0].y >= BOTTOM - free - 0.1, "{free}: {}", names[0].y);
            assert!((names[2].y + names[2].size * CAP - BOTTOM).abs() < 0.1);
        }
    }

    #[test]
    fn a_line_is_as_large_as_its_room_allows() {
        let ink = ink::Ink::default();
        let (lines, size) = loud_line(&ink, "Tag in. Team up. Hit the ceiling.", 300.0);
        assert!(lines.len() <= 2 && size == 44.0, "{lines:?}");
        let long = "Pick a team of three and swap them in mid-fight. Call for help. End it with all three now.";
        assert_eq!(long.len(), 90);
        for free in [130.0, 180.0, 230.0, 300.0] {
            let (lines, size) = loud_line(&ink, long, free);
            assert!(lines.len() as f32 * size * LEAD <= free, "{free}: {size} {lines:?}");
            assert!(lines.iter().all(|line| ink.of(line, Face::Label).width * size <= ROOM), "{lines:?}");
        }
    }

    #[test]
    fn only_options_the_file_can_take_are_offered() {
        let mut page = crate::stock::tests::game(1, System::Naomi, "Other");
        assert!(choices(&page).is_empty());
        page.takes = booty_library::Takes { unlock: true, free_play: false, mute_attract: true, settings: Vec::new() };
        assert_eq!(choices(&page), [Choice::Unlock, Choice::AttractSound]);
    }
}
