//! Pure-Rust Unicode-aware Word Error Rate (WER) scorer for the 50-clip
//! English / Hindi (Devanagari) / Hinglish benchmark against Wispr Flow.

use serde::{Deserialize, Serialize};

/// Normalized word-level edit score for a single audio clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WerScore {
    pub substitutions: usize,
    pub deletions: usize,
    pub insertions: usize,
    pub ref_words: usize,
    pub hyp_words: usize,
    pub wer: f64,
}

/// One clip entry in a WER benchmark manifest JSON file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WerClipPair {
    pub clip: String,
    pub reference: String,
    pub yap: String,
    #[serde(default)]
    pub baseline: Option<String>,
}

/// Per-clip comparison output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WerClipReport {
    pub clip: String,
    pub yap: WerScore,
    pub baseline: Option<WerScore>,
}

/// Corpus-wide WER summary (weighted micro-average over total reference words).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WerSummary {
    pub clip_count: usize,
    pub total_ref_words: usize,
    pub total_yap_edits: usize,
    pub yap_wer: f64,
    pub total_baseline_edits: Option<usize>,
    pub baseline_wer: Option<f64>,
    pub meets_target: Option<bool>,
    pub clips: Vec<WerClipReport>,
}

/// Tokenizes text into normalized lowercase words while preserving Latin and
/// Devanagari characters (including combining vowel signs / matras) and stripping punctuation.
#[must_use]
pub fn normalize_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();

    for ch in input.chars() {
        if ch.is_alphanumeric() || is_indic_mark(ch) {
            for lc in ch.to_lowercase() {
                current.push(lc);
            }
        } else if ch == '\'' || ch == '’' {
            // Keep apostrophes inside contractions (e.g., "don't"), drop standalone quotes.
            if !current.is_empty() {
                current.push('\'');
            }
        } else if !current.is_empty() {
            let trimmed = current.trim_matches('\'');
            if !trimmed.is_empty() {
                words.push(trimmed.to_owned());
            }
            current.clear();
        }
    }

    if !current.is_empty() {
        let trimmed = current.trim_matches('\'');
        if !trimmed.is_empty() {
            words.push(trimmed.to_owned());
        }
    }

    words
}

fn is_indic_mark(ch: char) -> bool {
    let code = ch as u32;
    // Devanagari letters/marks (U+0900..=U+097F), excluding danda punctuation (U+0964, U+0965).
    (0x0900..=0x097F).contains(&code) && code != 0x0964 && code != 0x0965
}

/// Computes exact Levenshtein word-level WER between `reference` and `hypothesis`.
#[must_use]
pub fn compute_wer(reference: &str, hypothesis: &str) -> WerScore {
    let ref_tokens = normalize_words(reference);
    let hyp_tokens = normalize_words(hypothesis);
    let n = ref_tokens.len();
    let m = hyp_tokens.len();

    if n == 0 {
        return WerScore {
            substitutions: 0,
            deletions: 0,
            insertions: m,
            ref_words: 0,
            hyp_words: m,
            wer: if m == 0 { 0.0 } else { 1.0 },
        };
    }

    // DP matrix storing (total_cost, substitutions, deletions, insertions)
    let cols = m + 1;
    let mut dp = vec![(0usize, 0usize, 0usize, 0usize); (n + 1) * cols];

    for i in 1..=n {
        dp[i * cols] = (i, 0, i, 0);
    }
    for (j, cell) in dp.iter_mut().enumerate().take(m + 1).skip(1) {
        *cell = (j, 0, 0, j);
    }

    for i in 1..=n {
        for j in 1..=m {
            let idx = i * cols + j;
            if ref_tokens[i - 1] == hyp_tokens[j - 1] {
                dp[idx] = dp[(i - 1) * cols + (j - 1)];
            } else {
                let sub = dp[(i - 1) * cols + (j - 1)];
                let del = dp[(i - 1) * cols + j];
                let ins = dp[i * cols + (j - 1)];

                let sub_cand = (sub.0 + 1, sub.1 + 1, sub.2, sub.3);
                let del_cand = (del.0 + 1, del.1, del.2 + 1, del.3);
                let ins_cand = (ins.0 + 1, ins.1, ins.2, ins.3 + 1);

                dp[idx] = if sub_cand.0 <= del_cand.0 && sub_cand.0 <= ins_cand.0 {
                    sub_cand
                } else if del_cand.0 <= ins_cand.0 {
                    del_cand
                } else {
                    ins_cand
                };
            }
        }
    }

    let (total_edits, substitutions, deletions, insertions) = dp[n * cols + m];
    WerScore {
        substitutions,
        deletions,
        insertions,
        ref_words: n,
        hyp_words: m,
        wer: total_edits as f64 / n as f64,
    }
}

/// Evaluates a full benchmark manifest and checks whether Yap matches or beats the baseline.
#[must_use]
pub fn evaluate_corpus(pairs: &[WerClipPair]) -> WerSummary {
    let mut total_ref_words = 0usize;
    let mut total_yap_edits = 0usize;
    let mut total_baseline_edits = 0usize;
    let mut all_have_baseline = !pairs.is_empty();
    let mut clips = Vec::with_capacity(pairs.len());

    for pair in pairs {
        let yap = compute_wer(&pair.reference, &pair.yap);
        total_ref_words += yap.ref_words;
        total_yap_edits += yap.substitutions + yap.deletions + yap.insertions;

        let baseline = match pair.baseline.as_deref() {
            Some(b) => {
                let score = compute_wer(&pair.reference, b);
                total_baseline_edits += score.substitutions + score.deletions + score.insertions;
                Some(score)
            }
            None => {
                all_have_baseline = false;
                None
            }
        };

        clips.push(WerClipReport {
            clip: pair.clip.clone(),
            yap,
            baseline,
        });
    }

    let yap_wer = if total_ref_words == 0 {
        0.0
    } else {
        total_yap_edits as f64 / total_ref_words as f64
    };

    let (total_baseline_edits_opt, baseline_wer_opt, meets_target) = if all_have_baseline {
        let base_wer = if total_ref_words == 0 {
            0.0
        } else {
            total_baseline_edits as f64 / total_ref_words as f64
        };
        (
            Some(total_baseline_edits),
            Some(base_wer),
            Some(yap_wer <= base_wer + 1e-9),
        )
    } else {
        (None, None, None)
    };

    WerSummary {
        clip_count: pairs.len(),
        total_ref_words,
        total_yap_edits,
        yap_wer,
        total_baseline_edits: total_baseline_edits_opt,
        baseline_wer: baseline_wer_opt,
        meets_target,
        clips,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_and_punctuation_insensitivity() {
        let score = compute_wer("Hello, world! Don't stop.", "hello world don't stop");
        assert_eq!(score.wer, 0.0);
        assert_eq!(score.substitutions, 0);
        assert_eq!(score.deletions, 0);
        assert_eq!(score.insertions, 0);
    }

    #[test]
    fn substitutions_deletions_and_insertions_are_counted() {
        // "one two three four" -> "one too four five six" = 1 sub (two->too) + 1 del (three) + 2 ins (five, six) = 4 edits
        let score = compute_wer("one two three four", "one too four five six");
        assert_eq!(score.ref_words, 4);
        assert_eq!(score.hyp_words, 5);
        assert_eq!(score.substitutions + score.deletions + score.insertions, 4);
        assert!((score.wer - 1.0).abs() < 1e-9);
    }

    #[test]
    fn supports_hindi_devanagari_and_hinglish_mixed_text() {
        let hi = compute_wer("कल सुबह मीटिंग है।", "कल सुबह मीटिंग है");
        assert_eq!(hi.wer, 0.0);
        assert_eq!(hi.ref_words, 4);

        let hi_sub = compute_wer("कल सुबह मीटिंग है", "कल शाम मीटिंग है");
        assert_eq!(hi_sub.substitutions, 1);
        assert!((hi_sub.wer - 0.25).abs() < 1e-9);
    }

    #[test]
    fn corpus_evaluation_compares_yap_against_baseline() {
        let pairs = vec![
            WerClipPair {
                clip: "en_1.wav".into(),
                reference: "Ship the release build today".into(),
                yap: "ship the release build today".into(),
                baseline: Some("ship release build today".into()),
            },
            WerClipPair {
                clip: "hinglish_1.wav".into(),
                reference: "kal subah Siddharth ko ping karna".into(),
                yap: "kal subah Siddharth ko ping karna".into(),
                baseline: Some("kal subah sidharth ko ping karna".into()),
            },
        ];
        let summary = evaluate_corpus(&pairs);
        assert_eq!(summary.clip_count, 2);
        assert_eq!(summary.total_ref_words, 11);
        assert_eq!(summary.total_yap_edits, 0);
        assert_eq!(summary.total_baseline_edits, Some(2));
        assert_eq!(summary.meets_target, Some(true));
    }
}
