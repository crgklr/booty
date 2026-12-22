//! Changing settings one at a time: which can be changed now, and which one
//! is selected. Ported from the rules in `naomi/settings/editor.py` by
//! DragonMinded (public domain, commit 7283a49); its drawing is a terminal
//! program's and is not here (see parity/rom/deviations.md).

use super::json::Int;
use super::model::{ReadOnly, Setting, Settings};
use super::naomi::NaomiSettings;
use crate::error::{Error, Result};

/// One setting on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Which of the page's settings this is.
    setting: usize,
    /// What its value is called.
    pub selected: String,
    pub visible: bool,
    pub focus: bool,
}

/// The settings of one half that someone may change.
#[derive(Clone, Debug)]
pub struct Page {
    serial: String,
    settings: Settings,
    rows: Vec<Row>,
}

impl Page {
    pub fn new(serial: &str, settings: Settings) -> Result<Self> {
        let mut rows = Vec::new();
        for (i, setting) in settings.settings.iter().enumerate() {
            if setting.read_only == ReadOnly::Always {
                continue;
            }
            let first = setting.values.iter().next().map(|(value, _)| value);
            // Zero counts as not set, so it shows the first value listed.
            let shown = setting
                .current
                .map(|current| current.value)
                .filter(|&value| value != 0)
                .or(first)
                .ok_or(Error::Index("the first value is"))?;
            let selected = setting.values.get(shown).ok_or(Error::Index("the current value is"))?;
            rows.push(Row { setting: i, selected: selected.to_owned(), visible: true, focus: rows.is_empty() });
        }
        let mut page = Page { serial: serial.to_owned(), settings, rows };
        page.update_visible()?;
        Ok(page)
    }

    /// Why there is nothing to change, when there is nothing.
    pub fn notice(&self) -> Option<String> {
        let reason = if self.settings.settings.is_empty() {
            "is missing"
        } else if self.rows.is_empty() {
            "specifies no editable settings"
        } else {
            return None;
        };
        Some(format!(
            "Settings definition file \"{}.settings\" {reason}.\nAs a result, we cannot display \
             or edit game settings for this game!",
            self.serial
        ))
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn into_settings(self) -> Settings {
        self.settings
    }

    pub fn setting(&self, row: &Row) -> &Setting {
        &self.settings.settings[row.setting]
    }

    /// Hides settings that others have made read-only, and moves on from the
    /// selected one if it is hidden.
    fn update_visible(&mut self) -> Result<()> {
        for i in 0..self.rows.len() {
            let setting = &self.settings.settings[self.rows[i].setting];
            let ReadOnly::If(condition) = &setting.read_only else {
                continue;
            };
            let visible = !condition.evaluate(&self.settings.settings)?;
            self.rows[i].visible = visible;
            if !visible && self.rows[i].focus {
                self.rows[i].focus = false;
                if let Some(next) = self.rows.get_mut(i + 1) {
                    next.focus = true;
                }
            }
        }
        Ok(())
    }

    fn move_focus(&mut self, from: usize, to: Option<usize>) {
        if let Some(to) = to {
            self.rows[from].focus = false;
            self.rows[to].focus = true;
        }
    }

    fn focused(&self) -> Option<usize> {
        self.rows.iter().position(|row| row.focus)
    }

    /// Selects the setting above, passing over hidden ones.
    pub fn up(&mut self) {
        if let Some(from) = self.focused() {
            self.move_focus(from, (0..from).rev().find(|&i| self.rows[i].visible));
        }
    }

    /// Selects the setting below, passing over hidden ones.
    pub fn down(&mut self) {
        if let Some(from) = self.focused() {
            let below = from + 1..self.rows.len();
            self.move_focus(from, below.into_iter().find(|&i| self.rows[i].visible));
        }
    }

    /// Selects one setting. Says whether it could be selected.
    pub fn focus(&mut self, row: usize) -> bool {
        if !self.rows.get(row).is_some_and(|row| row.visible) {
            return false;
        }
        for (i, other) in self.rows.iter_mut().enumerate() {
            other.focus = i == row;
        }
        true
    }

    /// Gives the selected setting its next value, or its previous one.
    pub fn step(&mut self, forward: bool) -> Result<()> {
        if let Some(row) = self.focused() {
            let labels: Vec<&str> = self.setting(&self.rows[row]).values.iter().map(|(_, label)| label).collect();
            let at = labels.iter().position(|label| *label == self.rows[row].selected);
            let to = at.and_then(|at| if forward { at.checked_add(1) } else { at.checked_sub(1) });
            if let Some(label) = to.and_then(|to| labels.get(to)) {
                let label = (*label).to_owned();
                self.rows[row].selected = label;
            }
        }
        self.apply()
    }

    /// Gives a setting the value with this label.
    pub fn choose(&mut self, row: usize, label: &str) -> Result<()> {
        let chosen = self.rows.get(row).ok_or(Error::Index("setting is"))?;
        if !self.setting(chosen).values.iter().any(|(_, l)| l == label) {
            return Err(Error::logic("Selected value must be in options!"));
        }
        self.rows[row].selected = label.to_owned();
        self.apply()
    }

    /// Writes what is shown into the settings.
    fn apply(&mut self) -> Result<()> {
        for row in &self.rows {
            let setting = &mut self.settings.settings[row.setting];
            let value =
                setting.values.iter().find(|(_, label)| *label == row.selected).map(|(value, _)| Int::from(value));
            setting.current = Some(value.ok_or_else(|| Error::logic("Logic error!"))?);
        }
        self.update_visible()
    }
}

/// Copies the values of `edited` into `settings`, by name.
pub fn save(settings: &mut NaomiSettings, edited: &NaomiSettings) {
    for (to, from) in [(&mut settings.system, &edited.system), (&mut settings.game, &edited.game)] {
        for new in &from.settings {
            if let Some(old) = to.settings.iter_mut().find(|old| old.name == new.name) {
                old.current = new.current;
            }
        }
    }
}
