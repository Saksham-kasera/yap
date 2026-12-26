//! App text insertion verification, sticky anti-double-paste logic, UTF-16 range validation,
//! password-field refusal, and trailing-space formatting.
//!
//! Ported from `reference/Sources/AppTextInsertionCore.swift` and `AppState.swift`.

/// Verification outcome; only `NotInserted` permits automatic paste fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppTextInsertionResult {
    Inserted,
    NotInserted,
    Unverified,
    Unavailable,
}

/// UTF-16 code-unit range matching Win32/NSRange semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Utf16Range {
    pub location: usize,
    pub length: usize,
}

impl Utf16Range {
    #[must_use]
    pub const fn new(location: usize, length: usize) -> Self {
        Self { location, length }
    }
}

pub struct AppTextInsertionCore;

impl AppTextInsertionCore {
    /// Refuses insertion when a control is a password field or non-editable control.
    #[must_use]
    pub const fn can_insert_into_control(is_password: bool, is_editable: bool) -> bool {
        !is_password && is_editable
    }

    /// Accepts exact expected text as inserted; prior `Unverified` ambiguity stays sticky
    /// so callers never double-paste.
    #[must_use]
    pub fn classify_write(
        original_value: &str,
        expected_value: &str,
        write_succeeded: bool,
        observed_value: Option<&str>,
        prior_result: Option<AppTextInsertionResult>,
    ) -> AppTextInsertionResult {
        if Self::matches_utf16(observed_value, expected_value) {
            return AppTextInsertionResult::Inserted;
        }
        if prior_result != Some(AppTextInsertionResult::Unverified)
            && !write_succeeded
            && Self::matches_utf16(observed_value, original_value)
        {
            return AppTextInsertionResult::NotInserted;
        }
        AppTextInsertionResult::Unverified
    }

    /// Replaces only the captured UTF-16 range and verifies exact UTF-16 readback.
    #[allow(clippy::too_many_arguments)]
    pub fn insert<FRead, FFocus, FReplace, FCaret>(
        text: &str,
        captured_value: Option<&str>,
        range: Option<Utf16Range>,
        requires_focus: bool,
        mut is_target_focused: FFocus,
        mut read_value: FRead,
        mut replace_text: FReplace,
        mut place_cursor: FCaret,
    ) -> AppTextInsertionResult
    where
        FRead: FnMut() -> Option<String>,
        FFocus: FnMut() -> bool,
        FReplace: FnMut(Utf16Range, &str, &str) -> bool,
        FCaret: FnMut(Utf16Range),
    {
        let (Some(captured), Some(current), Some(range)) = (captured_value, read_value(), range)
        else {
            return AppTextInsertionResult::Unavailable;
        };
        if !Self::matches_utf16(Some(&current), captured) {
            return AppTextInsertionResult::Unavailable;
        }
        let Some((byte_start, byte_end)) = Self::utf16_range_to_byte_bounds(&current, range) else {
            return AppTextInsertionResult::Unavailable;
        };
        let Some(cursor_location) = range.location.checked_add(text.encode_utf16().count()) else {
            return AppTextInsertionResult::Unavailable;
        };
        if requires_focus && !is_target_focused() {
            return AppTextInsertionResult::NotInserted;
        }

        let mut expected_value =
            String::with_capacity(current.len() - (byte_end - byte_start) + text.len());
        expected_value.push_str(&current[..byte_start]);
        expected_value.push_str(text);
        expected_value.push_str(&current[byte_end..]);

        let write_succeeded = replace_text(range, text, &expected_value);
        let value_after_write = read_value();

        let result = Self::classify_write(
            &current,
            &expected_value,
            write_succeeded,
            value_after_write.as_deref(),
            None,
        );
        if result == AppTextInsertionResult::Inserted && (!requires_focus || is_target_focused()) {
            place_cursor(Utf16Range::new(cursor_location, 0));
        }
        result
    }

    /// Validates snapshot/range before clipboard preparation, then rechecks before issuing one paste.
    #[allow(clippy::too_many_arguments)]
    pub fn paste_if_target_matches<FRead, FFocus, FRestore, FReadSel, FPrepare, FPaste>(
        captured_value: Option<&str>,
        range: Option<Utf16Range>,
        mut read_value: FRead,
        mut is_target_focused: FFocus,
        mut restore_selection: FRestore,
        mut read_selection: FReadSel,
        mut prepare_paste: FPrepare,
        mut paste: FPaste,
    ) -> bool
    where
        FRead: FnMut() -> Option<String>,
        FFocus: FnMut() -> bool,
        FRestore: FnMut(Utf16Range) -> bool,
        FReadSel: FnMut() -> Option<Utf16Range>,
        FPrepare: FnMut(),
        FPaste: FnMut(),
    {
        let (Some(captured), Some(range)) = (captured_value, range) else {
            return false;
        };
        if Self::utf16_range_to_byte_bounds(captured, range).is_none() {
            return false;
        }
        if !is_target_focused()
            || !Self::matches_utf16(read_value().as_deref(), captured)
            || !restore_selection(range)
            || !is_target_focused()
            || !Self::matches_utf16(read_value().as_deref(), captured)
            || read_selection() != Some(range)
        {
            return false;
        }

        prepare_paste();
        if !is_target_focused()
            || !Self::matches_utf16(read_value().as_deref(), captured)
            || read_selection() != Some(range)
        {
            return false;
        }
        paste();
        true
    }

    /// Compares UTF-16 code units so Unicode canonical equivalence cannot mask snapshot drift.
    #[must_use]
    pub fn matches_utf16(actual: Option<&str>, expected: &str) -> bool {
        actual.is_some_and(|a| a.encode_utf16().eq(expected.encode_utf16()))
    }

    /// Converts a UTF-16 range to UTF-8 byte bounds, rejecting out-of-bounds, overflow,
    /// or ranges that split a UTF-16 surrogate pair.
    #[must_use]
    pub fn utf16_range_to_byte_bounds(value: &str, range: Utf16Range) -> Option<(usize, usize)> {
        let utf16_end = range.location.checked_add(range.length)?;
        let mut utf16_pos = 0usize;
        let mut byte_start = if range.location == 0 { Some(0) } else { None };
        let mut byte_end = if utf16_end == 0 { Some(0) } else { None };

        for (byte_idx, ch) in value.char_indices() {
            let next_byte = byte_idx + ch.len_utf8();
            utf16_pos += ch.len_utf16();
            if utf16_pos == range.location {
                byte_start = Some(next_byte);
            }
            if utf16_pos == utf16_end {
                byte_end = Some(next_byte);
            }
        }
        Some((byte_start?, byte_end?))
    }
}

/// Appends a single trailing space when text ends with `.`, `!`, or `?` so back-to-back
/// dictations do not jam together.
#[must_use]
pub fn transcript_text_for_insertion(transcript: &str) -> String {
    match transcript.chars().last() {
        Some('.' | '!' | '?') => format!("{transcript} "),
        _ => transcript.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn password_field_always_refused() {
        assert!(!AppTextInsertionCore::can_insert_into_control(true, true));
        assert!(!AppTextInsertionCore::can_insert_into_control(true, false));
        assert!(!AppTextInsertionCore::can_insert_into_control(false, false));
        assert!(AppTextInsertionCore::can_insert_into_control(false, true));
    }

    #[test]
    fn verified_utf16_replacement_and_caret() {
        let original = "one 🧪 two";
        let selected = Utf16Range::new(4, 2); // surrogate pair for 🧪
        let value = RefCell::new(Some(original.to_owned()));
        let mut writes = 0usize;
        let mut cursors = Vec::new();

        let result = AppTextInsertionCore::insert(
            "🦊!",
            Some(original),
            Some(selected),
            false,
            || true,
            || value.borrow().clone(),
            |_, _, expected| {
                writes += 1;
                *value.borrow_mut() = Some(expected.to_owned());
                true
            },
            |r| cursors.push(r),
        );

        assert_eq!(result, AppTextInsertionResult::Inserted);
        assert_eq!(value.borrow().as_deref(), Some("one 🦊! two"));
        assert_eq!(writes, 1);
        assert_eq!(cursors, vec![Utf16Range::new(7, 0)]);
    }

    #[test]
    fn exact_utf16_matching_rejects_canonically_equivalent_normalization_change() {
        let captured = "é abc";
        let decomposed = "e\u{0301} abc";
        let range = Utf16Range::new(2, 1);
        let mut writes = 0;

        let res = AppTextInsertionCore::insert(
            "X",
            Some(captured),
            Some(range),
            false,
            || true,
            || Some(decomposed.to_owned()),
            |_, _, _| {
                writes += 1;
                true
            },
            |_| {},
        );
        assert_eq!(res, AppTextInsertionResult::Unavailable);
        assert_eq!(writes, 0);

        // Positive case: exact UTF-16 match succeeds
        let matching_val = RefCell::new(Some(captured.to_owned()));
        let mut cursors = Vec::new();
        let ok = AppTextInsertionCore::insert(
            "X",
            Some(captured),
            Some(range),
            false,
            || true,
            || matching_val.borrow().clone(),
            |_, _, expected| {
                *matching_val.borrow_mut() = Some(expected.to_owned());
                true
            },
            |r| cursors.push(r),
        );
        assert_eq!(ok, AppTextInsertionResult::Inserted);
        assert_eq!(matching_val.borrow().as_deref(), Some("é Xbc"));
        assert_eq!(cursors, vec![Utf16Range::new(3, 0)]);

        // Surrogate-splitting range must be rejected
        let split_surrogate = AppTextInsertionCore::insert(
            "X",
            Some("🧪"),
            Some(Utf16Range::new(1, 1)),
            false,
            || true,
            || Some("🧪".to_owned()),
            |_, _, _| true,
            |_| {},
        );
        assert_eq!(split_surrogate, AppTextInsertionResult::Unavailable);
    }

    #[test]
    fn sticky_unverified_prevents_double_paste_across_delayed_polls() {
        let orig = "synthetic original";
        let expected = "synthetic replacement";

        let r0 = AppTextInsertionCore::classify_write(orig, expected, false, Some(orig), None);
        assert_eq!(r0, AppTextInsertionResult::NotInserted);

        let r1 = AppTextInsertionCore::classify_write(
            orig,
            expected,
            false,
            Some("synthetic partial"),
            Some(r0),
        );
        assert_eq!(r1, AppTextInsertionResult::Unverified);

        let r2 = AppTextInsertionCore::classify_write(orig, expected, false, Some(orig), Some(r1));
        assert_eq!(r2, AppTextInsertionResult::Unverified);

        let r3 =
            AppTextInsertionCore::classify_write(orig, expected, false, Some(expected), Some(r2));
        assert_eq!(r3, AppTextInsertionResult::Inserted);

        let s0 = AppTextInsertionCore::classify_write(orig, expected, true, Some(orig), None);
        assert_eq!(s0, AppTextInsertionResult::Unverified);
    }

    #[test]
    fn paste_if_target_matches_guards_focus_and_value() {
        let orig = "one 🧪 two";
        let range = Utf16Range::new(4, 2);
        let mut paste_count = 0;

        let ok = AppTextInsertionCore::paste_if_target_matches(
            Some(orig),
            Some(range),
            || Some(orig.to_owned()),
            || true,
            |r| r == range,
            || Some(range),
            || {},
            || paste_count += 1,
        );
        assert!(ok);
        assert_eq!(paste_count, 1);

        let focused = Cell::new(true);
        let mut rejected_pastes = 0;
        let blocked = AppTextInsertionCore::paste_if_target_matches(
            Some(orig),
            Some(range),
            || Some(orig.to_owned()),
            || focused.get(),
            |_| {
                focused.set(false);
                true
            },
            || Some(range),
            || {},
            || rejected_pastes += 1,
        );
        assert!(!blocked);
        assert_eq!(rejected_pastes, 0);
    }

    #[test]
    fn trailing_space_after_sentence_punctuation() {
        assert_eq!(transcript_text_for_insertion("Hello."), "Hello. ");
        assert_eq!(transcript_text_for_insertion("Really?"), "Really? ");
        assert_eq!(transcript_text_for_insertion("Nice!"), "Nice! ");
        assert_eq!(transcript_text_for_insertion("Hello"), "Hello");
        assert_eq!(transcript_text_for_insertion("Hello, "), "Hello, ");
        assert_eq!(transcript_text_for_insertion(""), "");
    }
}
