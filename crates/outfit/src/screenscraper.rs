//! ScreenScraper's API, version 2. Every request carries two logins in its address, so no address, and no error that could
//! hold one, ever leaves this module.

use crate::{Account, Cancel, Limit, Login, LoginProblem, Site, Stopped, web::agent};
use serde_json::Value;
use std::{
    fmt,
    io::Read,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread::sleep,
    time::{Duration, Instant},
};
use ureq::{Agent, http::Response};

const API: &str = "https://api.screenscraper.fr/api2/";
const LONGEST_TEXT: u64 = 8 << 20;

/// Booty's own login, given to release builds from outside.
#[derive(Clone)]
pub(crate) struct Developer {
    pub id: String,
    pub password: String,
}

impl fmt::Debug for Developer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Developer(hidden)")
    }
}

include!("scramble.rs");

/// Scrambled by build.rs.
const LOGIN: Option<(u64, &[u8], &[u8])> = include!(concat!(env!("OUT_DIR"), "/login.rs"));

fn built_in() -> Option<Developer> {
    // Without the black box the compiler puts it back by itself, and the plain words are in the program after all.
    let (key, id, password) = std::hint::black_box(LOGIN)?;
    let word = |key, bytes| String::from_utf8(scramble(key, bytes)).ok();
    Some(Developer { id: word(key, id)?, password: word(!key, password)? })
}

#[derive(Debug, Clone)]
pub struct ScreenScraper {
    api: String,
    developer: Option<Developer>,
}

impl ScreenScraper {
    #[allow(clippy::new_without_default)] // it is not a neutral value: it goes on the internet
    pub fn new() -> Self {
        Self::at(API, built_in())
    }

    pub(crate) fn at(api: &str, developer: Option<Developer>) -> Self {
        Self { api: api.into(), developer }
    }

    pub(crate) fn session(&self, agent: &Agent, login: &Login) -> Result<Session, LoginProblem> {
        let developer = self.developer.clone().ok_or(LoginProblem::NotInThisBuild)?;
        let (api, agent) = (self.api.clone(), agent.clone());
        let mut session = Session {
            api,
            agent,
            developer,
            login: login.clone(),
            gap: Duration::ZERO,
            next: Mutex::new(Instant::now()),
            account: Account::default(),
            asked: AtomicU32::new(0),
        };
        let text = session.text("ssuserInfos.php", &[]).map_err(|refusal| match refusal {
            Refusal::Stop(Stopped::Login(problem)) => problem,
            Refusal::Stop(_) | Refusal::Busy => LoginProblem::Closed,
            Refusal::Gone => LoginProblem::Strange,
            Refusal::NoAnswer => LoginProblem::NoConnection,
        })?;
        let answer: Value = serde_json::from_str(&text).map_err(|_| LoginProblem::Strange)?;
        session.account = account(&answer["response"]["ssuser"]).ok_or(LoginProblem::Strange)?;
        if let Some(most) = session.account.per_minute.filter(|&most| most > 0) {
            session.gap = Duration::from_secs(60) / most;
        }
        session.asked = AtomicU32::new(0);
        Ok(session)
    }
}

impl Site for ScreenScraper {
    fn can_download(&self) -> bool {
        self.developer.is_some()
    }

    fn sign_in(&self, login: &Login) -> Result<Account, LoginProblem> {
        self.session(&agent(&Cancel::new()), login).map(|session| session.account())
    }
}

/// Why a request got nothing.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Refusal {
    /// Asking again today, or with this login, is no use.
    Stop(Stopped),
    /// Asked too fast. Wait, then ask again.
    Busy,
    Gone,
    /// The connection failed, or the server did.
    NoAnswer,
}

/// One person's sign-in, for as long as a download takes.
pub(crate) struct Session {
    api: String,
    agent: Agent,
    developer: Developer,
    login: Login,
    /// Least time between two requests.
    gap: Duration,
    next: Mutex<Instant>,
    account: Account,
    asked: AtomicU32,
}

impl Session {
    /// As the site said at the start, with what was asked since.
    pub fn account(&self) -> Account {
        let asked = self.asked.load(Ordering::Relaxed);
        Account { used_today: self.account.used_today.saturating_add(asked), ..self.account }
    }

    pub fn media(&self, system: &str, game: &str, media: &str, video: bool) -> Result<impl Read + use<>, Refusal> {
        let page = if video { "mediaVideoJeu.php" } else { "mediaJeu.php" };
        self.ask(page, &[("systemeid", system), ("jeuid", game), ("media", media)]).map(|r| r.into_body().into_reader())
    }

    /// The checksums ScreenScraper gives today for one file of a game.
    pub fn checksums(&self, game: &str, media: &str) -> Result<Vec<String>, Refusal> {
        let text = self.text("jeuInfos.php", &[("gameid", game)])?;
        let answer: Value = serde_json::from_str(&text).map_err(|_| Refusal::NoAnswer)?;
        let all = answer["response"]["jeu"]["medias"].as_array().map(Vec::as_slice).unwrap_or_default();
        let named = all.iter().filter(|m| {
            let name = m["type"].as_str().unwrap_or_default();
            let region = m["region"].as_str().unwrap_or_default();
            // `ss(wor)`, `video`, or `flyer(wor)[1]`.
            let plain = if region.is_empty() { name.to_owned() } else { format!("{name}({region})") };
            media == plain || media == name || media.strip_prefix(&plain).is_some_and(|rest| rest.starts_with('['))
        });
        Ok(named.filter_map(|m| m["sha1"].as_str()).map(str::to_lowercase).collect())
    }

    fn text(&self, page: &str, more: &[(&str, &str)]) -> Result<String, Refusal> {
        let answer = self.ask(page, &[&[("output", "json")], more].concat())?;
        let mut text = String::new();
        answer.into_body().into_reader().take(LONGEST_TEXT).read_to_string(&mut text).map_err(|_| Refusal::NoAnswer)?;
        // A closed or refused answer can come as a success with a sentence in it.
        if text.starts_with("Erreur de login") { Err(refused_login(&text)) } else { Ok(text) }
    }

    fn ask(&self, page: &str, more: &[(&str, &str)]) -> Result<Response<ureq::Body>, Refusal> {
        self.wait_for_turn();
        self.asked.fetch_add(1, Ordering::Relaxed);
        let logins = [
            ("devid", self.developer.id.as_str()),
            ("devpassword", &self.developer.password),
            ("softname", "Booty"),
            ("ssid", &self.login.name),
            ("sspassword", &self.login.password),
        ];
        let request =
            self.agent.get(format!("{}{page}", self.api)).query_pairs(logins).query_pairs(more.iter().copied());
        // The error may hold the address, so only its kind is looked at.
        let mut answer = request.call().map_err(|_| Refusal::NoAnswer)?;
        let status = answer.status().as_u16();
        if status == 200 {
            return Ok(answer);
        }
        log::warn!("ScreenScraper answered {status} to {page}");
        Err(match status {
            401 | 423 => Refusal::Stop(LoginProblem::Closed.into()),
            426 => Refusal::Stop(LoginProblem::TurnedAway.into()),
            403 => {
                let mut text = Vec::new();
                let _ = answer.body_mut().as_reader().take(2000).read_to_end(&mut text);
                refused_login(&String::from_utf8_lossy(&text))
            }
            404 => Refusal::Gone,
            429 => Refusal::Busy,
            430 => Refusal::Stop(Stopped::DayUsedUp(Limit::Requests)),
            431 => Refusal::Stop(Stopped::DayUsedUp(Limit::Misses)),
            500.. => Refusal::NoAnswer,
            _ => Refusal::Stop(LoginProblem::Strange.into()),
        })
    }

    fn wait_for_turn(&self) {
        let mine = {
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            let mine = (*next).max(Instant::now());
            *next = mine + self.gap;
            mine
        };
        sleep(mine.saturating_duration_since(Instant::now()));
    }
}

/// The site says in French whose login it does not like: the person's, or Booty's own.
fn refused_login(text: &str) -> Refusal {
    let text = text.to_lowercase();
    let ours = text.contains("développeur") || text.contains("developpeur");
    Refusal::Stop(if ours { LoginProblem::TurnedAway } else { LoginProblem::WrongLogin }.into())
}

/// Numbers come as text.
fn account(user: &Value) -> Option<Account> {
    let number = |name: &str| {
        let value = user.get(name)?;
        value.as_str().map_or_else(|| value.as_u64()?.try_into().ok(), |text| text.trim().parse::<u32>().ok())
    };
    Some(Account {
        threads: number("maxthreads").unwrap_or(1).max(1),
        used_today: number("requeststoday")?,
        per_day: number("maxrequestsperday")?,
        per_minute: number("maxrequestspermin"),
    })
}

/// A picture from a server that wants no login.
pub(crate) fn picture(agent: &Agent, address: &str) -> Result<impl Read + use<>, Refusal> {
    let answer = agent.get(address).call().map_err(|why| {
        log::info!("{address}: {why}");
        Refusal::NoAnswer
    })?;
    if answer.status() != 200 {
        log::info!("{address}: {}", answer.status());
    }
    match answer.status().as_u16() {
        200 => Ok(answer.into_body().into_reader()),
        404 | 410 | 403 => Err(Refusal::Gone),
        429 => Err(Refusal::Busy),
        _ => Err(Refusal::NoAnswer),
    }
}

/// Whether a file that came is ScreenScraper's way of saying that it has none.
pub(crate) fn is_no_file(start: &[u8]) -> bool {
    start.starts_with(b"NOMEDIA")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrambled_twice_is_the_same_again() {
        let hidden = scramble(7, b"a password");
        assert_ne!(hidden, b"a password");
        assert_eq!(scramble(7, &hidden), b"a password");
        assert_ne!(scramble(8, &hidden), b"a password");
    }

    /// In a build that was given the login. Asks the real server once and prints no login.
    #[test]
    #[ignore = "goes on the internet, and needs the login"]
    fn the_built_in_login_is_known() {
        let Developer { id, password } = built_in().expect("this build has no login");
        let query = [("devid", &*id), ("devpassword", &*password), ("softname", "Booty"), ("output", "json")];
        let answer = agent(&Cancel::new()).get(format!("{API}ssinfraInfos.php")).query_pairs(query).call();
        assert!(answer.is_ok_and(|answer| answer.status().is_success()), "refused, or no connection");
    }
}
