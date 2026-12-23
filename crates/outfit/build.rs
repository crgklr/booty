//! Booty's own ScreenScraper login comes from outside when a release is built. It goes into the program scrambled, with
//! another key each time, so that a search through the file does not find it.

use std::{
    env, fs,
    hash::{BuildHasher, RandomState},
    path::Path,
};

include!("src/scramble.rs");

fn main() {
    println!("cargo::rerun-if-changed=src/scramble.rs");
    let given = |name: &str| {
        println!("cargo::rerun-if-env-changed={name}");
        env::var(name).ok().filter(|word| !word.is_empty())
    };
    let login = given("BOOTY_SS_DEVID").zip(given("BOOTY_SS_DEVPASSWORD")).map(|(id, password)| {
        let key = RandomState::new().hash_one(0);
        (key, scramble(key, id.as_bytes()), scramble(!key, password.as_bytes()))
    });
    let code = match login {
        Some((key, id, password)) => format!("Some(({key}, &{id:?}, &{password:?}))"),
        None => "None".into(),
    };
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("login.rs"), code).unwrap();
}
