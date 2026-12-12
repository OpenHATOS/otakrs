use std::fmt;

/// Failure to parse or construct a `CoT` value.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CotError {
    Xml(String),
    MissingAttr(&'static str),
    BadNumber { attr: &'static str, value: String },
    BadTime(String),
    TooLarge,
}

impl fmt::Display for CotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xml(message) => write!(f, "invalid CoT XML: {message}"),
            Self::MissingAttr(name) => write!(f, "missing CoT attribute or element: {name}"),
            Self::BadNumber { attr, value } => write!(f, "invalid number for {attr}: {value}"),
            Self::BadTime(field) => write!(f, "invalid or out-of-range time: {field}"),
            Self::TooLarge => f.write_str("CoT input exceeds the size limit"),
        }
    }
}

impl std::error::Error for CotError {}
