use laravel::time::civil::Date;
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;
use url::Url;

use crate::gate;

pub const TITLE_MAX_CHARS: usize = 200;
pub const OUTCOME_MAX_CHARS: usize = 300;
pub const COMMENT_MAX_CHARS: usize = 4_000;
pub const REASON_MAX_CHARS: usize = 500;
pub const QUESTION_MAX_CHARS: usize = 1_000;
pub const URL_MAX_CHARS: usize = 2_048;
pub const LINK_TITLE_MAX_CHARS: usize = 200;
pub const LINKS_MAX: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Blank(&'static str),
    TooLong(&'static str, usize),
    NotOneLine(&'static str),
    ForbiddenCharacters(&'static str),
    BadUrl,
    BadDate,
    TooManyLinks,
}

impl Problem {
    pub fn explanation(&self) -> String {
        match self {
            Self::Blank(field) => format!("Give {field} some text."),
            Self::TooLong(field, max) => format!("Keep {field} to {max} characters or fewer."),
            Self::NotOneLine(field) => {
                format!("Keep {field} on one line, without control or text-direction characters.")
            }
            Self::ForbiddenCharacters(field) => {
                format!("{field} can't contain control characters other than tabs and line breaks.")
            }
            Self::BadUrl => format!("Each link needs an http or https url of up to {URL_MAX_CHARS} characters."),
            Self::BadDate => "Give due_on as a date like 2026-12-18.".to_owned(),
            Self::TooManyLinks => format!("Add at most {LINKS_MAX} links in one call."),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line(String);

impl Line {
    pub fn parse(raw: &str, field: &'static str, max_chars: usize) -> Result<Self, Problem> {
        let composed: String = raw.nfc().collect();
        let trimmed = composed.trim();
        if trimmed.is_empty() {
            return Err(Problem::Blank(field));
        }
        if trimmed
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') || gate::is_bidi_control(ch))
        {
            return Err(Problem::NotOneLine(field));
        }
        if trimmed.chars().count() > max_chars {
            return Err(Problem::TooLong(field, max_chars));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn title(raw: &str) -> Result<Self, Problem> {
        Self::parse(raw, "title", TITLE_MAX_CHARS)
    }

    pub fn outcome(raw: &str) -> Result<Self, Problem> {
        Self::parse(raw, "outcome", OUTCOME_MAX_CHARS)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraphs(String);

impl Paragraphs {
    pub fn parse(raw: &str, field: &'static str, max_chars: usize) -> Result<Self, Problem> {
        if raw.len() > max_chars * 4 {
            return Err(Problem::TooLong(field, max_chars));
        }
        let composed: String = raw.replace("\r\n", "\n").replace('\r', "\n").nfc().collect();
        let trimmed = composed.trim();
        if trimmed.is_empty() {
            return Err(Problem::Blank(field));
        }
        if trimmed
            .chars()
            .any(|ch| (ch.is_control() && ch != '\n' && ch != '\t') || matches!(ch, '\u{2028}' | '\u{2029}'))
        {
            return Err(Problem::ForbiddenCharacters(field));
        }
        if trimmed.chars().count() > max_chars {
            return Err(Problem::TooLong(field, max_chars));
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn comment(raw: &str) -> Result<Self, Problem> {
        Self::parse(raw, "body", COMMENT_MAX_CHARS)
    }

    pub fn reason(raw: &str) -> Result<Self, Problem> {
        Self::parse(raw, "reason", REASON_MAX_CHARS)
    }

    pub fn question(raw: &str) -> Result<Self, Problem> {
        Self::parse(raw, "question", QUESTION_MAX_CHARS)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    ToDo,
    InProgress,
    WaitingOnYou,
    Done,
    Dropped,
}

impl Status {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ToDo => "to_do",
            Self::InProgress => "in_progress",
            Self::WaitingOnYou => "waiting_on_you",
            Self::Done => "done",
            Self::Dropped => "dropped",
        }
    }

    pub fn of(stored: &str) -> Option<Self> {
        [
            Self::ToDo,
            Self::InProgress,
            Self::WaitingOnYou,
            Self::Done,
            Self::Dropped,
        ]
        .into_iter()
        .find(|status| status.as_str() == stored)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::ToDo => "To do",
            Self::InProgress => "In progress",
            Self::WaitingOnYou => "Waiting on you",
            Self::Done => "Done",
            Self::Dropped => "Dropped",
        }
    }

    pub const fn is_closed(self) -> bool {
        matches!(self, Self::Done | Self::Dropped)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    PullRequest,
    Issue,
    Ticket,
    Thread,
    Other,
}

impl LinkKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PullRequest => "pull_request",
            Self::Issue => "issue",
            Self::Ticket => "ticket",
            Self::Thread => "thread",
            Self::Other => "other",
        }
    }

    pub fn of(stored: &str) -> Option<Self> {
        [Self::PullRequest, Self::Issue, Self::Ticket, Self::Thread, Self::Other]
            .into_iter()
            .find(|kind| kind.as_str() == stored)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: LinkKind,
    pub url: String,
    pub title: Line,
}

impl Link {
    pub fn parse(kind: LinkKind, url: &str, title: &str) -> Result<Self, Problem> {
        let url = url.trim();
        let parsed = Url::parse(url).map_err(|_| Problem::BadUrl)?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none_or(str::is_empty)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err(Problem::BadUrl);
        }
        let url = parsed.to_string();
        if url.chars().count() > URL_MAX_CHARS {
            return Err(Problem::BadUrl);
        }
        Ok(Self {
            kind,
            url,
            title: Line::parse(title, "each link's title", LINK_TITLE_MAX_CHARS)?,
        })
    }
}

pub fn due_on(raw: &str) -> Result<Date, Problem> {
    let raw = raw.trim();
    let well_formed = raw.len() == 10
        && raw.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if !well_formed {
        return Err(Problem::BadDate);
    }
    raw.parse::<Date>().map_err(|_| Problem::BadDate)
}
