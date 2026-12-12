/// A MIL-STD-2525 type string such as `a-f-G-U-C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CotType<'a>(pub &'a str);

/// Second field of a type string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Affiliation {
    Pending,
    Unknown,
    AssumedFriend,
    Friend,
    Neutral,
    Suspect,
    Hostile,
    Joker,
    Faker,
    None,
    Other,
}

/// Third field of a type string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Space,
    Air,
    Ground,
    Surface,
    Subsurface,
    Other,
    Sof,
}

impl<'a> CotType<'a> {
    #[must_use]
    pub fn atom(self) -> bool {
        self.0.starts_with("a-")
    }

    #[must_use]
    pub fn affiliation(self) -> Option<Affiliation> {
        Some(match self.0.split('-').nth(1)?.bytes().next()? {
            b'p' => Affiliation::Pending,
            b'u' => Affiliation::Unknown,
            b'a' => Affiliation::AssumedFriend,
            b'f' => Affiliation::Friend,
            b'n' => Affiliation::Neutral,
            b's' => Affiliation::Suspect,
            b'h' => Affiliation::Hostile,
            b'j' => Affiliation::Joker,
            b'k' => Affiliation::Faker,
            b'o' => Affiliation::None,
            b'x' => Affiliation::Other,
            _ => return None,
        })
    }

    #[must_use]
    pub fn dimension(self) -> Option<Dimension> {
        Some(match self.0.split('-').nth(2)?.bytes().next()? {
            b'P' => Dimension::Space,
            b'A' => Dimension::Air,
            b'G' => Dimension::Ground,
            b'S' => Dimension::Surface,
            b'U' => Dimension::Subsurface,
            b'X' => Dimension::Other,
            b'F' => Dimension::Sof,
            _ => return None,
        })
    }

    /// Everything after the dimension character, or empty when none remains.
    #[must_use]
    pub fn function(self) -> &'a str {
        let mut fields = self.0.splitn(3, '-');
        let (Some(_), Some(_), Some(rest)) = (fields.next(), fields.next(), fields.next()) else {
            return "";
        };
        let tail = rest.get(1..).unwrap_or("");
        tail.strip_prefix('-').unwrap_or(tail)
    }

    #[must_use]
    pub fn is_ping(self) -> bool {
        self.0 == "t-x-c-t"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_atak_self_marker() {
        let kind = CotType("a-f-G-U-C");
        assert!(kind.atom());
        assert_eq!(kind.affiliation(), Some(Affiliation::Friend));
        assert_eq!(kind.dimension(), Some(Dimension::Ground));
        assert_eq!(kind.function(), "U-C");
        assert!(!kind.is_ping());
    }

    #[test]
    fn parses_hostile_air() {
        let kind = CotType("a-h-A");
        assert_eq!(kind.affiliation(), Some(Affiliation::Hostile));
        assert_eq!(kind.dimension(), Some(Dimension::Air));
        assert_eq!(kind.function(), "");
    }

    #[test]
    fn rejects_unknown_fields() {
        assert_eq!(CotType("b-t-f").affiliation(), None);
        assert_eq!(CotType("a-z-Q").affiliation(), None);
        assert_eq!(CotType("a-f-Q").dimension(), None);
        assert!(!CotType("b-t-f").atom());
    }

    #[test]
    fn recognizes_ping() {
        assert!(CotType("t-x-c-t").is_ping());
        assert!(!CotType("a-f-G").is_ping());
    }
}
