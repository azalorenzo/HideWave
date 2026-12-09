use std::{borrow::Cow, fmt, io};

#[path = "../locales/en.rs"]
mod english;
#[path = "../locales/es.rs"]
mod spanish;

/// Select an embedded translation by key. Both languages and any formatting
/// arguments are checked when compiling the caller.
#[macro_export]
macro_rules! tr {
    ($language:expr, $group:ident.$key:ident $(,)?) => {
        match $language {
            $crate::messages::Language::Spanish => $crate::__hidewave_es!($group.$key),
            $crate::messages::Language::English => $crate::__hidewave_en!($group.$key),
        }
    };
    ($language:expr, $group:ident.$key:ident, $($arg:ident = $value:expr),+ $(,)?) => {
        match $language {
            $crate::messages::Language::Spanish => {
                format!($crate::__hidewave_es!($group.$key), $($arg = $value),+)
            }
            $crate::messages::Language::English => {
                format!($crate::__hidewave_en!($group.$key), $($arg = $value),+)
            }
        }
    };
}

/// Build a message that can be displayed in either language.
#[macro_export]
macro_rules! localized {
    ($group:ident.$key:ident $(, $arg:ident = $value:expr)* $(,)?) => {
        $crate::messages::Message::new(
            $crate::tr!($crate::messages::Language::Spanish, $group.$key $(, $arg = $value)*),
            $crate::tr!($crate::messages::Language::English, $group.$key $(, $arg = $value)*),
        )
    };
}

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

    pub fn map_text(&self, format: impl Fn(Language, &str) -> String) -> Self {
        Self {
            spanish: format(Language::Spanish, &self.spanish).into(),
            english: format(Language::English, &self.english).into(),
            authentication_failure: self.authentication_failure,
        }
    }

    pub(crate) fn authentication_error(mut self) -> io::Error {
        self.authentication_failure = true;
        self.error(io::ErrorKind::InvalidData)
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
