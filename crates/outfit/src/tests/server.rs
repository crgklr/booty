//! A pretend ScreenScraper and IGDB on this computer. It answers in the shapes the real ones do.

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Clone)]
pub enum Reply {
    File(Vec<u8>),
    /// Says it will send all of it, and hangs up after half.
    CutOff(Vec<u8>),
    /// Sends half, then nothing for a long time.
    Stuck(Vec<u8>),
    Slow(Vec<u8>),
    Status(u16, &'static str),
}

/// For each address, answers in turn. The last one stays.
type Replies = HashMap<String, Vec<Reply>>;

#[derive(Clone)]
pub struct Server {
    pub address: String,
    replies: Arc<Mutex<Replies>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// `Slow` answers now, and the most there were at once.
    busy: Arc<Mutex<(usize, usize)>>,
}

impl Server {
    pub fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let server = Self { address, replies: Arc::default(), asked: Arc::default(), busy: Arc::default() };
        let mine = server.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = mine.clone();
                thread::spawn(move || server.answer(stream));
            }
        });
        server.on("ssuserInfos", [Reply::File(user(2, 100, 20000))]);
        server
    }

    /// `name` is `game/media` for a ScreenScraper file, `size/image.jpg` for one of IGDB's, or a page.
    pub fn on(&self, name: &str, replies: impl IntoIterator<Item = Reply>) {
        self.replies.lock().unwrap().insert(name.into(), replies.into_iter().collect());
    }

    /// Whole addresses, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    pub fn count(&self, part: &str) -> usize {
        self.asked().iter().filter(|address| address.contains(part)).count()
    }

    pub fn most_at_once(&self) -> usize {
        self.busy.lock().unwrap().1
    }

    fn answer(&self, mut stream: TcpStream) {
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        let Some(Ok(first)) = lines.next() else { return };
        let mut agent = String::new();
        for line in lines.by_ref().map_while(Result::ok).take_while(|line| !line.is_empty()) {
            if line.to_lowercase().starts_with("user-agent:") {
                agent = line[11..].trim().to_owned();
            }
        }
        assert!(agent.starts_with("Booty/") && !agent.contains(' '), "{agent}");
        let address = first.split(' ').nth(1).unwrap().to_owned();
        let (page, query) = address.split_once('?').unwrap_or((&address, ""));
        let query: HashMap<&str, &str> = query.split('&').filter_map(|pair| pair.split_once('=')).collect();
        let name = match (query.get("jeuid"), query.get("media"), query.get("gameid")) {
            (Some(game), Some(media), _) => format!("{game}/{}", media.replace("%28", "(").replace("%29", ")")),
            (.., Some(game)) => format!("jeuInfos/{game}"),
            _ => page
                .rsplit_once("igdb/")
                .map_or(page.trim_start_matches("/api2/").trim_end_matches(".php"), |p| p.1)
                .into(),
        };
        self.asked.lock().unwrap().push(address.clone());
        let reply = {
            let mut replies = self.replies.lock().unwrap();
            match replies.get_mut(&name) {
                Some(list) if list.len() > 1 => list.remove(0),
                Some(list) => list[0].clone(),
                None => Reply::Status(404, "Erreur : Jeu non trouvée !"),
            }
        };
        let head = |status: u16, length: usize| {
            format!("HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n")
        };
        // The other side may hang up at any time.
        let _ = match reply {
            Reply::File(data) => stream.write_all(&[head(200, data.len()).as_bytes(), &data].concat()),
            Reply::Status(status, text) => stream.write_all((head(status, text.len()) + text).as_bytes()),
            Reply::CutOff(data) => {
                stream.write_all(&[head(200, data.len()).as_bytes(), &data[..data.len() / 2]].concat())
            }
            Reply::Stuck(data) => {
                let sent = stream.write_all(&[head(200, data.len()).as_bytes(), &data[..data.len() / 2]].concat());
                thread::sleep(Duration::from_secs(60));
                sent
            }
            Reply::Slow(data) => {
                let _ = stream.write_all(head(200, data.len()).as_bytes());
                {
                    let mut busy = self.busy.lock().unwrap();
                    busy.0 += 1;
                    busy.1 = busy.1.max(busy.0);
                }
                let parts = data.chunks(data.len() / 10 + 1);
                let last = parts.len() - 1;
                parts.enumerate().try_for_each(|(n, part)| {
                    thread::sleep(Duration::from_millis(60));
                    // Before the other side can have all of it.
                    if n == last {
                        self.busy.lock().unwrap().0 -= 1;
                    }
                    stream.write_all(part)
                })
            }
        };
    }
}

/// The shape recorded from the real answer on December 22, with made-up numbers. Numbers come as text.
pub fn user(threads: u32, used: u32, most: u32) -> Vec<u8> {
    format!(
        r#"{{"header":{{"APIversion":"2.0","success":"true","error":""}},"response":{{"ssuser":{{"id":"someone","maxthreads":"{threads}",
        "maxdownloadspeed":"128","requeststoday":"{used}","requestskotoday":"0","maxrequestspermin":"3072","maxrequestsperday":"{most}","maxrequestskoperday":"1000"}}}}}}"#
    )
    .into_bytes()
}

/// Everything the site has of a game: kind, region and checksum of each file.
pub fn game_facts(files: &[(&str, &str, String)]) -> Vec<u8> {
    let medias: Vec<String> = (files.iter())
        .map(|(kind, region, sha1)| {
            let sha1 = sha1.to_uppercase();
            format!(r#"{{"type":"{kind}","region":"{region}","sha1":"{sha1}","format":"png"}}"#)
        })
        .collect();
    format!(r#"{{"response":{{"jeu":{{"id":"11","medias":[{}]}}}}}}"#, medias.join(",")).into_bytes()
}
