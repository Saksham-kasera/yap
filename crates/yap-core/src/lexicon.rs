//! Local phonetic candidate retriever for Yap's bundled Indian names lexicon.
//!
//! Architecture:
//! - Embeds `crates/yap-core/data/indian_names.txt` via `include_str!` (0 bytes heap RAM at idle).
//! - Lazily indexes phonetic keys in a `OnceLock` on first dictation lookup.
//! - Uses O(1) exact phonetic-key lookup plus Pigeonhole 2-byte prefix/suffix bucketing for
//!   zero-allocation bounded Levenshtein (`<= 1`) retrieval on keys of length `>= 5`.
//! - Returns only `0..=max_results` (typically `8`) matched `DictionaryEntry` hints per
//!   utterance so Groq token limits and `< 1 s` latency stay untouched.

use std::collections::{HashMap, HashSet};
use std::sync::{OnceLock, RwLock};

use crate::config::DictionaryEntry;

const RAW_INDIAN_NAMES: &str = include_str!("../data/indian_names.txt");

struct IndianNameLexicon {
    by_key: HashMap<Box<str>, Box<[&'static str]>>,
    fuzzy_keys: Box<[Box<str>]>,
    fuzzy_by_prefix2: HashMap<[u8; 2], Box<[u32]>>,
    fuzzy_by_suffix2: HashMap<[u8; 2], Box<[u32]>>,
}

static NAME_COUNT: OnceLock<usize> = OnceLock::new();
static LEXICON: RwLock<Option<IndianNameLexicon>> = RwLock::new(None);
static STOPWORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();

fn build_lexicon() -> IndianNameLexicon {
    let mut by_key_tmp: HashMap<Box<str>, Vec<&'static str>> = HashMap::with_capacity(24_000);

    for raw_line in RAW_INDIAN_NAMES.lines() {
        let name = raw_line.trim();
        if name.is_empty() {
            continue;
        }
        let key = indian_phonetic_key(name);
        if !key.is_empty() {
            by_key_tmp
                .entry(key.into_boxed_str())
                .or_default()
                .push(name);
        }
    }

    let mut fuzzy_keys_vec: Vec<Box<str>> = by_key_tmp
        .keys()
        .filter(|k| k.len() >= 5)
        .cloned()
        .collect();
    fuzzy_keys_vec.sort();
    let fuzzy_keys = fuzzy_keys_vec.into_boxed_slice();

    let mut prefix_tmp: HashMap<[u8; 2], Vec<u32>> = HashMap::with_capacity(512);
    let mut suffix_tmp: HashMap<[u8; 2], Vec<u32>> = HashMap::with_capacity(512);
    for (idx, key) in fuzzy_keys.iter().enumerate() {
        let b = key.as_bytes();
        let idx_u32 = idx as u32;
        prefix_tmp.entry([b[0], b[1]]).or_default().push(idx_u32);
        suffix_tmp
            .entry([b[b.len() - 2], b[b.len() - 1]])
            .or_default()
            .push(idx_u32);
    }

    let mut by_key: HashMap<Box<str>, Box<[&'static str]>> =
        HashMap::with_capacity(by_key_tmp.len());
    for (k, v) in by_key_tmp {
        by_key.insert(k, v.into_boxed_slice());
    }
    by_key.shrink_to_fit();

    let mut fuzzy_by_prefix2: HashMap<[u8; 2], Box<[u32]>> =
        HashMap::with_capacity(prefix_tmp.len());
    for (k, v) in prefix_tmp {
        fuzzy_by_prefix2.insert(k, v.into_boxed_slice());
    }
    fuzzy_by_prefix2.shrink_to_fit();

    let mut fuzzy_by_suffix2: HashMap<[u8; 2], Box<[u32]>> =
        HashMap::with_capacity(suffix_tmp.len());
    for (k, v) in suffix_tmp {
        fuzzy_by_suffix2.insert(k, v.into_boxed_slice());
    }
    fuzzy_by_suffix2.shrink_to_fit();

    IndianNameLexicon {
        by_key,
        fuzzy_keys,
        fuzzy_by_prefix2,
        fuzzy_by_suffix2,
    }
}

fn with_lexicon<R>(f: impl FnOnce(&IndianNameLexicon) -> R) -> R {
    if let Ok(guard) = LEXICON.read() {
        if let Some(lex) = guard.as_ref() {
            return f(lex);
        }
    }

    if let Ok(mut guard) = LEXICON.write() {
        if guard.is_none() {
            *guard = Some(build_lexicon());
        }
        return f(guard.as_ref().expect("lexicon initialized"));
    }

    // Fallback only if lock is poisoned.
    let temp = build_lexicon();
    f(&temp)
}

/// Drops the lazily-built phonetic lexicon index from heap RAM.
///
/// Safe to call anytime while idle; the next dictation lookup rebuilds it on demand
/// directly from the embedded static `include_str!` table.
pub fn unload_indian_names_cache() {
    if let Ok(mut guard) = LEXICON.write() {
        *guard = None;
    }
}

/// Returns `true` if the phonetic lexicon heap index is currently resident in memory.
#[must_use]
pub fn is_indian_names_cache_loaded() -> bool {
    LEXICON.read().map(|guard| guard.is_some()).unwrap_or(false)
}

fn stopwords() -> &'static HashSet<&'static str> {
    STOPWORDS.get_or_init(|| {
        const WORDS: &[&str] = &[
            // Common English function words, verbs, nouns, adjectives, developer terms
            "a",
            "about",
            "above",
            "across",
            "act",
            "actually",
            "add",
            "added",
            "after",
            "again",
            "against",
            "age",
            "ago",
            "air",
            "all",
            "allow",
            "almost",
            "alone",
            "along",
            "already",
            "also",
            "although",
            "always",
            "am",
            "among",
            "an",
            "and",
            "android",
            "another",
            "answer",
            "any",
            "anyone",
            "anything",
            "api",
            "app",
            "apple",
            "apply",
            "april",
            "are",
            "area",
            "arm",
            "around",
            "array",
            "art",
            "as",
            "ask",
            "asked",
            "async",
            "at",
            "audio",
            "august",
            "auto",
            "await",
            "away",
            "back",
            "bad",
            "bag",
            "ban",
            "bar",
            "base",
            "basically",
            "bat",
            "be",
            "because",
            "become",
            "bed",
            "been",
            "before",
            "begin",
            "behind",
            "being",
            "below",
            "best",
            "bet",
            "better",
            "between",
            "big",
            "bin",
            "bit",
            "block",
            "body",
            "book",
            "books",
            "both",
            "box",
            "boy",
            "branch",
            "bring",
            "build",
            "built",
            "bus",
            "but",
            "button",
            "buy",
            "by",
            "bye",
            "cache",
            "call",
            "called",
            "can",
            "cancel",
            "car",
            "card",
            "care",
            "case",
            "cat",
            "change",
            "changed",
            "changes",
            "chat",
            "check",
            "checked",
            "chrome",
            "class",
            "claude",
            "clean",
            "cleaned",
            "cleanly",
            "clear",
            "click",
            "client",
            "clip",
            "close",
            "closed",
            "cloud",
            "code",
            "coding",
            "cold",
            "college",
            "color",
            "come",
            "comes",
            "commit",
            "common",
            "complete",
            "completed",
            "completely",
            "config",
            "confirm",
            "connect",
            "copy",
            "copied",
            "core",
            "could",
            "count",
            "create",
            "cup",
            "current",
            "currently",
            "cursor",
            "custom",
            "cut",
            "dark",
            "data",
            "date",
            "day",
            "days",
            "debug",
            "debugging",
            "december",
            "default",
            "definitely",
            "delete",
            "deploy",
            "design",
            "detail",
            "details",
            "device",
            "dialog",
            "dictate",
            "dictation",
            "dictionary",
            "did",
            "different",
            "direct",
            "directly",
            "discord",
            "disk",
            "display",
            "do",
            "docker",
            "does",
            "dog",
            "doing",
            "done",
            "door",
            "dot",
            "down",
            "draft",
            "drop",
            "dry",
            "due",
            "during",
            "each",
            "ear",
            "earlier",
            "early",
            "easily",
            "easy",
            "eat",
            "edit",
            "eight",
            "either",
            "else",
            "email",
            "emails",
            "empty",
            "enable",
            "enabled",
            "end",
            "engine",
            "english",
            "enough",
            "enter",
            "entry",
            "error",
            "errors",
            "escape",
            "especially",
            "even",
            "evening",
            "event",
            "ever",
            "every",
            "everyone",
            "everything",
            "exact",
            "exactly",
            "exam",
            "example",
            "exams",
            "exit",
            "expect",
            "export",
            "extra",
            "eye",
            "face",
            "fact",
            "fail",
            "failed",
            "fall",
            "false",
            "family",
            "fan",
            "far",
            "fast",
            "fat",
            "feature",
            "february",
            "feel",
            "few",
            "field",
            "file",
            "files",
            "filter",
            "final",
            "finally",
            "find",
            "fine",
            "finish",
            "finished",
            "first",
            "fit",
            "five",
            "fix",
            "fixed",
            "flag",
            "flags",
            "flow",
            "fly",
            "focus",
            "folder",
            "follow",
            "font",
            "food",
            "for",
            "force",
            "form",
            "formal",
            "format",
            "found",
            "four",
            "frame",
            "free",
            "fresh",
            "friday",
            "friend",
            "friends",
            "from",
            "front",
            "full",
            "fun",
            "function",
            "future",
            "game",
            "gap",
            "gas",
            "gate",
            "gave",
            "get",
            "getting",
            "git",
            "github",
            "give",
            "given",
            "global",
            "go",
            "goes",
            "going",
            "gone",
            "good",
            "google",
            "got",
            "great",
            "groq",
            "group",
            "grow",
            "guard",
            "guess",
            "guide",
            "gun",
            "guy",
            "had",
            "half",
            "hand",
            "handle",
            "handling",
            "happen",
            "happy",
            "hard",
            "hardly",
            "has",
            "hat",
            "have",
            "having",
            "he",
            "head",
            "health",
            "hear",
            "heard",
            "heart",
            "hello",
            "help",
            "her",
            "here",
            "hey",
            "hi",
            "hide",
            "high",
            "him",
            "hindi",
            "hinglish",
            "hint",
            "his",
            "history",
            "hit",
            "hold",
            "home",
            "honestly",
            "hook",
            "hope",
            "host",
            "hot",
            "hotkey",
            "hour",
            "hours",
            "house",
            "how",
            "however",
            "html",
            "http",
            "hundred",
            "ice",
            "icon",
            "idea",
            "ideas",
            "idle",
            "if",
            "ignore",
            "ill",
            "image",
            "import",
            "important",
            "improve",
            "in",
            "include",
            "index",
            "indian",
            "info",
            "input",
            "insert",
            "inside",
            "install",
            "instead",
            "into",
            "invalid",
            "is",
            "island",
            "issue",
            "issues",
            "it",
            "item",
            "items",
            "its",
            "itself",
            "january",
            "java",
            "job",
            "join",
            "joke",
            "json",
            "july",
            "june",
            "just",
            "keep",
            "kept",
            "key",
            "keys",
            "kid",
            "kill",
            "kind",
            "knew",
            "know",
            "known",
            "lab",
            "label",
            "language",
            "laptop",
            "large",
            "last",
            "late",
            "later",
            "latest",
            "launch",
            "law",
            "lay",
            "layer",
            "layout",
            "lead",
            "learn",
            "least",
            "leave",
            "led",
            "left",
            "leg",
            "length",
            "less",
            "let",
            "letter",
            "level",
            "lid",
            "lie",
            "life",
            "light",
            "like",
            "limit",
            "line",
            "lines",
            "link",
            "linux",
            "lip",
            "list",
            "listen",
            "listening",
            "literal",
            "literally",
            "little",
            "live",
            "load",
            "local",
            "lock",
            "locked",
            "log",
            "logic",
            "login",
            "long",
            "longer",
            "look",
            "loop",
            "lose",
            "lost",
            "lot",
            "loud",
            "love",
            "low",
            "lower",
            "macos",
            "mad",
            "made",
            "mail",
            "main",
            "major",
            "make",
            "making",
            "man",
            "manage",
            "manual",
            "many",
            "map",
            "march",
            "mark",
            "match",
            "matched",
            "matter",
            "may",
            "maybe",
            "me",
            "mean",
            "means",
            "meet",
            "meeting",
            "member",
            "memory",
            "men",
            "menu",
            "merge",
            "message",
            "messages",
            "met",
            "meta",
            "method",
            "metric",
            "mic",
            "microphone",
            "middle",
            "might",
            "million",
            "mind",
            "mine",
            "mini",
            "minute",
            "minutes",
            "miss",
            "missing",
            "mix",
            "mixed",
            "mock",
            "mode",
            "model",
            "models",
            "modern",
            "module",
            "mom",
            "moment",
            "monday",
            "money",
            "monitor",
            "month",
            "more",
            "morning",
            "most",
            "mostly",
            "motion",
            "mouse",
            "move",
            "movie",
            "much",
            "mud",
            "multi",
            "music",
            "must",
            "my",
            "name",
            "names",
            "native",
            "natural",
            "near",
            "nearly",
            "need",
            "needed",
            "needs",
            "net",
            "network",
            "never",
            "new",
            "newer",
            "news",
            "next",
            "nice",
            "night",
            "nine",
            "no",
            "nobody",
            "nod",
            "noise",
            "none",
            "noon",
            "nor",
            "normal",
            "not",
            "notch",
            "note",
            "notepad",
            "notes",
            "nothing",
            "notice",
            "november",
            "now",
            "null",
            "number",
            "numbers",
            "nut",
            "object",
            "october",
            "odd",
            "of",
            "off",
            "offer",
            "office",
            "offline",
            "often",
            "oil",
            "ok",
            "okay",
            "old",
            "older",
            "on",
            "once",
            "one",
            "online",
            "only",
            "onto",
            "open",
            "openai",
            "option",
            "options",
            "or",
            "orange",
            "order",
            "other",
            "others",
            "our",
            "out",
            "output",
            "outside",
            "over",
            "overlay",
            "owe",
            "own",
            "owner",
            "package",
            "pad",
            "page",
            "pair",
            "pan",
            "panel",
            "paper",
            "parent",
            "parse",
            "part",
            "parts",
            "pass",
            "passed",
            "passing",
            "password",
            "past",
            "paste",
            "pasted",
            "patch",
            "path",
            "pattern",
            "pause",
            "pay",
            "peak",
            "pen",
            "pending",
            "people",
            "per",
            "percent",
            "perfect",
            "perform",
            "period",
            "person",
            "personal",
            "pet",
            "phase",
            "phases",
            "phone",
            "photo",
            "phrase",
            "pick",
            "pie",
            "piece",
            "pig",
            "pill",
            "pin",
            "pink",
            "pipe",
            "pipeline",
            "pit",
            "pixel",
            "place",
            "plain",
            "plan",
            "play",
            "please",
            "plug",
            "plus",
            "poem",
            "point",
            "polish",
            "poll",
            "pool",
            "pop",
            "port",
            "position",
            "possible",
            "post",
            "pot",
            "power",
            "prefix",
            "present",
            "press",
            "pressed",
            "pretty",
            "preview",
            "previous",
            "price",
            "primary",
            "print",
            "privacy",
            "private",
            "pro",
            "probably",
            "problem",
            "process",
            "product",
            "profile",
            "program",
            "project",
            "prompt",
            "prompts",
            "proper",
            "properly",
            "protect",
            "pub",
            "public",
            "pull",
            "pulse",
            "pure",
            "push",
            "pushed",
            "put",
            "python",
            "quality",
            "query",
            "question",
            "queue",
            "quick",
            "quickly",
            "quiet",
            "quit",
            "quite",
            "quote",
            "quotes",
            "race",
            "radio",
            "radius",
            "raise",
            "ran",
            "random",
            "range",
            "rapid",
            "rat",
            "rate",
            "rather",
            "ratio",
            "raw",
            "reach",
            "read",
            "ready",
            "real",
            "really",
            "reason",
            "recent",
            "recently",
            "record",
            "recorded",
            "recording",
            "recover",
            "red",
            "reduce",
            "reduced",
            "refresh",
            "refuse",
            "regex",
            "register",
            "reject",
            "rejected",
            "release",
            "reload",
            "remain",
            "remember",
            "remote",
            "remove",
            "removed",
            "rename",
            "render",
            "repair",
            "repeat",
            "replace",
            "reply",
            "report",
            "repo",
            "request",
            "require",
            "reset",
            "resolve",
            "resource",
            "respect",
            "respond",
            "response",
            "rest",
            "restart",
            "restore",
            "result",
            "results",
            "resume",
            "retry",
            "return",
            "review",
            "rewrite",
            "rid",
            "right",
            "ring",
            "rise",
            "risk",
            "roadmap",
            "role",
            "roman",
            "room",
            "root",
            "rough",
            "round",
            "route",
            "routing",
            "row",
            "rub",
            "rule",
            "rules",
            "run",
            "running",
            "runtime",
            "rust",
            "sad",
            "safe",
            "safely",
            "safety",
            "said",
            "same",
            "sample",
            "samples",
            "sandbox",
            "sat",
            "saturday",
            "save",
            "saved",
            "saw",
            "say",
            "saying",
            "says",
            "scale",
            "scan",
            "scene",
            "schema",
            "school",
            "scope",
            "score",
            "screen",
            "script",
            "scroll",
            "sea",
            "search",
            "second",
            "seconds",
            "secret",
            "secrets",
            "section",
            "secure",
            "security",
            "see",
            "seem",
            "seems",
            "seen",
            "select",
            "selected",
            "self",
            "send",
            "sending",
            "sense",
            "sent",
            "sentence",
            "separate",
            "september",
            "sequence",
            "serial",
            "series",
            "seriously",
            "serve",
            "server",
            "service",
            "session",
            "set",
            "setting",
            "settings",
            "settle",
            "setup",
            "seven",
            "several",
            "shadow",
            "shake",
            "shall",
            "shape",
            "share",
            "shared",
            "sharp",
            "she",
            "shell",
            "shift",
            "ship",
            "short",
            "shortcut",
            "shorter",
            "should",
            "show",
            "shown",
            "shrink",
            "shut",
            "shy",
            "side",
            "sign",
            "signal",
            "silence",
            "silent",
            "simple",
            "simply",
            "sin",
            "since",
            "single",
            "sip",
            "sir",
            "sit",
            "site",
            "six",
            "size",
            "ski",
            "skill",
            "skip",
            "skipped",
            "sky",
            "sleep",
            "slice",
            "slide",
            "slight",
            "slightly",
            "slow",
            "slowly",
            "small",
            "smaller",
            "smart",
            "smooth",
            "snap",
            "snapshot",
            "snippet",
            "snippets",
            "so",
            "soft",
            "solid",
            "solve",
            "some",
            "someone",
            "something",
            "sometimes",
            "son",
            "soon",
            "sorry",
            "sort",
            "sorted",
            "sound",
            "sounds",
            "source",
            "space",
            "span",
            "speak",
            "speaker",
            "special",
            "specific",
            "speech",
            "speed",
            "spell",
            "spelling",
            "spend",
            "spent",
            "split",
            "spoken",
            "spot",
            "spring",
            "sqlite",
            "stable",
            "stack",
            "stage",
            "stale",
            "stand",
            "standard",
            "star",
            "start",
            "started",
            "starting",
            "startup",
            "state",
            "static",
            "status",
            "stay",
            "steal",
            "step",
            "steps",
            "sticky",
            "still",
            "stock",
            "stop",
            "stopped",
            "storage",
            "store",
            "stored",
            "story",
            "straight",
            "stream",
            "strict",
            "string",
            "strip",
            "stroke",
            "strong",
            "struct",
            "study",
            "stuff",
            "style",
            "sub",
            "subject",
            "submit",
            "subtle",
            "success",
            "such",
            "suddenly",
            "suffix",
            "suggest",
            "suite",
            "sum",
            "summary",
            "summer",
            "sun",
            "sunday",
            "super",
            "support",
            "sure",
            "surface",
            "svelte",
            "swap",
            "swift",
            "switch",
            "sync",
            "syntax",
            "system",
            "tab",
            "table",
            "tag",
            "tail",
            "take",
            "taken",
            "taking",
            "talk",
            "tall",
            "tap",
            "target",
            "task",
            "tasks",
            "tax",
            "tea",
            "team",
            "tech",
            "tell",
            "temp",
            "template",
            "ten",
            "term",
            "terminal",
            "terms",
            "test",
            "tested",
            "testing",
            "tests",
            "text",
            "than",
            "thank",
            "thanks",
            "that",
            "the",
            "their",
            "them",
            "theme",
            "then",
            "there",
            "these",
            "they",
            "thick",
            "thin",
            "thing",
            "things",
            "think",
            "thinking",
            "third",
            "this",
            "those",
            "though",
            "thought",
            "thousand",
            "thread",
            "three",
            "through",
            "throw",
            "thursday",
            "tick",
            "tie",
            "tight",
            "time",
            "timed",
            "timeout",
            "timer",
            "tin",
            "tiny",
            "tip",
            "title",
            "to",
            "toast",
            "today",
            "together",
            "toggle",
            "token",
            "tokens",
            "told",
            "tomorrow",
            "ton",
            "tone",
            "tonight",
            "too",
            "took",
            "tool",
            "top",
            "topic",
            "total",
            "totally",
            "touch",
            "toward",
            "toy",
            "trace",
            "track",
            "trade",
            "train",
            "trait",
            "traits",
            "transfer",
            "transform",
            "translate",
            "tray",
            "treat",
            "tree",
            "trigger",
            "trim",
            "trimmed",
            "true",
            "trust",
            "try",
            "trying",
            "tub",
            "tuesday",
            "tune",
            "turbo",
            "turn",
            "twice",
            "two",
            "type",
            "typed",
            "typing",
            "ui",
            "under",
            "undo",
            "unicode",
            "unit",
            "unknown",
            "unload",
            "unlock",
            "unplug",
            "unsafe",
            "until",
            "up",
            "update",
            "updated",
            "upgrade",
            "upload",
            "upper",
            "url",
            "usage",
            "use",
            "used",
            "useful",
            "user",
            "users",
            "using",
            "usual",
            "usually",
            "valid",
            "validate",
            "value",
            "values",
            "van",
            "var",
            "variant",
            "vector",
            "verbatim",
            "verify",
            "version",
            "very",
            "via",
            "vibe",
            "vibes",
            "video",
            "view",
            "violet",
            "visible",
            "visit",
            "visual",
            "voice",
            "volume",
            "wait",
            "waiting",
            "wake",
            "walk",
            "want",
            "wanted",
            "wants",
            "war",
            "warm",
            "warn",
            "warning",
            "was",
            "watch",
            "water",
            "wave",
            "waveform",
            "way",
            "ways",
            "we",
            "weak",
            "web",
            "webview",
            "wednesday",
            "week",
            "weekend",
            "weight",
            "welcome",
            "well",
            "went",
            "were",
            "west",
            "wet",
            "what",
            "whatsapp",
            "when",
            "where",
            "whether",
            "which",
            "while",
            "whisper",
            "white",
            "who",
            "whole",
            "whose",
            "why",
            "wide",
            "width",
            "wifi",
            "will",
            "win",
            "window",
            "windows",
            "wire",
            "wired",
            "wit",
            "with",
            "within",
            "without",
            "won",
            "word",
            "words",
            "work",
            "worker",
            "working",
            "works",
            "workspace",
            "world",
            "worry",
            "worse",
            "worst",
            "worth",
            "would",
            "wrap",
            "write",
            "writer",
            "writing",
            "written",
            "wrong",
            "wrote",
            "yap",
            "yeah",
            "year",
            "years",
            "yellow",
            "yes",
            "yesterday",
            "yet",
            "you",
            "young",
            "your",
            "yours",
            "zero",
            "zip",
            "zone",
            "zoo",
            // Common Romanized Hindi / Hinglish words
            "aa",
            "aaj",
            "aana",
            "aao",
            "aap",
            "aapka",
            "aapke",
            "aapki",
            "aata",
            "aate",
            "aath",
            "aaya",
            "aaye",
            "aayenge",
            "aayi",
            "ab",
            "abhi",
            "accha",
            "achha",
            "agar",
            "agla",
            "agle",
            "agli",
            "aise",
            "andar",
            "apna",
            "apne",
            "apni",
            "aur",
            "baad",
            "baare",
            "baat",
            "bada",
            "badi",
            "bahar",
            "bahut",
            "baje",
            "bana",
            "banana",
            "banao",
            "banaya",
            "bas",
            "bata",
            "batana",
            "batao",
            "bataya",
            "bhai",
            "bhej",
            "bheja",
            "bhejna",
            "bhejo",
            "bhi",
            "bhool",
            "bhul",
            "bilkul",
            "bina",
            "bohot",
            "bol",
            "bola",
            "bolna",
            "bolo",
            "bro",
            "bura",
            "chaar",
            "chahie",
            "chahiye",
            "chal",
            "chala",
            "chalna",
            "chalo",
            "chhe",
            "chhota",
            "chota",
            "chuka",
            "chuke",
            "chuki",
            "das",
            "de",
            "dekh",
            "dekha",
            "dekhna",
            "dekho",
            "dena",
            "denge",
            "deta",
            "dete",
            "dhanyavaad",
            "dheere",
            "din",
            "diya",
            "dono",
            "door",
            "dopahar",
            "dost",
            "dur",
            "ek",
            "fir",
            "galat",
            "gaya",
            "gaye",
            "gayi",
            "ghante",
            "ghar",
            "haan",
            "hafta",
            "hai",
            "hain",
            "ham",
            "hamara",
            "han",
            "hoga",
            "hogi",
            "honge",
            "hoon",
            "hum",
            "humara",
            "hun",
            "idhar",
            "intezar",
            "iska",
            "iske",
            "iski",
            "ja",
            "jaana",
            "jab",
            "jagah",
            "jaise",
            "jaldi",
            "jana",
            "jao",
            "jarur",
            "jata",
            "jate",
            "jayenge",
            "ji",
            "jyada",
            "ka",
            "kaam",
            "kab",
            "kahan",
            "kaise",
            "kal",
            "kam",
            "kar",
            "karega",
            "karegi",
            "karenge",
            "karna",
            "karne",
            "karni",
            "karo",
            "karta",
            "karte",
            "karti",
            "karunga",
            "karungi",
            "kaun",
            "ke",
            "khana",
            "khatam",
            "ki",
            "kitna",
            "kitne",
            "kiya",
            "kiye",
            "ko",
            "koi",
            "koshish",
            "kripya",
            "kuch",
            "kya",
            "kyu",
            "kyun",
            "kyunki",
            "le",
            "lekin",
            "lena",
            "lenge",
            "leta",
            "lete",
            "likh",
            "likha",
            "likhna",
            "likho",
            "liya",
            "lo",
            "log",
            "madad",
            "mahina",
            "mai",
            "matlab",
            "mein",
            "mera",
            "mere",
            "meri",
            "mil",
            "mila",
            "milenge",
            "milna",
            "milo",
            "milte",
            "mujhe",
            "mujhko",
            "naa",
            "nahi",
            "namaste",
            "nau",
            "naya",
            "nayi",
            "neeche",
            "niche",
            "paanch",
            "paani",
            "paas",
            "pada",
            "padega",
            "padegi",
            "par",
            "parantu",
            "parso",
            "pata",
            "pe",
            "pehle",
            "phir",
            "pichle",
            "purana",
            "raat",
            "raha",
            "rahe",
            "rahi",
            "rakh",
            "rakha",
            "rakhna",
            "rakho",
            "ruk",
            "ruka",
            "rukna",
            "ruko",
            "saal",
            "saara",
            "saare",
            "saat",
            "saath",
            "sab",
            "sahi",
            "sakta",
            "sakte",
            "sakti",
            "samajh",
            "samay",
            "samjhao",
            "samjho",
            "se",
            "shaam",
            "shayad",
            "shukriya",
            "shuru",
            "sirf",
            "subah",
            "suna",
            "sunna",
            "suno",
            "tab",
            "taiyar",
            "tak",
            "taraf",
            "tarah",
            "teen",
            "teeno",
            "tera",
            "tere",
            "teri",
            "tha",
            "theek",
            "thi",
            "thik",
            "thoda",
            "thodi",
            "toh",
            "tujhe",
            "tum",
            "tumhara",
            "udhar",
            "unhe",
            "unke",
            "upar",
            "uska",
            "uske",
            "uski",
            "vajah",
            "waise",
            "wala",
            "wale",
            "wali",
            "waqt",
            "wahan",
            "wo",
            "woh",
            "ya",
            "yaad",
            "yaar",
            "yahan",
            "ye",
            "yeh",
            "zaroor",
            "zyada",
        ];
        WORDS.iter().copied().collect()
    })
}

/// Computes an Indian-English ASR-tolerant phonetic key for `word`.
///
/// Folds common Indian-English / Whisper spelling confusions:
/// `ksh->x`, `sh->s`, `ch->c`, `ph->f`, `bh->b`, `dh->d`, `gh->g`, `jh->j`,
/// `kh->k`, `th->t`, `aa->a`, `ee->i`, `oo->u`, `ai/ay->e`, `au/ou->o`, `ck->k`,
/// `w->v`, `y->i`, `z->j`, `q->k`, and collapses consecutive duplicate letters.
#[must_use]
pub fn indian_phonetic_key(word: &str) -> String {
    let clean: Vec<u8> = word
        .bytes()
        .filter(u8::is_ascii_alphabetic)
        .map(|b| b.to_ascii_lowercase())
        .collect();
    if clean.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(clean.len());
    let mut push_dedup = |ch: char| {
        if out.as_bytes().last().copied() != Some(ch as u8) {
            out.push(ch);
        }
    };

    let mut i = 0usize;
    let n = clean.len();
    while i < n {
        if i + 3 <= n && &clean[i..i + 3] == b"ksh" {
            push_dedup('x');
            i += 3;
            continue;
        }
        if i + 2 <= n {
            let mapped = match &clean[i..i + 2] {
                b"sh" => Some('s'),
                b"ch" => Some('c'),
                b"ph" => Some('f'),
                b"bh" => Some('b'),
                b"dh" => Some('d'),
                b"gh" => Some('g'),
                b"jh" => Some('j'),
                b"kh" => Some('k'),
                b"th" => Some('t'),
                b"aa" => Some('a'),
                b"ee" => Some('i'),
                b"oo" => Some('u'),
                b"ai" | b"ay" => Some('e'),
                b"au" | b"ou" => Some('o'),
                b"ck" => Some('k'),
                _ => None,
            };
            if let Some(ch) = mapped {
                push_dedup(ch);
                i += 2;
                continue;
            }
        }
        let ch = match clean[i] {
            b'w' => 'v',
            b'y' => 'i',
            b'z' => 'j',
            b'q' => 'k',
            other => other as char,
        };
        push_dedup(ch);
        i += 1;
    }

    out
}

/// Returns the number of unique canonical Indian names bundled in the lexicon.
///
/// Counts directly over the embedded static string slice without allocating the
/// phonetic lookup heap index.
#[must_use]
pub fn indian_names_count() -> usize {
    *NAME_COUNT.get_or_init(|| {
        RAW_INDIAN_NAMES
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count()
    })
}

/// Zero-allocation exact check for Levenshtein distance `<= 1` between two ASCII byte slices.
fn levenshtein_le_1(a: &[u8], b: &[u8]) -> bool {
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > 1 {
        return false;
    }
    if la == lb {
        let mut diffs = 0usize;
        for (&x, &y) in a.iter().zip(b.iter()) {
            if x != y {
                diffs += 1;
                if diffs > 1 {
                    return false;
                }
            }
        }
        return true;
    }

    let (short, long) = if la < lb { (a, b) } else { (b, a) };
    let mut i = 0usize;
    while i < short.len() && short[i] == long[i] {
        i += 1;
    }
    short[i..] == long[i + 1..]
}

fn has_common_english_suffix(lower: &str) -> bool {
    lower.len() >= 6
        && [
            "ing", "tion", "sion", "ment", "ness", "able", "ible", "less", "fully", "ously",
            "ived", "ated", "ized", "ising",
        ]
        .iter()
        .any(|suf| lower.ends_with(suf))
}

fn is_all_caps_acronym(token: &str) -> bool {
    token.len() >= 2 && token.bytes().all(|b| b.is_ascii_uppercase())
}

fn is_capitalized(token: &str) -> bool {
    token.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
}

fn select_canonical_from_bucket(bucket: &[&'static str], raw_lower: &str) -> &'static str {
    if bucket.len() == 1 {
        return bucket[0];
    }
    // Prefer canonical doubled-vowel / aspirated Title-Case entry when it precedes a shorter
    // simplified spelling (e.g., "Aarav" over "Arav", "Aakash" over "Akash").
    let first = bucket[0];
    if let Some(&exact) = bucket
        .iter()
        .find(|&&name| name.eq_ignore_ascii_case(raw_lower))
    {
        let first_is_canonical_expansion = first.len() == exact.len() + 1
            && (first.to_ascii_lowercase().contains("aa")
                || first.to_ascii_lowercase().contains("ee")
                || first.to_ascii_lowercase().contains("oo")
                || first.to_ascii_lowercase().contains('h'));
        if first_is_canonical_expansion {
            return first;
        }
        return exact;
    }
    first
}

fn find_best_fuzzy_match(
    lex: &IndianNameLexicon,
    key: &str,
    raw_lower: &str,
) -> Option<&'static str> {
    if key.len() < 5 {
        return None;
    }
    let kb = key.as_bytes();
    let prefix = [kb[0], kb[1]];
    let suffix = [kb[kb.len() - 2], kb[kb.len() - 1]];

    let mut best: Option<(&'static str, usize)> = None;
    let mut inspect_list = |indices: &[u32]| {
        for &idx in indices {
            let cand_key = &lex.fuzzy_keys[idx as usize];
            if cand_key.len().abs_diff(key.len()) <= 1 && levenshtein_le_1(kb, cand_key.as_bytes())
            {
                if let Some(bucket) = lex.by_key.get(cand_key.as_ref()) {
                    let cand_name = select_canonical_from_bucket(bucket, raw_lower);
                    let score = cand_name.len().abs_diff(raw_lower.len());
                    let is_better = match best {
                        None => true,
                        Some((best_name, best_score)) => {
                            score < best_score || (score == best_score && cand_name < best_name)
                        }
                    };
                    if is_better {
                        best = Some((cand_name, score));
                    }
                }
            }
        }
    };

    if let Some(list) = lex.fuzzy_by_prefix2.get(&prefix) {
        inspect_list(list);
    }
    if let Some(list) = lex.fuzzy_by_suffix2.get(&suffix) {
        inspect_list(list);
    }

    best.map(|(name, _)| name)
}

#[derive(Clone, Copy)]
struct TokenSpan<'a> {
    raw: &'a str,
}

fn tokenize_ascii_words(transcript: &str) -> Vec<TokenSpan<'_>> {
    let mut tokens = Vec::new();
    let bytes = transcript.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && !bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i > start {
            tokens.push(TokenSpan {
                raw: &transcript[start..i],
            });
        }
    }
    tokens
}

/// Returns up to `max_results` phonetically matched Indian names from `raw_transcript`,
/// skipping stopwords and deduplicating against `user_dictionary`.
///
/// When the raw spoken spelling differs from the canonical Indian name, populates
/// `DictionaryEntry::phonetic_hint` with the raw token/bigram so the cleanup LLM
/// knows the exact mapping.
#[must_use]
pub fn match_indian_names(
    raw_transcript: &str,
    user_dictionary: &[DictionaryEntry],
    max_results: usize,
) -> Vec<DictionaryEntry> {
    if max_results == 0 || raw_transcript.trim().is_empty() {
        return Vec::new();
    }

    with_lexicon(|lex| {
        let stops = stopwords();

        let mut seen_terms: HashSet<String> = user_dictionary
            .iter()
            .map(|e| e.term.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();

        let tokens = tokenize_ascii_words(raw_transcript);
        let mut results = Vec::new();
        let mut consumed_indices = vec![false; tokens.len()];

        // Pass 1: Adjacent bigrams (e.g., "Prithvi raj" -> "Prithviraj", "Abi manyu" -> "Abhimanyu").
        for i in 0..tokens.len().saturating_sub(1) {
            if results.len() >= max_results {
                break;
            }
            let t1 = tokens[i].raw;
            let t2 = tokens[i + 1].raw;
            if is_all_caps_acronym(t1) || is_all_caps_acronym(t2) {
                continue;
            }
            let l1 = t1.to_ascii_lowercase();
            let l2 = t2.to_ascii_lowercase();
            if l1.len() < 2
                || l2.len() < 2
                || stops.contains(l1.as_str())
                || stops.contains(l2.as_str())
            {
                continue;
            }
            if l1.len() + l2.len() < 6 {
                continue;
            }

            let joined_lower = format!("{l1}{l2}");
            let key = indian_phonetic_key(&joined_lower);
            if key.len() < 5 {
                continue;
            }

            if let Some(bucket) = lex.by_key.get(key.as_str()) {
                let canonical = select_canonical_from_bucket(bucket, &joined_lower);
                let canonical_lower = canonical.to_ascii_lowercase();
                if seen_terms.insert(canonical_lower) {
                    let raw_bigram = format!("{t1} {t2}");
                    results.push(DictionaryEntry {
                        term: canonical.to_owned(),
                        phonetic_hint: Some(raw_bigram),
                    });
                    consumed_indices[i] = true;
                    consumed_indices[i + 1] = true;
                }
            }
        }

        // Pass 2: Individual tokens (exact phonetic bucket first, then bounded Levenshtein <= 1 for key len >= 5).
        for (idx, tok) in tokens.iter().enumerate() {
            if results.len() >= max_results {
                break;
            }
            if consumed_indices[idx] {
                continue;
            }
            let raw = tok.raw;
            if is_all_caps_acronym(raw) {
                continue;
            }
            let lower = raw.to_ascii_lowercase();
            if stops.contains(lower.as_str()) {
                continue;
            }

            // Ultra-short tokens (< 3 chars, e.g. "Om") require explicit capitalization & exact match.
            if lower.len() < 3 {
                if !is_capitalized(raw) {
                    continue;
                }
                let key = indian_phonetic_key(&lower);
                if let Some(bucket) = lex.by_key.get(key.as_str()) {
                    if let Some(&exact) = bucket.iter().find(|&&n| n.eq_ignore_ascii_case(&lower)) {
                        if seen_terms.insert(exact.to_ascii_lowercase()) {
                            results.push(DictionaryEntry {
                                term: exact.to_owned(),
                                phonetic_hint: None,
                            });
                        }
                    }
                }
                continue;
            }

            let key = indian_phonetic_key(&lower);
            if key.len() < 3 {
                continue;
            }

            let matched = if let Some(bucket) = lex.by_key.get(key.as_str()) {
                Some(select_canonical_from_bucket(bucket, &lower))
            } else if key.len() >= 5 && (is_capitalized(raw) || !has_common_english_suffix(&lower))
            {
                find_best_fuzzy_match(lex, &key, &lower)
            } else {
                None
            };

            if let Some(canonical) = matched {
                let canonical_lower = canonical.to_ascii_lowercase();
                if seen_terms.insert(canonical_lower) {
                    let phonetic_hint = if canonical.eq_ignore_ascii_case(raw) {
                        None
                    } else {
                        Some(raw.to_owned())
                    };
                    results.push(DictionaryEntry {
                        term: canonical.to_owned(),
                        phonetic_hint,
                    });
                }
            }
        }

        results
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Instant;

    static LEXICON_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn bundled_lexicon_loads_over_5000_unique_indian_names() {
        let count = indian_names_count();
        assert!(
            count > 5_000,
            "expected > 5,000 bundled Indian names, got {count}"
        );
        for name in [
            "Aabhas",
            "Siddharth",
            "Abhimanyu",
            "Yudhishthir",
            "Aishwarya",
            "Zoya",
        ] {
            let matches = match_indian_names(name, &[], 8);
            assert!(
                matches.iter().any(|e| e.term == name),
                "expected bundled lexicon to contain `{name}`"
            );
        }
    }

    #[test]
    fn phonetic_key_folds_indian_english_asr_confusions() {
        assert_eq!(indian_phonetic_key("Siddharth"), "sidart");
        assert_eq!(
            indian_phonetic_key("Siddharth"),
            indian_phonetic_key("Sidarth")
        );
        assert_eq!(
            indian_phonetic_key("Abhishek"),
            indian_phonetic_key("Abishek")
        );
        assert_eq!(indian_phonetic_key("Aarav"), "arav");
        assert_eq!(indian_phonetic_key("Aarav"), indian_phonetic_key("Arav"));
        assert_eq!(
            indian_phonetic_key("Yudhishthir"),
            indian_phonetic_key("Yudhistir")
        );
        assert_eq!(
            indian_phonetic_key("Aishwarya"),
            indian_phonetic_key("Aishvarya")
        );
        assert_eq!(indian_phonetic_key("Akshay"), indian_phonetic_key("Axai"));
    }

    #[test]
    fn misspelled_indian_names_and_bigrams_recover_canonical_spellings() {
        let cases = [
            ("Please tell Sidarth to join", "Siddharth", Some("Sidarth")),
            ("Call Abishek tomorrow", "Abhishek", Some("Abishek")),
            ("Ask Arav for the notes", "Aarav", Some("Arav")),
            (
                "Prithvi raj sent the file",
                "Prithviraj",
                Some("Prithvi raj"),
            ),
            ("Tell Abi manyu to wait", "Abhimanyu", Some("Abi manyu")),
            (
                "Yudhistir finished the task",
                "Yudhishthir",
                Some("Yudhistir"),
            ),
            ("Aishvarya called earlier", "Aishwarya", Some("Aishvarya")),
        ];

        for (transcript, expected_term, expected_hint) in cases {
            let matches = match_indian_names(transcript, &[], 8);
            let found = matches.iter().find(|e| e.term == expected_term);
            assert!(
                found.is_some(),
                "transcript `{transcript}` should recover `{expected_term}`, got {matches:?}"
            );
            assert_eq!(
                found.unwrap().phonetic_hint.as_deref(),
                expected_hint,
                "expected phonetic hint for `{expected_term}`"
            );
        }
    }

    #[test]
    fn zero_false_positives_on_normal_english_and_hinglish_sentences() {
        let clean_sentences = [
            "Yeah, it will pass all the phases, all the rest.",
            "yaar kal 5 baje VS Code mein API debug karenge",
            "Please check git status and push the clean code to main branch.",
            "Tomorrow morning we should test the error handling and save the config file.",
            "bhai aaj shaam ko meeting rakh lete hain aur project review karte hain",
        ];

        for sentence in clean_sentences {
            let matches = match_indian_names(sentence, &[], 8);
            assert!(
                matches.is_empty(),
                "expected 0 false positives for `{sentence}`, got {matches:?}"
            );
        }
    }

    #[test]
    fn user_dictionary_takes_priority_and_max_results_is_respected() {
        let user_dict = vec![DictionaryEntry {
            term: "Siddharth".into(),
            phonetic_hint: Some("Sid".into()),
        }];
        let matches = match_indian_names("Sidarth and Abishek and Aishvarya", &user_dict, 8);
        assert!(
            !matches.iter().any(|e| e.term == "Siddharth"),
            "user dictionary entries must not be duplicated"
        );
        assert!(matches.iter().any(|e| e.term == "Abhishek"));
        assert!(matches.iter().any(|e| e.term == "Aishwarya"));

        let capped = match_indian_names(
            "Sidarth Abishek Aishvarya Yudhistir Arav Aabhas Zoya Prithviraj Abhimanyu",
            &[],
            3,
        );
        assert_eq!(capped.len(), 3);
    }

    #[test]
    fn thirty_word_transcript_matching_completes_under_15ms_even_in_debug() {
        let _lock = LEXICON_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Warm up lazy index first.
        let _ = indian_names_count();
        let _ = match_indian_names("Aabhas", &[], 1);

        let transcript = "Hey team please ask Sidarth and Abishek to review the API pull request \
            before tomorrow evening because Aishvarya and Prithvi raj need the updated Rust build \
            ready for testing with Zoya";

        let start = Instant::now();
        let matches = match_indian_names(transcript, &[], 8);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

        assert!(matches.len() >= 4);
        assert!(
            elapsed_ms < 15.0,
            "30-word phonetic retrieval took {elapsed_ms:.2} ms (limit < 15 ms)"
        );
    }

    #[test]
    fn indian_names_count_is_zero_heap_and_cache_unloads_and_reloads() {
        let _lock = LEXICON_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // Hold a write guard to prove count does not touch LEXICON without racing other tests.
        unload_indian_names_cache();
        let guard = LEXICON.write().expect("lexicon write lock");
        assert!(guard.is_none());
        let count = indian_names_count();
        assert!(count > 5_000, "expected > 5,000 names, got {count}");
        assert!(
            guard.is_none(),
            "indian_names_count must not allocate LEXICON"
        );
        drop(guard);

        let first = match_indian_names("Sidarth", &[], 4);
        assert!(first.iter().any(|e| e.term == "Siddharth"));
        assert!(is_indian_names_cache_loaded());

        unload_indian_names_cache();

        let second = match_indian_names("Abishek", &[], 4);
        assert!(second.iter().any(|e| e.term == "Abhishek"));
    }
}
