//! The options on the back of a game's card: what can be chosen, and how it is put on sheets of four.

use super::*;
use crate::{OptionRow, PageView};
use booty_library::{GameKey, OwnSetting};

/// Rows on one side of the card.
const ROWS: usize = 4;
/// More choices than this do not fit side by side.
const SIDE_BY_SIDE: usize = 3;

/// The game's own settings come in this order, those not named here before the last two. "Event" closes "Continue",
/// so that one is last of all: nothing else moves when it goes.
const FIRST: [&str; 10] = [
    "Region",
    "Damage Level",
    "Timer Speed",
    "Game Speed",
    "Join-In",
    "Sound Mode",
    "Demo Sound Half",
    "Voice Type",
    "VM-Kit Type",
    "VM Write",
];
const LAST: [&str; 2] = ["Event", "Continue"];

/// What the file that will be sent can be given. No other option is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice<'a> {
    Unlock,
    FreePlay,
    AttractSound,
    Own(&'a OwnSetting),
}

fn choices(page: &GamePage) -> Vec<Choice<'_>> {
    let takes = &page.takes;
    let (difficulty, mut others): (Vec<_>, Vec<_>) = takes.settings.iter().partition(|s| s.name == "Difficulty");
    others.sort_by_key(|setting| {
        let place = |names: &[&str]| names.iter().position(|name| *name == setting.name);
        place(&FIRST).or(place(&LAST).map(|at| FIRST.len() + 1 + at)).unwrap_or(FIRST.len())
    });
    let given = |taken: bool, choice| taken.then_some(choice);
    given(takes.unlock, Choice::Unlock)
        .into_iter()
        .chain(difficulty.into_iter().map(Choice::Own))
        .chain(given(takes.free_play, Choice::FreePlay))
        .chain(given(takes.mute_attract, Choice::AttractSound))
        .chain(others.into_iter().map(Choice::Own))
        .collect()
}

/// A setting's choices as they stand on screen: "Off" is always on the left.
fn in_order(setting: &OwnSetting) -> Vec<&String> {
    let mut choices: Vec<_> = setting.choices.iter().collect();
    if setting.choices == ["On", "Off"] {
        choices.reverse();
    }
    choices
}

/// "1 (Easy)", "2", "3" ... count up from one, so the place among them says it all.
fn is_scale(choices: &[&String]) -> bool {
    choices.iter().enumerate().all(|(n, choice)| choice.split(' ').next() == Some((n + 1).to_string().as_str()))
}

/// One row as it is on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    label: SharedString,
    choices: Vec<SharedString>,
    chosen: usize,
}

fn row(choice: Choice, page: &GamePage, say: &Say<'_>) -> Row {
    let off_on = |label, on: bool| Row { label, choices: say.invoke_off_on().iter().collect(), chosen: on.into() };
    match choice {
        Choice::Unlock => off_on(say.invoke_unlocked(), page.options.unlock),
        Choice::FreePlay => off_on(say.invoke_free_play(), page.options.free_play),
        Choice::AttractSound => off_on(say.invoke_attract_sound(), !page.options.mute_attract),
        Choice::Own(setting) => {
            let choices = in_order(setting);
            let count = choices.len();
            let is_scale = count > SIDE_BY_SIDE && is_scale(&choices);
            let words = |(n, choice): (usize, &&String)| {
                if is_scale {
                    say.invoke_step(n as i32 + 1, count as i32)
                } else {
                    say.invoke_own_choice(setting.name.as_str().into(), choice.as_str().into())
                }
            };
            Row {
                label: say.invoke_own_setting(setting.name.as_str().into()),
                choices: choices.iter().enumerate().map(words).collect(),
                chosen: choices.iter().position(|choice| **choice == setting.current).unwrap_or(0),
            }
        }
    }
}

/// Puts one choice into the options. Says whether anything changed.
fn choose(page: &mut GamePage, at: usize, choice: usize) -> bool {
    let before = page.options.clone();
    let on = choice == 1;
    let own = match choices(page).get(at) {
        None => return false,
        Some(Choice::Own(setting)) => {
            let Some(value) = in_order(setting).get(choice).map(|value| value.to_string()) else { return false };
            Some((setting.name.clone(), value))
        }
        Some(Choice::Unlock) => {
            page.options.unlock = on;
            None
        }
        Some(Choice::FreePlay) => {
            page.options.free_play = on;
            None
        }
        Some(Choice::AttractSound) => {
            page.options.mute_attract = !on;
            None
        }
    };
    if let Some(setting) = own.as_ref().and_then(|(name, _)| page.takes.settings.iter_mut().find(|s| s.name == *name)) {
        let (name, value) = own.unwrap_or_default();
        setting.current.clone_from(&value);
        // Back at the default is the same as never touched, and the game on the cabinet still counts as the same one.
        if value == setting.default {
            page.options.settings.remove(&name);
        } else {
            page.options.settings.insert(name, value);
        }
    }
    page.options != before
}

impl App {
    /// How many sheets this game's options take.
    pub(super) fn sheets(&self) -> usize {
        self.page_game().map_or(0, |n| choices(&self.stock.games[n]).len().div_ceil(ROWS))
    }

    /// Fills the side of the card that is up. Rows that stay the same are left alone: one under a finger that was
    /// made anew would lose the touch.
    pub(super) fn show_options(&mut self) {
        let (Some(door), Some(n)) = (self.door(), self.page_game()) else { return };
        let (view, say) = (door.global::<PageView>(), door.global::<Say>());
        let page = &self.stock.games[n];
        let first = self.page.sheet().saturating_sub(1) * ROWS;
        let rows: Vec<Row> =
            choices(page).into_iter().skip(first).take(ROWS).map(|choice| row(choice, page, &say)).collect();
        let (shown, known) = (&self.page.shown, &mut self.page.rows);
        while shown.row_count() > rows.len() {
            shown.remove(shown.row_count() - 1);
        }
        for (at, row) in rows.iter().enumerate() {
            let old = known.get(at).filter(|_| at < shown.row_count());
            if old == Some(row) {
                continue;
            }
            let kept = shown.row_data(at).filter(|_| old.is_some_and(|old| old.choices == row.choices));
            let fresh = OptionRow {
                label: row.label.clone(),
                choices: kept.map_or_else(|| model(row.choices.clone()), |kept| kept.choices),
                chosen: row.chosen as i32,
                steps: row.choices.len() > SIDE_BY_SIDE,
            };
            if at < shown.row_count() { shown.set_row_data(at, fresh) } else { shown.push(fresh) }
        }
        *known = rows;
        view.set_options(shown.clone().into());
        view.set_sheet(self.page.sheet() as i32);
        view.set_sheets(self.sheets() as i32);
    }

    pub(super) fn choose(&mut self, row: usize, choice: usize) {
        let (Some(n), Some(sheet)) = (self.page_game(), self.page.sheet().checked_sub(1)) else { return };
        if choose(&mut self.stock.games[n], sheet * ROWS + row, choice) {
            self.keep_options(n);
            self.refresh();
        }
    }

    /// Writes a game's options down. One choice can open or close another, and only the library knows which.
    pub(super) fn keep_options(&self, n: usize) {
        let (Some(store), Some(page)) = (&self.store, self.stock.games.get(n)) else { return };
        let (key, options, region) = (page.game.key.clone(), page.options.clone(), self.region());
        log::info!("{:?}: the owner chose {options:?}", page.game.title);
        let (asked_key, asked) = (key.clone(), options.clone());
        store.ask(
            move |library| {
                library.set_options(&key, &options)?;
                Ok(library.own_settings(&key, &options, region))
            },
            move |settings| later(move |app| app.offer(&asked_key, &asked, settings)),
        );
    }

    fn offer(&mut self, key: &GameKey, asked: &booty_library::Options, settings: Vec<OwnSetting>) {
        let Some(page) = self.stock.find(key).map(|n| &mut self.stock.games[n]) else { return };
        // The owner is already a choice further, and that answer is on its way.
        if page.options == *asked && page.takes.settings != settings {
            page.takes.settings = settings;
            self.refresh();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(name: &str, choices: &[&str], current: &str) -> OwnSetting {
        let choices: Vec<String> = choices.iter().map(|c| c.to_string()).collect();
        OwnSetting { name: name.into(), default: choices[0].clone(), choices, current: current.into() }
    }

    fn page(settings: Vec<OwnSetting>) -> GamePage {
        let mut page = crate::stock::tests::game(1, System::Naomi, "Other");
        page.takes = booty_library::Takes { unlock: true, free_play: false, mute_attract: true, settings };
        page
    }

    #[test]
    fn only_options_the_file_can_take_are_offered() {
        assert_eq!(choices(&page(Vec::new())), [Choice::Unlock, Choice::AttractSound]);
        assert!(choices(&crate::stock::tests::game(1, System::Naomi, "Other")).is_empty());
    }

    #[test]
    fn difficulty_comes_second_and_what_can_go_away_comes_last() {
        let all = ["Continue", "Difficulty", "Something Else", "Event", "Damage Level"];
        let page = page(all.map(|name| setting(name, &["Off", "On"], "Off")).into());
        let own: Vec<_> = choices(&page)
            .iter()
            .map(|choice| if let Choice::Own(setting) = choice { setting.name.as_str() } else { "" })
            .collect();
        assert_eq!(own, ["", "Difficulty", "", "Damage Level", "Something Else", "Event", "Continue"]);
    }

    #[test]
    fn a_choice_changes_that_setting_and_nothing_else() {
        let mut page = page(vec![setting("Difficulty", &["1 (Easy)", "2", "3", "4 (Hard)"], "1 (Easy)")]);
        page.options.unlock = true;
        assert!(choose(&mut page, 1, 3));
        assert_eq!(page.options.settings.get("Difficulty").map(String::as_str), Some("4 (Hard)"));
        assert_eq!(page.takes.settings[0].current, "4 (Hard)");
        assert!(page.options.unlock);
        assert!(!choose(&mut page, 1, 4), "there is no fifth");
        assert!(!choose(&mut page, 9, 0), "there is no such row");
        assert!(choose(&mut page, 1, 0));
        assert!(page.options.settings.is_empty(), "the default again");
    }

    #[test]
    fn off_is_on_the_left_but_the_name_is_saved() {
        let mut page = page(vec![setting("Join-In", &["On", "Off"], "On")]);
        assert_eq!(in_order(&page.takes.settings[0]), ["Off", "On"]);
        assert!(choose(&mut page, 2, 0));
        assert_eq!(page.options.settings["Join-In"], "Off");
    }

    #[test]
    fn only_a_count_from_one_is_a_scale() {
        let is = |choices: &[&str]| is_scale(&in_order(&setting("A", choices, "")));
        assert!(is(&["1 (Easy)", "2", "3", "4 (Hard)"]));
        assert!(!is(&["0", "1", "2", "3"]));
        assert!(!is(&["30 sec", "40 sec", "50 sec", "60 sec"]));
    }
}
