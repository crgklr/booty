use std::fmt;

/// A person's own ScreenScraper login. Nothing here prints or keeps the password: the window holds it in the system's keychain.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub(crate) name: String,
    pub(crate) password: String,
}

impl Login {
    pub fn new(name: impl Into<String>, password: impl Into<String>) -> Self {
        Self { name: name.into().trim().to_owned(), password: password.into() }
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Login(hidden)")
    }
}
