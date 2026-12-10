use unicode_normalization::UnicodeNormalization;

use crate::gate;

pub const NAME_MAX_CHARS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    display: String,
    key: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameProblem {
    Blank,
    TooLong,
    ForbiddenCharacters,
}

impl NameProblem {
    pub fn explanation(self, named: &str) -> String {
        match self {
            Self::Blank => format!("Enter a name for this {named}."),
            Self::TooLong => format!("Use {NAME_MAX_CHARS} characters or fewer."),
            Self::ForbiddenCharacters => "Use letters, numbers, spaces, and punctuation only.".to_owned(),
        }
    }
}

impl Name {
    pub fn parse(raw: &str) -> Result<Self, NameProblem> {
        let composed: String = raw.nfc().collect();
        if composed
            .chars()
            .any(|ch| gate::is_bidi_control(ch) || (ch.is_control() && !ch.is_whitespace()))
        {
            return Err(NameProblem::ForbiddenCharacters);
        }

        let display = composed.split_whitespace().collect::<Vec<_>>().join(" ");
        if display.is_empty() {
            return Err(NameProblem::Blank);
        }
        if display.chars().count() > NAME_MAX_CHARS {
            return Err(NameProblem::TooLong);
        }

        let key = display.to_lowercase().nfc().collect();
        Ok(Self { display, key })
    }

    pub fn as_str(&self) -> &str {
        &self.display
    }

    pub fn key(&self) -> &str {
        &self.key
    }
}
