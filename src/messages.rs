use std::{borrow::Cow, fmt, io};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Spanish,
    English,
}

impl Language {
    pub fn text<T>(self, spanish: T, english: T) -> T {
        match self {
            Self::Spanish => spanish,
            Self::English => english,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Message {
    spanish: Cow<'static, str>,
    english: Cow<'static, str>,
    authentication_failure: bool,
}

impl Message {
    pub fn new(
        spanish: impl Into<Cow<'static, str>>,
        english: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            spanish: spanish.into(),
            english: english.into(),
            authentication_failure: false,
        }
    }

    pub fn text(&self, lang: Language) -> &str {
        lang.text(&*self.spanish, &*self.english)
    }

    pub(crate) fn authentication_error(spanish: &'static str, english: &'static str) -> io::Error {
        let mut message = Self::new(spanish, english);
        message.authentication_failure = true;
        message.error(io::ErrorKind::InvalidData)
    }

    pub fn is_authentication_failure(&self) -> bool {
        self.authentication_failure
    }

    pub fn error(self, kind: io::ErrorKind) -> io::Error {
        io::Error::new(kind, self)
    }

    pub fn from_error(error: io::Error) -> Self {
        match error.downcast::<Self>() {
            Ok(message) => message,
            Err(error) => {
                let text = error.to_string();
                Self::new(text.clone(), text)
            }
        }
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text(Language::Spanish))
    }
}

impl std::error::Error for Message {}
