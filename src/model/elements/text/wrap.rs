use super::metrics::measure_text_width;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::ops::Deref;
use std::sync::Arc;

/// UTF-8 text stored at exactly the length of its content, reference-counted
/// so cloning elements for undo snapshots or drag origins never copies text bytes
/// while keeping `Scene` `Send + Sync`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineText(Arc<str>);

impl InlineText {
    pub(super) fn new(text: &str) -> Self {
        Self(Arc::from(text))
    }

    pub(super) fn set(&mut self, text: &str) {
        self.0 = Arc::from(text);
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for InlineText {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PartialEq<str> for InlineText {
    fn eq(&self, other: &str) -> bool {
        &**self == other
    }
}

impl PartialEq<String> for InlineText {
    fn eq(&self, other: &String) -> bool {
        &**self == other
    }
}

impl Serialize for InlineText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self)
    }
}

impl<'de> Deserialize<'de> for InlineText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| Self(Arc::from(text)))
    }
}

/// Text content plus the lines it is displayed as.
///
/// `raw` holds the actual content (including any hard `\n` breaks the user
/// typed). `lines` holds what is rendered as one `<tspan>` per entry: the hard
/// breaks, plus any soft breaks introduced by side-resize word wrapping.
///
/// Embedded labels keep only `raw`: their wrap depends on the host geometry,
/// so they derive display lines on every layout instead of storing a second
/// copy of the text (see [`WrappedText::raw_only`]).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WrappedText {
    /// Raw text with hard line breaks (from user Enter presses).
    pub raw: InlineText,
    /// Display lines: hard breaks plus soft word-wrap breaks, one per `<tspan>`.
    pub lines: Arc<[Box<str>]>,
}

impl WrappedText {
    /// Build a new `WrappedText` from raw content.
    pub fn new(raw: &str) -> Self {
        WrappedText {
            raw: InlineText::new(raw),
            lines: Arc::from(Self::split_lines(raw)),
        }
    }

    /// Build a `WrappedText` without the derived display lines.
    ///
    /// Embedded labels wrap against their host geometry on every render, so
    /// their `lines` copy would only duplicate the raw text in memory (and in
    /// `.skea` files). They keep `raw` only.
    pub fn raw_only(raw: &str) -> Self {
        WrappedText {
            raw: InlineText::new(raw),
            lines: Arc::from([]),
        }
    }

    /// Replace the raw content and re-split the lines.
    pub fn set_raw(&mut self, raw: &str) {
        self.raw.set(raw);
        self.lines = Arc::from(Self::split_lines(raw));
    }

    /// Replace the raw content without deriving display lines (see
    /// [`WrappedText::raw_only`]).
    pub fn set_raw_only(&mut self, raw: &str) {
        self.raw.set(raw);
        self.lines = Arc::from([]);
    }

    fn split_lines(raw: &str) -> Vec<Box<str>> {
        raw.split('\n').map(Box::<str>::from).collect()
    }

    /// Recompute the display lines from `raw`. With a positive `max_width`
    /// (world units) whole words are pushed to a new soft line when they do
    /// not fit; hard `\n` breaks are always respected. A `max_width <= 0`
    /// disables wrapping and leaves one line per hard break.
    pub fn rebuild(&mut self, max_width: f64, font_size: f64, font_family: &str) {
        if max_width <= 0.0 {
            self.lines = Arc::from(Self::split_lines(&self.raw));
        } else {
            self.lines = Arc::from(
                self.raw
                    .split('\n')
                    .flat_map(|line| soft_wrap_line(line, max_width, font_size, font_family))
                    .map(String::into_boxed_str)
                    .collect::<Vec<_>>(),
            );
        }
    }
}

/// Width (world units) of the widest single word in `raw` at `font_size`.
pub fn longest_word_width(raw: &str, font_size: f64, font_family: &str) -> f64 {
    raw.split_whitespace()
        .map(|w| measure_text_width(w, font_size, font_family))
        .fold(0.0, f64::max)
}

/// Width (world units) of the widest hard line in `raw` at `font_size`,
/// i.e. the natural (unwrapped) width of the text.
pub(crate) fn natural_line_width(raw: &str, font_size: f64, font_family: &str) -> f64 {
    raw.split('\n')
        .map(|l| measure_text_width(l, font_size, font_family))
        .fold(0.0, f64::max)
}

/// Greedy word wrapping. Words are moved whole onto the next soft line when
/// they do not fit, so a word is never split. Empty input yields one empty line.
pub(super) fn soft_wrap_line(
    line: &str,
    max_width: f64,
    font_size: f64,
    font_family: &str,
) -> Vec<String> {
    let space_w = measure_text_width(" ", font_size, font_family);
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0;
    for word in line.split_whitespace() {
        let word_w = measure_text_width(word, font_size, font_family);
        let gap = if cur.is_empty() { 0.0 } else { space_w };
        if cur_w + gap + word_w <= max_width || cur.is_empty() {
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
            cur_w += gap + word_w;
        } else {
            out.push(std::mem::take(&mut cur));
            cur.push_str(word);
            cur_w = word_w;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}
