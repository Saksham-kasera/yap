//! Local-only dictation insights computed strictly from on-device text history.
//!
//! Zero external date crates are used (civil calendar math uses Howard Hinnant's
//! exact integer algorithms). No transcripts, words, or phrases are ever logged.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::config::{LanguageMode, VibePreset};
use crate::traits::HistoryEntry;

const MS_PER_DAY: i64 = 86_400_000;
const HEATMAP_DAYS: i64 = 140; // 20 weeks
const VOICE_PROFILE_UNLOCK_WORDS: u64 = 500;
const TYPING_BASELINE_WPM: f64 = 40.0;
const MIN_WPM_DURATION_MS: u32 = 500;

/// Single day cell in the 20-week dictation activity heatmap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeatmapDay {
    pub date_ymd: String,
    pub words: u32,
    pub count: u32,
    pub level: u8,
}

/// Local summary of the user's speaking vocabulary and style.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceProfile {
    pub unlock_target_words: u64,
    pub unlocked: bool,
    pub most_used_word: Option<String>,
    pub top_phrase: Option<String>,
    pub favorite_vibe: Option<String>,
    pub favorite_language: Option<String>,
    pub style_summary: Option<String>,
}

/// Share of dictations across one of the six desktop app categories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppCategoryUsage {
    pub category_id: String,
    pub label: String,
    pub percent: u8,
    pub count: u64,
}

/// Aggregated local dictation insights for the Insights view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictationInsights {
    pub current_streak_days: u32,
    pub longest_streak_days: u32,
    pub total_words: u64,
    pub total_dictations: u64,
    pub total_speaking_secs: u64,
    pub average_wpm: u32,
    pub time_saved_minutes: u32,
    pub heatmap: Vec<HeatmapDay>,
    pub voice_profile: VoiceProfile,
    pub apps_breakdown: Vec<AppCategoryUsage>,
    pub unique_app_count: usize,
}

/// Computes local dictation insights from stored history entries at `now_epoch_ms`.
#[must_use]
pub fn compute_insights(entries: &[HistoryEntry], now_epoch_ms: i64) -> DictationInsights {
    let today_day = epoch_ms_to_day(now_epoch_ms);

    let mut daily_totals: BTreeMap<i64, (u64, u32)> = BTreeMap::new();
    let mut total_words: u64 = 0;
    let mut total_speaking_ms: u64 = 0;
    let mut wpm_words: u64 = 0;
    let mut wpm_duration_ms: u64 = 0;

    let mut word_counts: HashMap<String, u64> = HashMap::new();
    let mut phrase_counts: HashMap<String, u64> = HashMap::new();
    let mut vibe_counts: HashMap<VibePreset, u64> = HashMap::new();
    let mut language_counts: HashMap<LanguageMode, u64> = HashMap::new();
    let mut category_counts: [u64; 6] = [0; 6];
    let mut unique_apps: HashSet<String> = HashSet::new();

    for entry in entries {
        let words = entry.text.split_whitespace().count() as u64;
        total_words = total_words.saturating_add(words);
        total_speaking_ms = total_speaking_ms.saturating_add(u64::from(entry.duration_ms));

        if entry.duration_ms >= MIN_WPM_DURATION_MS {
            wpm_words = wpm_words.saturating_add(words);
            wpm_duration_ms = wpm_duration_ms.saturating_add(u64::from(entry.duration_ms));
        }

        let day = epoch_ms_to_day(entry.created_at_epoch_ms);
        let slot = daily_totals.entry(day).or_insert((0, 0));
        slot.0 = slot.0.saturating_add(words);
        slot.1 = slot.1.saturating_add(1);

        *vibe_counts.entry(entry.vibe).or_insert(0) += 1;
        *language_counts.entry(entry.language).or_insert(0) += 1;

        let cat_idx = classify_app_category(entry.target_app.as_deref());
        category_counts[cat_idx] += 1;

        if let Some(app) = entry
            .target_app
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            unique_apps.insert(app.to_ascii_lowercase());
        }

        accumulate_words_and_phrases(&entry.text, &mut word_counts, &mut phrase_counts);
    }

    let (current_streak_days, longest_streak_days) = compute_streaks(&daily_totals, today_day);
    let heatmap = build_heatmap(&daily_totals, today_day);

    let total_dictations = entries.len() as u64;
    let total_speaking_secs = (total_speaking_ms + 500) / 1000;

    let average_wpm = if wpm_duration_ms > 0 {
        let wpm = ((wpm_words as f64) * 60_000.0 / (wpm_duration_ms as f64)).round();
        (wpm.max(0.0) as u64).min(u64::from(u32::MAX)) as u32
    } else {
        0
    };

    let typing_minutes = (total_words as f64) / TYPING_BASELINE_WPM;
    let speaking_minutes = (total_speaking_ms as f64) / 60_000.0;
    let saved_minutes = (typing_minutes - speaking_minutes).max(0.0).round();
    let time_saved_minutes = (saved_minutes as u64).min(u64::from(u32::MAX)) as u32;

    let unlocked = total_words >= VOICE_PROFILE_UNLOCK_WORDS;
    let most_used_word = top_string_entry(&word_counts);
    let top_phrase = top_string_entry(&phrase_counts);
    let favorite_vibe_enum = top_vibe(&vibe_counts);
    let favorite_lang_enum = top_language(&language_counts);

    let favorite_vibe = favorite_vibe_enum.map(|v| v.display_name().to_owned());
    let favorite_language = favorite_lang_enum.map(|l| language_label(l).to_owned());

    let style_summary = if unlocked {
        Some(build_style_summary(
            total_words,
            total_dictations,
            favorite_vibe_enum.unwrap_or(VibePreset::Clean),
            favorite_lang_enum.unwrap_or(LanguageMode::Auto),
        ))
    } else {
        None
    };

    let voice_profile = VoiceProfile {
        unlock_target_words: VOICE_PROFILE_UNLOCK_WORDS,
        unlocked,
        most_used_word,
        top_phrase,
        favorite_vibe,
        favorite_language,
        style_summary,
    };

    let apps_breakdown = build_apps_breakdown(&category_counts, total_dictations);

    DictationInsights {
        current_streak_days,
        longest_streak_days,
        total_words,
        total_dictations,
        total_speaking_secs,
        average_wpm,
        time_saved_minutes,
        heatmap,
        voice_profile,
        apps_breakdown,
        unique_app_count: unique_apps.len(),
    }
}

/// Converts a UTC Unix timestamp in milliseconds to days since `1970-01-01`.
#[must_use]
pub fn epoch_ms_to_day(epoch_ms: i64) -> i64 {
    epoch_ms.div_euclid(MS_PER_DAY)
}

/// Howard Hinnant's civil-to-days algorithm: converts `(year, month 1..=12, day 1..=31)`
/// to days since `1970-01-01`.
#[must_use]
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64; // [0, 399]
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146_097 + (doe as i64) - 719_468
}

/// Howard Hinnant's days-to-civil algorithm: converts days since `1970-01-01`
/// to Gregorian `(year, month 1..=12, day 1..=31)`.
#[must_use]
pub fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

fn format_ymd(day_index: i64) -> String {
    let (year, month, day) = civil_from_days(day_index);
    format!("{year:04}-{month:02}-{day:02}")
}

fn compute_streaks(daily_totals: &BTreeMap<i64, (u64, u32)>, today_day: i64) -> (u32, u32) {
    let active_days: BTreeSet<i64> = daily_totals
        .iter()
        .filter_map(|(&day, &(_, count))| (count > 0).then_some(day))
        .collect();

    if active_days.is_empty() {
        return (0, 0);
    }

    // Current streak: consecutive active days ending today or yesterday.
    let anchor = if active_days.contains(&today_day) {
        Some(today_day)
    } else if active_days.contains(&(today_day - 1)) {
        Some(today_day - 1)
    } else {
        None
    };

    let mut current: u32 = 0;
    if let Some(mut cursor) = anchor {
        while active_days.contains(&cursor) {
            current = current.saturating_add(1);
            cursor -= 1;
        }
    }

    // Longest streak across all history.
    let mut longest: u32 = 0;
    let mut run: u32 = 0;
    let mut prev: Option<i64> = None;
    for &day in &active_days {
        if prev == Some(day - 1) {
            run = run.saturating_add(1);
        } else {
            run = 1;
        }
        if run > longest {
            longest = run;
        }
        prev = Some(day);
    }

    (current, longest)
}

fn build_heatmap(daily_totals: &BTreeMap<i64, (u64, u32)>, today_day: i64) -> Vec<HeatmapDay> {
    let start_day = today_day - (HEATMAP_DAYS - 1);

    let mut max_words: u64 = 0;
    for offset in 0..HEATMAP_DAYS {
        let day = start_day + offset;
        if let Some(&(words, count)) = daily_totals.get(&day) {
            if count > 0 && words > max_words {
                max_words = words;
            }
        }
    }

    let mut out = Vec::with_capacity(HEATMAP_DAYS as usize);
    for offset in 0..HEATMAP_DAYS {
        let day = start_day + offset;
        let (words, count) = daily_totals.get(&day).copied().unwrap_or((0, 0));
        let level = if count == 0 {
            0
        } else if max_words == 0 || words == 0 {
            1
        } else {
            let scaled = words.saturating_mul(4).div_ceil(max_words);
            scaled.clamp(1, 4) as u8
        };
        out.push(HeatmapDay {
            date_ymd: format_ymd(day),
            words: words.min(u64::from(u32::MAX)) as u32,
            count,
            level,
        });
    }

    out
}

fn accumulate_words_and_phrases(
    text: &str,
    word_counts: &mut HashMap<String, u64>,
    phrase_counts: &mut HashMap<String, u64>,
) {
    let mut prev_meaningful: Option<String> = None;

    for raw_token in text.split_whitespace() {
        let ends_sentence = raw_token.ends_with(['.', '!', '?', ';', ':']);
        let cleaned = clean_alpha_word(raw_token);

        match cleaned {
            Some(word) => {
                let is_stop = is_insight_stopword(&word);
                if word.chars().count() >= 3 && !is_stop {
                    *word_counts.entry(word.clone()).or_insert(0) += 1;
                }

                if !is_stop && word.chars().count() >= 2 {
                    if let Some(prev) = prev_meaningful.as_ref() {
                        let phrase = format!("{prev} {word}");
                        *phrase_counts.entry(phrase).or_insert(0) += 1;
                    }
                    prev_meaningful = Some(word);
                } else {
                    prev_meaningful = None;
                }
            }
            None => {
                prev_meaningful = None;
            }
        }

        if ends_sentence {
            prev_meaningful = None;
        }
    }
}

fn clean_alpha_word(raw: &str) -> Option<String> {
    let trimmed = raw.trim_matches(|c: char| !c.is_alphabetic());
    if trimmed.is_empty() || !trimmed.chars().all(char::is_alphabetic) {
        return None;
    }
    Some(trimmed.to_lowercase())
}

fn is_insight_stopword(word: &str) -> bool {
    matches!(
        word,
        // Common English function words & fillers
        "the" | "and" | "for" | "that" | "this" | "with" | "from" | "have" | "has" | "had"
        | "are" | "was" | "were" | "been" | "being" | "will" | "would" | "could" | "should"
        | "can" | "may" | "might" | "must" | "shall" | "just" | "like" | "about" | "into"
        | "onto" | "over" | "under" | "your" | "you" | "our" | "ours" | "their" | "theirs"
        | "they" | "them" | "then" | "than" | "there" | "here" | "what" | "when" | "where"
        | "which" | "while" | "who" | "whom" | "whose" | "how" | "why" | "also" | "very"
        | "more" | "most" | "some" | "any" | "all" | "each" | "every" | "both" | "few"
        | "only" | "not" | "but" | "out" | "now" | "get" | "got" | "getting" | "did" | "does"
        | "doing" | "done" | "its" | "his" | "her" | "hers" | "she" | "him" | "yeah" | "yes"
        | "okay" | "well" | "really" | "actually" | "basically" | "thing" | "things" | "make"
        | "made" | "want" | "need" | "know" | "think" | "going" | "let" | "lets" | "one"
        | "two" | "see" | "say" | "said" | "take" | "come" | "use" | "used" | "using" | "way"
        | "too" | "off" | "back" | "down" | "still" | "even" | "much" | "many" | "such"
        | "because" | "after" | "before" | "between" | "through" | "during" | "without"
        | "within" | "around" | "please" | "thanks" | "thank" | "hello" | "hey"
        // Common Hinglish function words
        | "hai" | "hain" | "nahi" | "nahin" | "kya" | "aur" | "mein" | "main" | "par" | "pe"
        | "kar" | "karo" | "karna" | "karte" | "karta" | "karti" | "kiya" | "hoga" | "hogi"
        | "hota" | "hoti" | "raha" | "rahi" | "rahe" | "bhi" | "toh" | "woh" | "yeh" | "hum"
        | "tum" | "aap" | "mera" | "meri" | "mere" | "tera" | "teri" | "unka" | "unki" | "iska"
        | "iski" | "uske" | "iske" | "agar" | "lekin" | "phir" | "abhi" | "bahut" | "kuch"
        | "sab" | "koi" | "yaar" | "bhai" | "theek" | "thik" | "acha" | "accha" | "achha"
    )
}

fn top_string_entry(counts: &HashMap<String, u64>) -> Option<String> {
    counts
        .iter()
        .max_by(|(k1, v1), (k2, v2)| v1.cmp(v2).then_with(|| k2.cmp(k1)))
        .map(|(k, _)| k.clone())
}

fn top_vibe(counts: &HashMap<VibePreset, u64>) -> Option<VibePreset> {
    let order = [
        VibePreset::Clean,
        VibePreset::Casual,
        VibePreset::Formal,
        VibePreset::Raw,
    ];
    order
        .into_iter()
        .filter_map(|v| counts.get(&v).map(|&c| (v, c)))
        .max_by(|(v1, c1), (v2, c2)| {
            c1.cmp(c2)
                .then_with(|| v2.display_name().cmp(v1.display_name()))
        })
        .map(|(v, _)| v)
}

fn top_language(counts: &HashMap<LanguageMode, u64>) -> Option<LanguageMode> {
    let order = [
        LanguageMode::English,
        LanguageMode::HinglishToEnglish,
        LanguageMode::HinglishRoman,
        LanguageMode::HindiDevanagari,
        LanguageMode::Auto,
    ];
    order
        .into_iter()
        .filter_map(|l| counts.get(&l).map(|&c| (l, c)))
        .max_by(|(l1, c1), (l2, c2)| {
            c1.cmp(c2)
                .then_with(|| language_label(*l2).cmp(language_label(*l1)))
        })
        .map(|(l, _)| l)
}

const fn language_label(language: LanguageMode) -> &'static str {
    match language {
        LanguageMode::Auto => "Auto",
        LanguageMode::English => "English",
        LanguageMode::HindiDevanagari => "Hindi",
        LanguageMode::HinglishRoman => "Hinglish",
        LanguageMode::HinglishToEnglish => "Hinglish → English",
    }
}

fn build_style_summary(
    total_words: u64,
    total_dictations: u64,
    favorite_vibe: VibePreset,
    favorite_language: LanguageMode,
) -> String {
    let avg_words = total_words.checked_div(total_dictations).unwrap_or(0);
    let tone = if avg_words <= 12 {
        "Direct and crisp"
    } else {
        match favorite_vibe {
            VibePreset::Raw => "Fast and unfiltered",
            VibePreset::Clean => "Clear and focused",
            VibePreset::Casual => "Conversational and natural",
            VibePreset::Formal => "Structured and polished",
        }
    };

    let vibe_name = favorite_vibe.display_name();
    match favorite_language {
        LanguageMode::Auto => format!("{tone}, mostly {vibe_name} dictations"),
        lang => format!("{tone}, mostly {vibe_name} {}", language_label(lang)),
    }
}

const APP_CATEGORIES: [(&str, &str); 6] = [
    ("code", "Code & Terminal"),
    ("browser", "Browser & AI"),
    ("messages", "Messages"),
    ("email", "Email"),
    ("docs", "Documents"),
    ("other", "Other apps"),
];

fn classify_app_category(target_app: Option<&str>) -> usize {
    let Some(raw) = target_app.map(str::trim).filter(|s| !s.is_empty()) else {
        return 5;
    };
    let lower = raw.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);

    match stem {
        // 0: Code & Terminal
        "code" | "code - insiders" | "cursor" | "windsurf" | "antigravity" | "devenv" | "zed"
        | "sublime_text" | "notepad++" | "idea64" | "pycharm64" | "clion64" | "rustrover64"
        | "webstorm64" | "goland64" | "rider64" | "datagrip64" | "studio64" | "windowsterminal"
        | "wt" | "powershell" | "pwsh" | "cmd" | "alacritty" | "wezterm-gui" | "wezterm"
        | "mintty" | "warp" | "neovide" | "vim" | "nvim" | "git-bash" | "hyper" => 0,

        // 1: Browser & AI
        "chrome" | "msedge" | "firefox" | "brave" | "arc" | "opera" | "vivaldi" | "zen"
        | "comet" | "waterfox" | "librewolf" | "chatgpt" | "claude" | "perplexity" => 1,

        // 2: Messages
        "whatsapp" | "whatsapp.root" | "discord" | "slack" | "telegram" | "teams" | "ms-teams"
        | "signal" | "messenger" | "skype" | "element" | "zoom" => 2,

        // 3: Email
        "outlook" | "olk" | "thunderbird" | "hxmail" | "mailbird" | "superhuman" | "spark"
        | "mailspring" | "emclient" => 3,

        // 4: Documents
        "winword" | "notepad" | "notion" | "obsidian" | "onenote" | "excel" | "powerpnt"
        | "soffice" | "soffice.bin" | "swriter" | "typora" | "wordpad" | "logseq" | "craft"
        | "acrobat" | "figma" => 4,

        // 5: Other apps
        _ => 5,
    }
}

fn build_apps_breakdown(counts: &[u64; 6], total: u64) -> Vec<AppCategoryUsage> {
    APP_CATEGORIES
        .iter()
        .enumerate()
        .map(|(idx, &(category_id, label))| {
            let count = counts[idx];
            let percent = count
                .saturating_mul(100)
                .saturating_add(total / 2)
                .checked_div(total)
                .unwrap_or(0)
                .min(100) as u8;
            AppCategoryUsage {
                category_id: category_id.to_owned(),
                label: label.to_owned(),
                percent,
                count,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_entry(
        id: i64,
        day_index: i64,
        text: &str,
        target_app: Option<&str>,
        vibe: VibePreset,
        language: LanguageMode,
        duration_ms: u32,
    ) -> HistoryEntry {
        HistoryEntry {
            id,
            created_at_epoch_ms: day_index * MS_PER_DAY + 3_600_000,
            text: text.to_owned(),
            raw_text: None,
            target_app: target_app.map(ToOwned::to_owned),
            vibe,
            language,
            duration_ms,
            stt_latency_ms: 250,
            cleanup_latency_ms: Some(150),
        }
    }

    #[test]
    fn civil_date_round_trips_key_calendar_dates() {
        let dates = [
            (1970, 1, 1, 0),
            (1970, 1, 2, 1),
            (2000, 2, 29, 11_016),
            (2024, 2, 29, 19_782),
            (2026, 12, 25, 20_812),
        ];
        for (y, m, d, expected_days) in dates {
            let days = days_from_civil(y, m, d);
            assert_eq!(days, expected_days, "days_from_civil({y}, {m}, {d})");
            assert_eq!(civil_from_days(days), (y, m, d));
        }
    }

    #[test]
    fn empty_entries_produce_clean_zeroed_insights_with_140_day_heatmap_and_6_categories() {
        let today = days_from_civil(2026, 12, 25);
        let insights = compute_insights(&[], today * MS_PER_DAY + 1_000);

        assert_eq!(insights.current_streak_days, 0);
        assert_eq!(insights.longest_streak_days, 0);
        assert_eq!(insights.total_words, 0);
        assert_eq!(insights.total_dictations, 0);
        assert_eq!(insights.total_speaking_secs, 0);
        assert_eq!(insights.average_wpm, 0);
        assert_eq!(insights.time_saved_minutes, 0);
        assert_eq!(insights.unique_app_count, 0);

        assert_eq!(insights.heatmap.len(), 140);
        assert_eq!(insights.heatmap.last().unwrap().date_ymd, "2026-12-25");
        assert!(insights
            .heatmap
            .iter()
            .all(|d| d.words == 0 && d.count == 0 && d.level == 0));

        assert_eq!(insights.voice_profile.unlock_target_words, 500);
        assert!(!insights.voice_profile.unlocked);
        assert!(insights.voice_profile.most_used_word.is_none());
        assert!(insights.voice_profile.top_phrase.is_none());
        assert!(insights.voice_profile.favorite_vibe.is_none());
        assert!(insights.voice_profile.favorite_language.is_none());
        assert!(insights.voice_profile.style_summary.is_none());

        let ids: Vec<&str> = insights
            .apps_breakdown
            .iter()
            .map(|c| c.category_id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["code", "browser", "messages", "email", "docs", "other"]
        );
        assert!(insights
            .apps_breakdown
            .iter()
            .all(|c| c.count == 0 && c.percent == 0));
    }

    #[test]
    fn streaks_handle_today_yesterday_and_historical_longest_run() {
        let today = days_from_civil(2026, 12, 25);
        // Historical 4-day streak (today-10..=today-7) + current 2-day streak ending yesterday (today-2, today-1)
        let entries = vec![
            make_entry(
                1,
                today - 10,
                "alpha",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
            make_entry(
                2,
                today - 9,
                "beta",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
            make_entry(
                3,
                today - 8,
                "gamma",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
            make_entry(
                4,
                today - 7,
                "delta",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
            make_entry(
                5,
                today - 2,
                "epsilon",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
            make_entry(
                6,
                today - 1,
                "zeta",
                None,
                VibePreset::Clean,
                LanguageMode::English,
                1000,
            ),
        ];

        let insights = compute_insights(&entries, today * MS_PER_DAY);
        assert_eq!(insights.current_streak_days, 2);
        assert_eq!(insights.longest_streak_days, 4);

        // If last activity was 2 days ago (neither today nor yesterday), current streak resets to 0.
        let stale = compute_insights(&entries, (today + 1) * MS_PER_DAY);
        assert_eq!(stale.current_streak_days, 0);
        assert_eq!(stale.longest_streak_days, 4);
    }

    #[test]
    fn heatmap_scales_levels_across_140_days() {
        let today = days_from_civil(2026, 12, 25);
        let mk_words = |n: usize| vec!["rust"; n].join(" ");
        let entries = vec![
            make_entry(
                1,
                today - 3,
                &mk_words(10),
                None,
                VibePreset::Clean,
                LanguageMode::English,
                2000,
            ),
            make_entry(
                2,
                today - 2,
                &mk_words(40),
                None,
                VibePreset::Clean,
                LanguageMode::English,
                5000,
            ),
            make_entry(
                3,
                today - 1,
                &mk_words(70),
                None,
                VibePreset::Clean,
                LanguageMode::English,
                8000,
            ),
            make_entry(
                4,
                today,
                &mk_words(100),
                None,
                VibePreset::Clean,
                LanguageMode::English,
                10000,
            ),
        ];

        let insights = compute_insights(&entries, today * MS_PER_DAY);
        assert_eq!(insights.heatmap.len(), 140);
        assert_eq!(insights.heatmap[135].level, 0);
        assert_eq!(insights.heatmap[136].level, 1);
        assert_eq!(insights.heatmap[136].words, 10);
        assert_eq!(insights.heatmap[137].level, 2);
        assert_eq!(insights.heatmap[138].level, 3);
        assert_eq!(insights.heatmap[139].level, 4);
        assert_eq!(insights.heatmap[139].date_ymd, "2026-12-25");
        assert_eq!(insights.heatmap[139].count, 1);
    }

    #[test]
    fn wpm_time_saved_and_voice_profile_locked_vs_unlocked() {
        let today = days_from_civil(2026, 12, 25);
        // 120 words dictated in 60s -> 120 WPM; typing at 40 WPM takes 3 min -> 2 min saved.
        // Plus a short 200ms blip that should NOT distort WPM.
        let sentence = "Review pull request before deploying release build tomorrow."; // 8 words
        let mut entries = Vec::new();
        for i in 0..15 {
            entries.push(make_entry(
                i,
                today,
                sentence,
                Some("Code.exe"),
                VibePreset::Clean,
                LanguageMode::English,
                4_000,
            ));
        }
        entries.push(make_entry(
            99,
            today,
            "ignored",
            Some("Code.exe"),
            VibePreset::Clean,
            LanguageMode::English,
            200,
        ));

        let locked = compute_insights(&entries, today * MS_PER_DAY);
        assert_eq!(locked.total_words, 121);
        assert_eq!(locked.average_wpm, 120);
        assert_eq!(locked.time_saved_minutes, 2);
        assert!(!locked.voice_profile.unlocked);
        assert!(locked.voice_profile.style_summary.is_none());
        assert_eq!(
            locked.voice_profile.most_used_word.as_deref(),
            Some("build")
        );
        assert_eq!(
            locked.voice_profile.top_phrase.as_deref(),
            Some("build tomorrow")
        );

        // Add enough dictations to cross the 500-word unlock threshold.
        for i in 100..155 {
            entries.push(make_entry(
                i,
                today,
                "Check pull request for release build now.",
                Some("Code.exe"),
                VibePreset::Clean,
                LanguageMode::English,
                3_000,
            ));
        }
        let unlocked = compute_insights(&entries, today * MS_PER_DAY);
        assert!(unlocked.total_words >= 500);
        assert!(unlocked.voice_profile.unlocked);
        assert_eq!(
            unlocked.voice_profile.most_used_word.as_deref(),
            Some("build")
        );
        assert_eq!(
            unlocked.voice_profile.top_phrase.as_deref(),
            Some("pull request")
        );
        assert_eq!(
            unlocked.voice_profile.favorite_vibe.as_deref(),
            Some("Clean")
        );
        assert_eq!(
            unlocked.voice_profile.favorite_language.as_deref(),
            Some("English")
        );
        assert_eq!(
            unlocked.voice_profile.style_summary.as_deref(),
            Some("Direct and crisp, mostly Clean English")
        );
    }

    #[test]
    fn six_category_app_breakdown_and_unique_app_count() {
        let today = days_from_civil(2026, 12, 25);
        let apps = [
            Some("Code.exe"),
            Some("WindowsTerminal.exe"),
            Some("chrome.exe"),
            Some("WhatsApp.exe"),
            Some("OUTLOOK.EXE"),
            Some("Notion.exe"),
            Some("code.exe"), // duplicate case-insensitively
            Some("Blender.exe"),
            None,
        ];
        let entries: Vec<HistoryEntry> = apps
            .iter()
            .enumerate()
            .map(|(i, &app)| {
                make_entry(
                    i as i64 + 1,
                    today,
                    "quick note",
                    app,
                    VibePreset::Casual,
                    LanguageMode::HinglishToEnglish,
                    1_000,
                )
            })
            .collect();

        let insights = compute_insights(&entries, today * MS_PER_DAY);
        // 7 distinct non-empty lowercase apps: code.exe, windowsterminal.exe, chrome.exe,
        // whatsapp.exe, outlook.exe, notion.exe, blender.exe
        assert_eq!(insights.unique_app_count, 7);

        let counts: Vec<(&str, u64)> = insights
            .apps_breakdown
            .iter()
            .map(|c| (c.category_id.as_str(), c.count))
            .collect();
        assert_eq!(
            counts,
            vec![
                ("code", 3),
                ("browser", 1),
                ("messages", 1),
                ("email", 1),
                ("docs", 1),
                ("other", 2),
            ]
        );
        assert_eq!(insights.apps_breakdown[0].percent, 33);
        assert_eq!(insights.apps_breakdown[5].percent, 22);
    }
}
