use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::gate;

pub const TITLE_MAX_CHARS: usize = 200;
pub const BODY_MAX_CHARS: usize = 50_000;
pub const TAG_MAX_CHARS: usize = 32;
pub const TAGS_MAX: usize = 16;
pub const QUERY_MAX_CHARS: usize = 200;
pub const TERMS_MAX: usize = 8;
pub const TAG_FILTERS_MAX: usize = 4;
pub const LIMIT_MAX: u64 = 50;
pub const LIMIT_DEFAULT: u64 = 20;
pub const EXCERPT_CHARS: usize = 160;
const EXCERPT_LEAD_CHARS: usize = 40;
const LIKE_ESCAPE: char = '!';

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    TitleBlank,
    TitleTooLong,
    TitleForbiddenCharacters,
    BodyTooLong,
    BodyForbiddenCharacters,
    TagMalformed(String),
    TooManyTags,
    QueryBlank,
    QueryTooLong,
    TooManyTerms,
    TooManyTagFilters,
}

impl Problem {
    pub fn explanation(&self) -> String {
        match self {
            Self::TitleBlank => "Give the note a non-blank title.".to_owned(),
            Self::TitleTooLong => format!("Keep the title to {TITLE_MAX_CHARS} characters or fewer."),
            Self::TitleForbiddenCharacters => {
                "Keep the title on one line, without control or text-direction characters.".to_owned()
            }
            Self::BodyTooLong => format!("Keep the body to {BODY_MAX_CHARS} characters or fewer."),
            Self::BodyForbiddenCharacters => {
                "The body can't contain control characters other than tabs and line breaks.".to_owned()
            }
            Self::TagMalformed(tag) => format!(
                "Tag `{tag}` isn't valid: use 1 to {TAG_MAX_CHARS} letters, digits, hyphens, or underscores, with no spaces."
            ),
            Self::TooManyTags => format!("Use at most {TAGS_MAX} tags."),
            Self::QueryBlank => "Leave query out, or give it at least one word.".to_owned(),
            Self::QueryTooLong => format!("Keep query to {QUERY_MAX_CHARS} characters or fewer."),
            Self::TooManyTerms => format!("Use at most {TERMS_MAX} words or quoted phrases in query."),
            Self::TooManyTagFilters => format!("Filter by at most {TAG_FILTERS_MAX} tags."),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title(String);

impl Title {
    pub fn parse(raw: &str) -> Result<Self, Problem> {
        let composed: String = raw.nfc().collect();
        let trimmed = composed.trim();
        if trimmed.is_empty() {
            return Err(Problem::TitleBlank);
        }
        if trimmed
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') || gate::is_bidi_control(ch))
        {
            return Err(Problem::TitleForbiddenCharacters);
        }
        if trimmed.chars().count() > TITLE_MAX_CHARS {
            return Err(Problem::TitleTooLong);
        }

        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Body(String);

impl Body {
    pub fn parse(raw: &str) -> Result<Self, Problem> {
        if raw.len() > BODY_MAX_CHARS * 4 {
            return Err(Problem::BodyTooLong);
        }
        let composed: String = raw.replace("\r\n", "\n").replace('\r', "\n").nfc().collect();
        if composed
            .chars()
            .any(|ch| (('\u{0000}'..='\u{001F}').contains(&ch) && ch != '\n' && ch != '\t') || ch == '\u{007F}')
        {
            return Err(Problem::BodyForbiddenCharacters);
        }
        if composed.chars().count() > BODY_MAX_CHARS {
            return Err(Problem::BodyTooLong);
        }

        Ok(Self(composed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tag(String);

impl Tag {
    pub fn parse(raw: &str) -> Result<Self, Problem> {
        let composed: String = raw.trim().nfc().collect::<String>().to_lowercase().nfc().collect();
        let length = composed.chars().count();
        let well_formed = (1..=TAG_MAX_CHARS).contains(&length) && TAG_PATTERN.is_match(&composed);
        if !well_formed {
            return Err(Problem::TagMalformed(raw.chars().take(TAG_MAX_CHARS * 2).collect()));
        }

        Ok(Self(composed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(Vec<Tag>);

impl Tags {
    pub fn parse<S: AsRef<str>>(raw: &[S]) -> Result<Self, Problem> {
        if raw.len() > TAGS_MAX {
            return Err(Problem::TooManyTags);
        }
        let mut tags = raw
            .iter()
            .map(|tag| Tag::parse(tag.as_ref()))
            .collect::<Result<Vec<_>, _>>()?;
        tags.sort();
        tags.dedup();

        Ok(Self(tags))
    }

    pub fn filters<S: AsRef<str>>(raw: &[S]) -> Result<Self, Problem> {
        if raw.len() > TAG_FILTERS_MAX {
            return Err(Problem::TooManyTagFilters);
        }
        Self::parse(raw)
    }

    pub fn as_slice(&self) -> &[Tag] {
        &self.0
    }

    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|tag| tag.0.clone()).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Word,
    Phrase,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    folded: String,
    kind: Kind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    terms: Vec<Term>,
    original: String,
}

impl Terms {
    pub fn parse(raw: &str) -> Result<Self, Problem> {
        if raw.chars().count() > QUERY_MAX_CHARS {
            return Err(Problem::QueryTooLong);
        }
        let terms = tokenize(raw);
        if terms.is_empty() {
            return Err(Problem::QueryBlank);
        }
        if terms.len() > TERMS_MAX {
            return Err(Problem::TooManyTerms);
        }

        Ok(Self {
            terms,
            original: collapsed(raw),
        })
    }

    pub fn within_limits(raw: &str) -> Self {
        let bounded: String = raw.chars().take(QUERY_MAX_CHARS).collect();
        Self {
            terms: tokenize(&bounded).into_iter().take(TERMS_MAX).collect(),
            original: collapsed(&bounded),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn has_words(&self) -> bool {
        self.terms.iter().any(|term| term.kind == Kind::Word)
    }

    pub fn original(&self) -> &str {
        &self.original
    }

    pub fn words(&self) -> Vec<&str> {
        self.of_kind(Kind::Word)
    }

    pub fn patterns(&self) -> Vec<String> {
        self.terms.iter().map(|term| like_pattern(&term.folded)).collect()
    }

    pub fn folded(&self) -> Vec<&str> {
        self.terms.iter().map(|term| term.folded.as_str()).collect()
    }

    pub fn word_patterns(&self) -> Vec<String> {
        self.of_kind(Kind::Word).into_iter().map(like_pattern).collect()
    }

    pub fn phrase_patterns(&self) -> Vec<String> {
        self.of_kind(Kind::Phrase).into_iter().map(like_pattern).collect()
    }

    fn of_kind(&self, kind: Kind) -> Vec<&str> {
        self.terms
            .iter()
            .filter(|term| term.kind == kind)
            .map(|term| term.folded.as_str())
            .collect()
    }
}

pub fn fold(text: &str) -> String {
    text.nfkd()
        .filter(|ch| !is_combining_mark(*ch))
        .collect::<String>()
        .to_lowercase()
}

pub fn search_key(title: &str, body: &str) -> String {
    format!("{}\n{}", folded_words(title), folded_words(body))
}

pub fn excerpt(body: &str, terms: &Terms) -> String {
    excerpt_with_passage(body, terms, None)
}

pub fn excerpt_with_passage(body: &str, terms: &Terms, passage_start: Option<usize>) -> String {
    if !terms.is_empty() {
        let plain: Vec<char> = plain_text(body).chars().collect();
        if let Some(at) = first_match(&plain, terms) {
            return windowed(&plain, lead_start(&plain, at));
        }
    }

    if let Some(char_offset) = passage_start.filter(|offset| *offset > 0)
        && let Some(shown) = passage(body, char_offset)
    {
        return shown;
    }

    let leading: Vec<char> = plain_text_within(body, EXCERPT_CHARS + 1).chars().collect();
    windowed(&leading, 0)
}

fn first_match(plain: &[char], terms: &Terms) -> Option<usize> {
    let (folded, origins) = folded_with_origins(plain);
    terms
        .terms
        .iter()
        .filter_map(|term| folded.find(term.folded.as_str()))
        .min()
        .and_then(|byte| origins.get(byte).copied())
}

fn lead_start(plain: &[char], at: usize) -> usize {
    if at <= EXCERPT_LEAD_CHARS {
        return 0;
    }
    let mut start = at - EXCERPT_LEAD_CHARS;
    while start < at && !plain[start - 1].is_whitespace() {
        start += 1;
    }
    start
}

fn passage(body: &str, char_offset: usize) -> Option<String> {
    let slice: String = body.chars().skip(char_offset).take(EXCERPT_CHARS * 4).collect();
    let passage_plain: Vec<char> = plain_text(&slice).chars().collect();
    if passage_plain.is_empty() {
        return None;
    }
    let end = EXCERPT_CHARS.min(passage_plain.len());
    let window: String = passage_plain[..end].iter().collect();
    let mut shown = String::from("…");
    shown.push_str(window.trim());
    if end < passage_plain.len() || body.chars().count() > char_offset + EXCERPT_CHARS * 4 {
        shown.push('…');
    }
    Some(shown)
}

fn windowed(plain: &[char], start: usize) -> String {
    let end = (start + EXCERPT_CHARS).min(plain.len());
    let window: String = plain[start..end].iter().collect();

    let mut shown = String::new();
    if start > 0 {
        shown.push('…');
    }
    shown.push_str(window.trim());
    if end < plain.len() {
        shown.push('…');
    }
    shown
}

fn tokenize(raw: &str) -> Vec<Term> {
    let mut terms = Vec::new();
    let mut rest = raw;
    while let Some(start) = rest.find(|ch: char| !ch.is_whitespace()) {
        rest = &rest[start..];
        let (term, remainder, kind) = match rest.strip_prefix('"') {
            Some(quoted) => match quoted.find('"') {
                Some(close) => (&quoted[..close], &quoted[close + 1..], Kind::Phrase),
                None => (quoted, "", Kind::Phrase),
            },
            None => {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                (&rest[..end], &rest[end..], Kind::Word)
            }
        };
        let folded = folded_words(term);
        if !folded.is_empty() {
            terms.push(Term { folded, kind });
        }
        rest = remainder;
    }
    terms
}

fn collapsed(raw: &str) -> String {
    raw.nfc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn folded_words(text: &str) -> String {
    fold(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn like_pattern(term: &str) -> String {
    let mut pattern = String::with_capacity(term.len() + 2);
    pattern.push('%');
    for ch in term.chars() {
        if matches!(ch, '%' | '_') || ch == LIKE_ESCAPE {
            pattern.push(LIKE_ESCAPE);
        }
        pattern.push(ch);
    }
    pattern.push('%');
    pattern
}

static TAG_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{L}\p{Nd}_-]+$").expect("tag pattern compiles"));
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(```|~~~)").expect("fence pattern compiles"));
static BLOCK_MARKER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(#{1,6}\s+|>\s?|[-*+]\s+\[[ xX]\]\s+|[-*+]\s+|\d+[.)]\s+)*")
        .expect("block marker pattern compiles")
});
static INLINE_MARK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"!?\[([^\]]*)\]\([^)]*\)|\*\*|__|~~|`|\*").expect("inline mark pattern compiles"));

fn plain_text(body: &str) -> String {
    plain_text_within(body, usize::MAX)
}

fn plain_text_within(body: &str, min_chars: usize) -> String {
    let mut plain = String::new();
    let mut chars = 0;
    for line in body.lines().filter(|line| !FENCE.is_match(line)) {
        let unmarked = BLOCK_MARKER.replace(line, "");
        let unstyled = INLINE_MARK.replace_all(&unmarked, "$1");
        for word in unstyled.split_whitespace() {
            if chars >= min_chars {
                return plain;
            }
            if !plain.is_empty() {
                plain.push(' ');
                chars += 1;
            }
            plain.push_str(word);
            chars += word.chars().count();
        }
    }
    plain
}

fn folded_with_origins(chars: &[char]) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(chars.len());
    let mut origins = Vec::with_capacity(chars.len());
    let mut encoded = [0_u8; 4];
    for (index, ch) in chars.iter().enumerate() {
        folded.extend(
            ch.encode_utf8(&mut encoded)
                .nfkd()
                .filter(|piece| !is_combining_mark(*piece))
                .flat_map(char::to_lowercase),
        );
        origins.resize(folded.len(), index);
    }
    (folded, origins)
}
