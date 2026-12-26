//! Voice Snippets (macros) matching and expansion.
//!
//! Ported from `reference/Sources/AppState.swift` (`VoiceMacro` / `findMatchingMacro`)
//! and extended with optional word-boundary `InlinePhrase` expansion.
//!
//! Privacy invariant: `Debug` implementations redact snippet replacement text so
//! personal emails, addresses, or templates never leak into logs.

use std::cmp::Reverse;
use std::fmt;

use regex::Regex;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

/// Controls how a `VoiceSnippet` matches a raw transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SnippetMatchMode {
    /// Matches only when the entire dictated utterance equals the normalized trigger (default).
    #[default]
    ExactUtterance,
    /// Expands occurrences of the trigger phrase inside longer sentences at word boundaries.
    InlinePhrase,
}

/// A saved voice shortcut phrase that expands into verbatim replacement text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSnippet {
    #[serde(default)]
    pub id: String,
    pub trigger: String,
    #[serde(alias = "expansion")]
    pub replacement: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub match_mode: SnippetMatchMode,
}

impl VoiceSnippet {
    #[must_use]
    pub fn new(trigger: impl Into<String>, replacement: impl Into<String>) -> Self {
        let trigger = trigger.into();
        let id = normalize_snippet_trigger(&trigger).replace(' ', "-");
        Self {
            id,
            trigger,
            replacement: replacement.into(),
            enabled: true,
            match_mode: SnippetMatchMode::ExactUtterance,
        }
    }

    #[must_use]
    pub fn inline(trigger: impl Into<String>, replacement: impl Into<String>) -> Self {
        let mut snippet = Self::new(trigger, replacement);
        snippet.match_mode = SnippetMatchMode::InlinePhrase;
        snippet
    }
}

impl fmt::Debug for VoiceSnippet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceSnippet")
            .field("id", &self.id)
            .field("trigger", &self.trigger)
            .field("replacement_len", &self.replacement.len())
            .field("enabled", &self.enabled)
            .field("match_mode", &self.match_mode)
            .finish()
    }
}

/// Result of applying saved `VoiceSnippet` rules to a raw transcript.
#[derive(Clone, PartialEq, Eq)]
pub enum SnippetExpansion {
    /// Entire utterance matched an `ExactUtterance` snippet; bypass LLM cleanup.
    ExactMatch(String),
    /// One or more `InlinePhrase` snippets expanded within a longer utterance.
    InlineExpanded(String),
    /// No enabled snippet matched.
    NoMatch,
}

impl fmt::Debug for SnippetExpansion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExactMatch(text) => write!(f, "ExactMatch([REDACTED; {} bytes])", text.len()),
            Self::InlineExpanded(text) => {
                write!(f, "InlineExpanded([REDACTED; {} bytes])", text.len())
            }
            Self::NoMatch => f.write_str("NoMatch"),
        }
    }
}

fn is_outer_punctuation(c: char) -> bool {
    c.is_ascii_punctuation()
        || matches!(
            c,
            '¡' | '¿'
                | '«'
                | '»'
                | '—'
                | '–'
                | '…'
                | '‘'
                | '’'
                | '“'
                | '”'
                | '„'
                | '‚'
                | '。'
                | '，'
                | '！'
                | '？'
                | '：'
                | '；'
                | '、'
                | '।'
        )
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Normalizes a trigger or utterance for snippet matching:
/// lowercases, collapses internal whitespace, and strips leading/trailing punctuation.
#[must_use]
pub fn normalize_snippet_trigger(input: &str) -> String {
    let lowered = input.to_lowercase();
    let trimmed = lowered.trim_matches(|c: char| c.is_whitespace() || is_outer_punctuation(c));
    if trimmed.is_empty() {
        return String::new();
    }
    let collapsed = trimmed.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .trim_matches(|c: char| c.is_whitespace() || is_outer_punctuation(c))
        .to_owned()
}

/// Finds the first enabled `ExactUtterance` snippet matching `transcript`.
#[must_use]
pub fn find_matching_snippet<'a>(
    transcript: &str,
    snippets: &'a [VoiceSnippet],
) -> Option<&'a VoiceSnippet> {
    let normalized_transcript = normalize_snippet_trigger(transcript);
    if normalized_transcript.is_empty() {
        return None;
    }
    snippets.iter().find(|snippet| {
        if !snippet.enabled || snippet.match_mode != SnippetMatchMode::ExactUtterance {
            return false;
        }
        let normalized_trigger = normalize_snippet_trigger(&snippet.trigger);
        !normalized_trigger.is_empty() && normalized_trigger == normalized_transcript
    })
}

struct CompiledInlineSnippet<'a> {
    regex: Regex,
    replacement: &'a str,
    trigger_char_len: usize,
    original_index: usize,
}

fn compile_inline_snippets(snippets: &[VoiceSnippet]) -> Vec<CompiledInlineSnippet<'_>> {
    let mut compiled: Vec<CompiledInlineSnippet<'_>> = snippets
        .iter()
        .enumerate()
        .filter(|(_, s)| s.enabled && s.match_mode == SnippetMatchMode::InlinePhrase)
        .filter_map(|(original_index, snippet)| {
            let normalized = normalize_snippet_trigger(&snippet.trigger);
            if normalized.is_empty() {
                return None;
            }
            let pattern = format!(
                "(?i){}",
                normalized
                    .split_whitespace()
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join(r"\s+")
            );
            let regex = Regex::new(&pattern).ok()?;
            Some(CompiledInlineSnippet {
                regex,
                replacement: snippet.replacement.as_str(),
                trigger_char_len: normalized.chars().count(),
                original_index,
            })
        })
        .collect();

    // Longest triggers win ties at the same start offset; original order breaks equal lengths.
    compiled.sort_by_key(|c| (Reverse(c.trigger_char_len), c.original_index));
    compiled
}

fn has_valid_word_boundaries(full: &str, start: usize, end: usize) -> bool {
    let matched = &full[start..end];
    let first_is_word = matched.chars().next().is_some_and(is_word_char);
    let last_is_word = matched.chars().next_back().is_some_and(is_word_char);

    if first_is_word && full[..start].chars().next_back().is_some_and(is_word_char) {
        return false;
    }
    if last_is_word && full[end..].chars().next().is_some_and(is_word_char) {
        return false;
    }
    true
}

fn find_next_valid_match(full: &str, search_from: usize, regex: &Regex) -> Option<(usize, usize)> {
    let mut offset = search_from;
    while offset <= full.len() {
        let m = regex.find(&full[offset..])?;
        let abs_start = offset + m.start();
        let abs_end = offset + m.end();
        if has_valid_word_boundaries(full, abs_start, abs_end) {
            return Some((abs_start, abs_end));
        }
        // Advance past the first character of the rejected match to avoid missing overlapping starts.
        let step = full[abs_start..].chars().next().map_or(1, char::len_utf8);
        offset = abs_start + step;
    }
    None
}

/// Applies `ExactUtterance` snippets first (bypassing LLM cleanup on match),
/// then `InlinePhrase` word-boundary expansions if no exact snippet matched.
#[must_use]
pub fn apply_snippets(transcript: &str, snippets: &[VoiceSnippet]) -> SnippetExpansion {
    if let Some(exact) = find_matching_snippet(transcript, snippets) {
        return SnippetExpansion::ExactMatch(exact.replacement.clone());
    }

    let inline_candidates = compile_inline_snippets(snippets);
    if inline_candidates.is_empty() || transcript.is_empty() {
        return SnippetExpansion::NoMatch;
    }

    let mut output = String::with_capacity(transcript.len());
    let mut cursor = 0usize;
    let mut changed = false;

    while cursor < transcript.len() {
        // Pick the earliest valid boundary match; candidates are already sorted longest-first
        // so strict `<` on `start` breaks ties in favor of the longest trigger.
        let mut best: Option<(usize, usize, &str)> = None;
        for candidate in &inline_candidates {
            if let Some((start, end)) = find_next_valid_match(transcript, cursor, &candidate.regex)
            {
                let is_better = match best {
                    None => true,
                    Some((best_start, _, _)) => start < best_start,
                };
                if is_better {
                    best = Some((start, end, candidate.replacement));
                }
            }
        }

        let Some((start, end, replacement)) = best else {
            break;
        };

        output.push_str(&transcript[cursor..start]);
        output.push_str(replacement);
        cursor = end;
        changed = true;
    }

    if !changed {
        return SnippetExpansion::NoMatch;
    }

    output.push_str(&transcript[cursor..]);
    SnippetExpansion::InlineExpanded(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_trigger_lowercases_collapses_whitespace_and_strips_outer_punctuation() {
        assert_eq!(normalize_snippet_trigger("  My   Email. "), "my email");
        assert_eq!(normalize_snippet_trigger("...MY EMAIL!!!"), "my email");
        assert_eq!(normalize_snippet_trigger("\"My, Email?\""), "my, email");
        assert_eq!(normalize_snippet_trigger("   ,,,...   "), "");
        assert_eq!(
            normalize_snippet_trigger("  Mera   Email   Bhejo!  "),
            "mera email bhejo"
        );
    }

    #[test]
    fn exact_utterance_matches_ignoring_case_whitespace_and_punctuation() {
        let snippets = vec![VoiceSnippet::new("my email", "kaser@example.edu")];

        let matched = find_matching_snippet("  My   Email!  ", &snippets).expect("should match");
        assert_eq!(matched.replacement, "kaser@example.edu");

        assert_eq!(
            apply_snippets("My email.", &snippets),
            SnippetExpansion::ExactMatch("kaser@example.edu".into())
        );

        // ExactUtterance must NOT trigger inside a longer sentence
        assert_eq!(
            find_matching_snippet("Please send it to my email.", &snippets),
            None
        );
        assert_eq!(
            apply_snippets("Please send it to my email.", &snippets),
            SnippetExpansion::NoMatch
        );
    }

    #[test]
    fn disabled_and_empty_triggers_are_ignored() {
        let mut disabled = VoiceSnippet::new("my email", "secret@example.com");
        disabled.enabled = false;
        let empty = VoiceSnippet::new("   ...  ", "should never match");
        let empty_inline = VoiceSnippet::inline("", "never");

        let snippets = vec![disabled, empty, empty_inline];
        assert_eq!(find_matching_snippet("my email", &snippets), None);
        assert_eq!(
            apply_snippets("my email", &snippets),
            SnippetExpansion::NoMatch
        );
        assert_eq!(apply_snippets("", &snippets), SnippetExpansion::NoMatch);
        assert_eq!(
            apply_snippets("hello world", &snippets),
            SnippetExpansion::NoMatch
        );
    }

    #[test]
    fn inline_phrase_expands_at_word_boundaries_only_without_reexpanding() {
        let snippets = vec![
            VoiceSnippet::inline("my email", "alex@example.com"),
            VoiceSnippet::inline("my email address", "alex.full@example.com"),
            VoiceSnippet::inline("my phone", "+91-98765-43210"),
        ];

        // Longest trigger wins & multiple inline phrases expand in one pass
        assert_eq!(
            apply_snippets(
                "Contact me at My Email Address, or call MY   PHONE!",
                &snippets
            ),
            SnippetExpansion::InlineExpanded(
                "Contact me at alex.full@example.com, or call +91-98765-43210!".into()
            )
        );

        // Word-boundary safety: must not match substrings inside words
        assert_eq!(
            apply_snippets("Check myemail and my emails and myphone.", &snippets),
            SnippetExpansion::NoMatch
        );

        // Word-boundary mismatch earlier in the sentence does not hide a valid match later
        assert_eq!(
            apply_snippets("Not my emails, use my email instead.", &snippets),
            SnippetExpansion::InlineExpanded("Not my emails, use alex@example.com instead.".into())
        );

        // Self-referential replacement must not loop or double-expand
        let self_ref = vec![VoiceSnippet::inline("mail", "my mail box")];
        assert_eq!(
            apply_snippets("Open mail now.", &self_ref),
            SnippetExpansion::InlineExpanded("Open my mail box now.".into())
        );
    }

    #[test]
    fn hinglish_and_unicode_triggers_work_exact_and_inline() {
        let snippets = vec![
            VoiceSnippet::new("mera email", "dev@yap.app"),
            VoiceSnippet::inline("mera link", "https://github.com/yap"),
        ];

        assert_eq!(
            apply_snippets("Mera Email!", &snippets),
            SnippetExpansion::ExactMatch("dev@yap.app".into())
        );
        assert_eq!(
            apply_snippets("Yaar mera link check kar lena.", &snippets),
            SnippetExpansion::InlineExpanded("Yaar https://github.com/yap check kar lena.".into())
        );
    }

    #[test]
    fn snippet_debug_redacts_replacement_payload() {
        let snippet = VoiceSnippet::new("my email", "super-private-address@example.com");
        assert!(!format!("{snippet:?}").contains("super-private-address@example.com"));

        let expanded = SnippetExpansion::ExactMatch("super-private-address@example.com".into());
        assert!(!format!("{expanded:?}").contains("super-private-address@example.com"));
    }
}
