//! Pure-Rust voice-routed typing parser and Windows application resolver.
//!
//! Ported from `reference/Sources/VoiceRoutingCore.swift` and adapted for Windows
//! executables (`windowsterminal.exe`, `code.exe`, `chrome.exe`, `whatsapp.exe`, etc.)
//! with zero external regex crates.

/// A running desktop application visible to the voice router.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRouteApp {
    /// Human-readable display name / window title stem (e.g. `"Visual Studio Code"`, `"Terminal"`).
    pub name: String,
    /// Executable filename (e.g. `"Code.exe"`, `"WindowsTerminal.exe"`).
    pub process_name: String,
    /// Win32 `HWND` encoded as `isize` (`0` in tests or when unavailable).
    pub window_handle: isize,
}

/// An installed or launchable Windows application that can be started on demand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchableApp {
    /// Human-readable display name (e.g. `"Notepad"`, `"Visual Studio Code"`).
    pub name: String,
    /// Expected executable filename when running (e.g. `"notepad.exe"`, `"Code.exe"`).
    pub process_name: String,
    /// Safe target passed directly to `ShellExecuteW` (`.lnk`, `.exe`, or registered URI like `ms-settings:`).
    pub launch_target: String,
}

/// Parsed standalone launch command (e.g. `"Open Chrome"`, `"Launch resume.pdf"`, `"Open Downloads"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceLaunchCommand {
    pub raw_target: String,
    pub normalized_target: String,
    pub explicit_file_hint: bool,
}

/// Destination resolved by `VoiceRouting`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceRouteDestination {
    /// Bring this running app window to the foreground and paste into its focused field.
    App(VoiceRouteApp),
    /// Launch this closed app, wait briefly for its window, and deliver the routed text.
    LaunchApp(LaunchableApp),
    /// Open a Google search for the text in the default browser.
    GoogleSearch,
}

/// A resolved voice routing decision: destination plus cleaned text payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRoute {
    pub destination: VoiceRouteDestination,
    pub text: String,
}

/// An unvalidated `(target, text)` parse candidate extracted from a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceRouteCandidate {
    pub target: String,
    pub text: String,
}

/// Pure voice-routing parser, normalizer, and Windows executable alias resolver.
pub struct VoiceRouting;

const FILLER_STARTERS: &[&str] = &["okay", "ok", "hey", "so", "alright", "now"];
const VERBS: &[&str] = &[
    "search for",
    "search",
    "type",
    "write",
    "paste",
    "put",
    "send",
    "enter",
    "google",
];
const PRONOUN_HEADS: &[&str] = &["the following", "this", "that", "it"];
const PRONOUN_TAILS: &[&str] = &["message", "thing", "text", "one"];
const PREPOSITIONS: &[&str] = &["inside", "into", "in", "on", "to"];
const GOOGLE_NAMES: &[&str] = &["google", "google search", "google com", "google.com"];
const LAUNCH_VERBS: &[&str] = &["open", "launch", "start"];
const BLOCKED_FILE_EXTENSIONS: &[&str] = &[
    // Windows executables, scripts, installers & shortcuts
    "exe",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "msc",
    "msi",
    "msp",
    "scr",
    "com",
    "pif",
    "reg",
    "hta",
    "dll",
    "cpl",
    "jar",
    "lnk",
    "url",
    // macOS bundles, scripts, installers & kernel/library binaries
    "app",
    "command",
    "sh",
    "zsh",
    "bash",
    "pkg",
    "dmg",
    "scpt",
    "applescript",
    "workflow",
    "action",
    "mobileconfig",
    "kext",
    "dylib",
];
const GENERIC_NON_APP_TARGETS: &[&str] = &[
    "this",
    "that",
    "these",
    "those",
    "it",
    "here",
    "there",
    "me",
    "him",
    "her",
    "them",
    "us",
    "you",
    "my",
    "your",
    "our",
    "their",
    "one",
    "two",
    "all",
    "some",
    "any",
    "something",
    "anything",
    "everything",
    "nothing",
    "someone",
    "everyone",
    "box",
    "field",
    "input",
    "text",
    "line",
    "page",
    "screen",
    "window",
    "tab",
    "app",
    "application",
    "file",
    "folder",
    "directory",
    "document",
    "message",
    "chat",
    "email",
    "new",
    "current",
    "active",
    "same",
    "other",
    "next",
    "last",
    "first",
    "windows",
    "microsoft",
    "system",
    "start",
    "open",
    "close",
    "type",
    "write",
];
const TERMINAL_PROCESSES: &[&str] = &[
    // Windows
    "windowsterminal.exe",
    "wt.exe",
    "pwsh.exe",
    "powershell.exe",
    "cmd.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "wezterm.exe",
    "mintty.exe",
    "warp.exe",
    "hyper.exe",
    // macOS
    "terminal",
    "iterm2",
    "iterm",
    "ghostty",
    "kitty",
    "warp",
    "alacritty",
    "wezterm-gui",
    "hyper",
];

impl VoiceRouting {
    /// Returns a route when `transcript` is a voice-routing command whose target
    /// matches a running app (or Google). Returns `None` for ordinary dictation so
    /// phrases like `"Let's discuss this in Slack tomorrow."` are never routed.
    #[must_use]
    pub fn route(transcript: &str, running_apps: &[VoiceRouteApp]) -> Option<VoiceRoute> {
        for candidate in Self::candidates(transcript) {
            let text = Self::clean_text(&candidate.text);
            if text.is_empty() {
                continue;
            }
            if let Some(destination) = Self::resolve(&candidate.target, running_apps) {
                return Some(VoiceRoute { destination, text });
            }
        }
        None
    }

    /// Resolves a voice routing command against running apps first, and falls back to
    /// matching an installed/closed app (`VoiceRouteDestination::LaunchApp`) so commands
    /// like `"type in Notepad, hello"` work even when Notepad is closed.
    #[must_use]
    pub fn route_or_launch(
        transcript: &str,
        running_apps: &[VoiceRouteApp],
        installed_apps: &[LaunchableApp],
    ) -> Option<VoiceRoute> {
        if let Some(route) = Self::route(transcript, running_apps) {
            return Some(route);
        }
        for candidate in Self::candidates(transcript) {
            let text = Self::clean_text(&candidate.text);
            if text.is_empty() {
                continue;
            }
            if let Some(app) =
                Self::resolve_launchable_app_inner(&candidate.target, installed_apps, false)
            {
                return Some(VoiceRoute {
                    destination: VoiceRouteDestination::LaunchApp(app),
                    text,
                });
            }
        }
        None
    }

    /// Parses a standalone voice launch command such as `"Open Chrome"`, `"Launch VS Code"`,
    /// `"Hey please open Downloads"`, `"Open resume.pdf"`, or `"Open file notes"`.
    #[must_use]
    pub fn parse_launch_command(transcript: &str) -> Option<VoiceLaunchCommand> {
        let mut rest = transcript.trim();
        if rest.is_empty() {
            return None;
        }
        rest = strip_filler(rest);
        let mut matched_verb = false;
        for &verb in LAUNCH_VERBS {
            if let Some(after) = strip_ci_word(rest, verb) {
                rest = after.trim_start();
                matched_verb = true;
                break;
            }
        }
        if !matched_verb || rest.is_empty() {
            return None;
        }

        // Optional leading article/possessive ("the", "my").
        for art in ["the", "my"] {
            if let Some(after) = strip_ci_word(rest, art) {
                rest = after.trim_start();
                break;
            }
        }

        let mut explicit_file_hint = false;
        // Optional noun qualifier ("file", "document", "folder", "directory", "app", "application").
        for (noun, is_file_noun) in [
            ("file", true),
            ("document", true),
            ("folder", true),
            ("directory", true),
            ("application", false),
            ("app", false),
        ] {
            if let Some(after) = strip_ci_word(rest, noun) {
                explicit_file_hint = is_file_noun;
                rest = after.trim_start();
                break;
            }
        }

        let raw_target = rest
            .trim()
            .trim_end_matches(['.', '!', '?', ',', ';', ':'])
            .trim_matches(['"', '\u{201C}', '\u{201D}', '\'', '\u{2018}', '\u{2019}'])
            .trim();
        if raw_target.is_empty() {
            return None;
        }

        let looks_like_path = raw_target.contains('\\') || raw_target.contains('/');
        if !looks_like_path && raw_target.split_whitespace().count() > 6 {
            return None;
        }

        if looks_like_path || has_extension_like_suffix(raw_target) {
            explicit_file_hint = true;
        }

        let normalized_target = Self::normalize(raw_target);
        if normalized_target.is_empty() && !looks_like_path {
            return None;
        }
        if !looks_like_path && !explicit_file_hint && is_generic_non_app_target(&normalized_target)
        {
            return None;
        }

        Some(VoiceLaunchCommand {
            raw_target: raw_target.to_owned(),
            normalized_target,
            explicit_file_hint,
        })
    }

    /// Resolves a spoken app name against launchable Windows apps (closed or installed).
    #[must_use]
    pub fn resolve_launchable_app(
        spoken: &str,
        installed_apps: &[LaunchableApp],
    ) -> Option<LaunchableApp> {
        Self::resolve_launchable_app_inner(spoken, installed_apps, true)
    }

    fn resolve_launchable_app_inner(
        spoken: &str,
        installed_apps: &[LaunchableApp],
        allow_prefix: bool,
    ) -> Option<LaunchableApp> {
        let full = Self::normalize_with_suffix(spoken, false);
        let stripped = Self::normalize(spoken);
        if full != stripped {
            if let Some(hit) = resolve_launchable_key(&full, installed_apps, allow_prefix) {
                return Some(hit);
            }
        }
        resolve_launchable_key(&stripped, installed_apps, allow_prefix)
    }

    /// Returns known Windows executable names associated with a launchable app's display name
    /// so `yap-win` can match real running processes even for AUMID / `.lnk` entries.
    #[must_use]
    pub fn alias_processes_for_app_name(name: &str) -> &'static [&'static str] {
        let full = Self::normalize_with_suffix(name, false);
        if let Some(exes) = alias_processes(&full) {
            return exes;
        }
        let stripped = Self::normalize(name);
        if let Some(exes) = alias_processes(&stripped) {
            return exes;
        }
        &[]
    }

    /// Maps spoken standard Windows folder names to their `%USERPROFILE%` subfolder name
    /// (`""` represents the user profile root itself).
    #[must_use]
    pub fn known_folder_key(normalized_target: &str) -> Option<&'static str> {
        match normalized_target.trim() {
            "desktop" => Some("Desktop"),
            "downloads" | "download" => Some("Downloads"),
            "documents" | "document" | "docs" => Some("Documents"),
            "pictures" | "picture" | "photos" => Some("Pictures"),
            "music" => Some("Music"),
            "videos" | "video" => Some("Videos"),
            "movies" | "movie" => Some("Movies"),
            "applications" => Some("Applications"),
            "home" | "user folder" | "home folder" => Some(""),
            _ => None,
        }
    }

    /// Converts spoken trailing file extension words (e.g. `"resume pdf"` -> `"resume.pdf"`)
    /// while leaving existing `.ext` filenames or paths untouched.
    #[must_use]
    pub fn normalize_spoken_file_query(raw_target: &str) -> String {
        let trimmed = raw_target.trim();
        if trimmed.is_empty()
            || trimmed.contains('\\')
            || trimmed.contains('/')
            || has_extension_like_suffix(trimmed)
        {
            return trimmed.to_owned();
        }

        let words: Vec<&str> = trimmed.split_whitespace().collect();
        if words.len() >= 2 {
            let last = words[words.len() - 1].to_ascii_lowercase();
            let mapped_ext = match last.as_str() {
                "pdf" => Some("pdf"),
                "txt" | "text" => Some("txt"),
                "doc" => Some("doc"),
                "docx" => Some("docx"),
                "ppt" => Some("ppt"),
                "pptx" => Some("pptx"),
                "xls" => Some("xls"),
                "xlsx" => Some("xlsx"),
                "png" => Some("png"),
                "jpg" => Some("jpg"),
                "jpeg" => Some("jpeg"),
                "md" | "markdown" => Some("md"),
                "csv" => Some("csv"),
                "json" => Some("json"),
                _ => None,
            };
            if let Some(ext) = mapped_ext {
                let stem = words[..words.len() - 1].join(" ");
                if !stem.is_empty() {
                    return format!("{stem}.{ext}");
                }
            }
        }
        trimmed.to_owned()
    }

    /// Returns `true` for executable, script, installer, or shortcut extensions that
    /// Yap refuses to open automatically by voice for safety.
    #[must_use]
    pub fn is_blocked_file_extension(ext: &str) -> bool {
        let clean = ext.trim().trim_start_matches('.').to_ascii_lowercase();
        !clean.is_empty() && BLOCKED_FILE_EXTENSIONS.contains(&clean.as_str())
    }

    /// Extracts all candidate `(target, text)` splits across the 4 command forms:
    /// `leading_with_delimiter`, `leading_no_delimiter` (longest-match `3..=1` words),
    /// `wrapped`, and `trailing`.
    #[must_use]
    pub fn candidates(transcript: &str) -> Vec<VoiceRouteCandidate> {
        let input = transcript.trim();
        if input.is_empty() {
            return Vec::new();
        }

        let mut found = Vec::new();

        if let Some(c) = parse_leading_with_delimiter(input) {
            found.push(c);
        }
        found.extend(parse_leading_no_delimiter(input));
        found.extend(parse_wrapped(input));
        if let Some(c) = parse_trailing(input) {
            found.push(c);
        }

        found
    }

    /// Resolves a spoken target name against Google and currently running Windows apps.
    #[must_use]
    pub fn resolve(spoken: &str, running_apps: &[VoiceRouteApp]) -> Option<VoiceRouteDestination> {
        // Try "whats app" as spoken before stripping a trailing "app" suffix.
        let full = Self::normalize_with_suffix(spoken, false);
        let stripped = Self::normalize(spoken);
        if full != stripped {
            if let Some(hit) = resolve_key(&full, running_apps) {
                return Some(hit);
            }
        }
        resolve_key(&stripped, running_apps)
    }

    /// Normalizes a spoken or window app name (lowercases, removes punctuation,
    /// strips trailing `"app"`/`"application"`/`"window"`/`"tab"` and leading `"the "`).
    #[must_use]
    pub fn normalize(s: &str) -> String {
        Self::normalize_with_suffix(s, true)
    }

    /// Normalizes a spoken or window app name with optional trailing app-noun suffix stripping.
    #[must_use]
    pub fn normalize_with_suffix(s: &str, strip_suffix: bool) -> String {
        let mut collapsed = String::with_capacity(s.len());
        let mut prev_space = false;
        for ch in s.to_lowercase().chars() {
            let kept = ch.is_alphanumeric() || matches!(ch, '.' | ' ' | '+' | '&' | '\'');
            let mapped = if kept { ch } else { ' ' };
            if mapped.is_whitespace() {
                if !prev_space {
                    collapsed.push(' ');
                    prev_space = true;
                }
            } else {
                collapsed.push(mapped);
                prev_space = false;
            }
        }

        let mut t = collapsed.trim_matches([' ', '.']).to_owned();
        if strip_suffix {
            for suffix in [" app", " application", " window", " tab"] {
                if let Some(stripped) = t.strip_suffix(suffix) {
                    t = stripped.to_owned();
                }
            }
        }
        if let Some(stripped) = t.strip_prefix("the ") {
            t = stripped.to_owned();
        }
        t
    }

    /// Trims surrounding whitespace, quotes, and leading/trailing clause punctuation from routed text.
    #[must_use]
    pub fn clean_text(s: &str) -> String {
        let trimmed = s.trim();
        let unquoted = trimmed.trim_matches([
            '"', '\u{201C}', '\u{201D}', '\'', '\u{2018}', '\u{2019}', ' ', ',', ';', ':',
        ]);
        unquoted.trim().to_owned()
    }

    /// Returns `true` when `process_name` is a known Windows or macOS terminal executable
    /// (case-insensitive, with or without `.exe`). Terminal destinations receive
    /// spoken commands verbatim (without prose cleanup).
    #[must_use]
    pub fn is_terminal(process_name: &str) -> bool {
        let trimmed = process_name.trim();
        if trimmed.is_empty() {
            return false;
        }
        let base = trimmed
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(trimmed)
            .to_ascii_lowercase();
        let without_app = base.strip_suffix(".app").unwrap_or(&base);
        if TERMINAL_PROCESSES.contains(&without_app) {
            return true;
        }
        let with_exe = if without_app.ends_with(".exe") {
            without_app.to_owned()
        } else {
            format!("{without_app}.exe")
        };
        TERMINAL_PROCESSES.contains(&with_exe.as_str())
    }
}

fn alias_processes(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "terminal" | "command line" | "shell" => Some(&[
            "windowsterminal.exe",
            "wt.exe",
            "pwsh.exe",
            "powershell.exe",
            "cmd.exe",
            "alacritty.exe",
            "wezterm-gui.exe",
            "terminal",
            "iterm2",
            "ghostty",
        ]),
        "windows terminal" | "wt" => Some(&["windowsterminal.exe", "wt.exe"]),
        "iterm" | "iterm2" => Some(&["iterm2", "iterm"]),
        "ghostty" => Some(&["ghostty"]),
        "powershell" | "pwsh" => Some(&["pwsh.exe", "powershell.exe", "windowsterminal.exe"]),
        "command prompt" | "cmd" => Some(&["cmd.exe", "windowsterminal.exe"]),
        "alacritty" => Some(&["alacritty.exe", "alacritty"]),
        "wezterm" => Some(&["wezterm-gui.exe", "wezterm-gui"]),
        "browser" => Some(&[
            "chrome.exe",
            "msedge.exe",
            "brave.exe",
            "firefox.exe",
            "safari",
            "arc",
        ]),
        "safari" => Some(&["safari"]),
        "arc" => Some(&["arc"]),
        "chrome" | "google chrome" => Some(&["chrome.exe", "google chrome"]),
        "edge" | "microsoft edge" => Some(&["msedge.exe", "microsoft edge"]),
        "brave" => Some(&["brave.exe", "brave browser"]),
        "firefox" => Some(&["firefox.exe", "firefox"]),
        "vs code" | "vscode" | "visual studio code" | "code" => {
            Some(&["code.exe", "visual studio code", "code", "electron"])
        }
        "cursor" => Some(&["cursor.exe", "cursor"]),
        "xcode" => Some(&["xcode"]),
        "word" | "microsoft word" => Some(&["winword.exe", "microsoft word"]),
        "whatsapp" | "whats app" => Some(&["whatsapp.exe", "whatsapp.root.exe", "whatsapp"]),
        "discord" => Some(&["discord.exe", "discord"]),
        "slack" => Some(&["slack.exe", "slack"]),
        "notepad" | "notes" => Some(&["notepad.exe", "notes"]),
        "textedit" => Some(&["textedit"]),
        "preview" => Some(&["preview"]),
        "messages" | "imessage" => Some(&["messages"]),
        "outlook" | "mail" => Some(&["outlook.exe", "olk.exe", "mail"]),
        "calculator" | "calc" => Some(&["calc.exe", "calculatorapp.exe", "calculator"]),
        "spotify" => Some(&["spotify.exe", "spotify:", "spotify"]),
        "paint" | "ms paint" | "mspaint" => Some(&["mspaint.exe"]),
        "settings" | "windows settings" | "system settings" | "system preferences" => Some(&[
            "systemsettings.exe",
            "ms-settings:",
            "system settings",
            "system preferences",
        ]),
        "explorer" | "file explorer" | "files" | "finder" => Some(&["explorer.exe", "finder"]),
        "activity monitor" => Some(&["activity monitor"]),
        "snipping tool" => Some(&["snippingtool.exe"]),
        "task manager" => Some(&["taskmgr.exe"]),
        "excel" | "microsoft excel" => Some(&["excel.exe"]),
        "powerpoint" | "microsoft powerpoint" => Some(&["powerpnt.exe"]),
        "obsidian" => Some(&["obsidian.exe"]),
        "notion" => Some(&["notion.exe"]),
        "telegram" => Some(&["telegram.exe"]),
        "vlc" => Some(&["vlc.exe"]),
        "claude" => Some(&["claude.exe"]),
        "chatgpt" => Some(&["chatgpt.exe", "codex.exe"]),
        "android studio" => Some(&["studio64.exe"]),
        "docker" | "docker desktop" => Some(&["docker desktop.exe"]),
        "antigravity" | "antigravity ide" => Some(&["antigravity.exe"]),
        "clock" => Some(&["time.exe"]),
        "camera" => Some(&["windowscamera.exe"]),
        "photos" => Some(&["microsoft.photos.exe", "photos.exe"]),
        "store" | "microsoft store" => Some(&["winstore.app.exe"]),
        _ => None,
    }
}

fn is_generic_non_app_target(key: &str) -> bool {
    GENERIC_NON_APP_TARGETS.contains(&key.trim())
}

fn alias_display_names(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "chrome" | "google chrome" => Some(&["google chrome", "chrome"]),
        "vs code" | "vscode" | "visual studio code" | "code" => {
            Some(&["visual studio code", "vs code"])
        }
        "edge" | "microsoft edge" => Some(&["microsoft edge", "edge"]),
        "word" | "microsoft word" => Some(&["word", "microsoft word"]),
        "excel" | "microsoft excel" => Some(&["excel", "microsoft excel"]),
        "powerpoint" | "microsoft powerpoint" => Some(&["powerpoint", "microsoft powerpoint"]),
        "terminal" | "command line" | "shell" | "windows terminal" | "wt" => Some(&[
            "terminal",
            "windows terminal",
            "powershell",
            "command prompt",
            "iterm2",
            "ghostty",
        ]),
        "iterm" | "iterm2" => Some(&["iterm2", "iterm"]),
        "ghostty" => Some(&["ghostty"]),
        "safari" => Some(&["safari"]),
        "arc" => Some(&["arc"]),
        "xcode" => Some(&["xcode"]),
        "finder" => Some(&["finder"]),
        "messages" | "imessage" => Some(&["messages"]),
        "textedit" => Some(&["textedit"]),
        "preview" => Some(&["preview"]),
        "activity monitor" => Some(&["activity monitor"]),
        "powershell" | "pwsh" => Some(&["powershell", "windows powershell", "terminal"]),
        "cmd" | "command prompt" => Some(&["command prompt"]),
        "whatsapp" | "whats app" => Some(&["whatsapp"]),
        "discord" => Some(&["discord"]),
        "spotify" => Some(&["spotify"]),
        "notepad" | "notes" => Some(&["notepad", "notes"]),
        "calculator" | "calc" => Some(&["calculator"]),
        "settings" | "windows settings" | "system settings" | "system preferences" => {
            Some(&["settings", "system settings", "system preferences"])
        }
        "paint" | "ms paint" | "mspaint" => Some(&["paint"]),
        "explorer" | "file explorer" | "files" => Some(&["file explorer", "finder"]),
        "snipping tool" => Some(&["snipping tool"]),
        "task manager" => Some(&["task manager"]),
        "brave" => Some(&["brave"]),
        "firefox" => Some(&["firefox"]),
        "cursor" => Some(&["cursor"]),
        "claude" => Some(&["claude"]),
        "chatgpt" => Some(&["chatgpt"]),
        "android studio" => Some(&["android studio"]),
        "docker" | "docker desktop" => Some(&["docker desktop", "docker"]),
        "obsidian" => Some(&["obsidian"]),
        "notion" => Some(&["notion"]),
        "telegram" => Some(&["telegram"]),
        "vlc" => Some(&["vlc media player", "vlc"]),
        "slack" => Some(&["slack"]),
        "outlook" | "mail" => Some(&["outlook", "outlook (new)", "mail"]),
        "antigravity" | "antigravity ide" => Some(&["antigravity", "antigravity ide"]),
        "clock" => Some(&["clock"]),
        "camera" => Some(&["camera"]),
        "photos" => Some(&["photos"]),
        "store" | "microsoft store" => Some(&["microsoft store"]),
        _ => None,
    }
}

fn has_extension_like_suffix(s: &str) -> bool {
    let base = s.rsplit(['\\', '/']).next().unwrap_or(s);
    if let Some((stem, ext)) = base.rsplit_once('.') {
        !stem.is_empty()
            && !ext.is_empty()
            && ext.len() <= 5
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
    } else {
        false
    }
}

fn resolve_launchable_key(
    key: &str,
    installed_apps: &[LaunchableApp],
    allow_prefix: bool,
) -> Option<LaunchableApp> {
    if key.len() < 2 || is_generic_non_app_target(key) {
        return None;
    }

    if let Some(aliases) = alias_processes(key) {
        for &exe in aliases {
            if let Some(app) = installed_apps.iter().find(|app| {
                matches_process_name(&app.process_name, exe)
                    || app.launch_target.eq_ignore_ascii_case(exe)
                    || matches_process_name(&app.launch_target, exe)
            }) {
                return Some(app.clone());
            }
        }
    }

    let normalized_apps: Vec<(&LaunchableApp, String)> = installed_apps
        .iter()
        .map(|app| (app, VoiceRouting::normalize(&app.name)))
        .collect();

    if let Some(display_aliases) = alias_display_names(key) {
        for &target_name in display_aliases {
            if let Some((app, _)) = normalized_apps.iter().find(|(_, norm)| norm == target_name) {
                return Some((*app).clone());
            }
        }
    }

    if let Some((app, _)) = normalized_apps.iter().find(|(_, norm)| norm == key) {
        return Some((*app).clone());
    }

    let key_char_len = key.chars().count();
    if key_char_len >= 3 {
        let key_squashed = key.replace(' ', "");
        if let Some((app, _)) = normalized_apps
            .iter()
            .find(|(_, norm)| norm.replace(' ', "") == key_squashed)
        {
            return Some((*app).clone());
        }
    }

    if allow_prefix && key_char_len >= 4 {
        let key_with_space = format!("{key} ");
        if let Some((app, _)) = normalized_apps
            .iter()
            .find(|(_, norm)| norm.starts_with(&key_with_space))
        {
            return Some((*app).clone());
        }
    }

    None
}

fn resolve_key(key: &str, running_apps: &[VoiceRouteApp]) -> Option<VoiceRouteDestination> {
    if key.len() < 2 || is_generic_non_app_target(key) {
        return None;
    }
    if GOOGLE_NAMES.contains(&key) {
        return Some(VoiceRouteDestination::GoogleSearch);
    }

    if let Some(aliases) = alias_processes(key) {
        for &exe in aliases {
            if let Some(app) = running_apps
                .iter()
                .find(|app| matches_process_name(&app.process_name, exe))
            {
                return Some(VoiceRouteDestination::App(app.clone()));
            }
        }
    }

    let normalized_apps: Vec<(&VoiceRouteApp, String)> = running_apps
        .iter()
        .map(|app| (app, VoiceRouting::normalize(&app.name)))
        .collect();

    if let Some((app, _)) = normalized_apps.iter().find(|(_, norm)| norm == key) {
        return Some(VoiceRouteDestination::App((*app).clone()));
    }

    let key_char_len = key.chars().count();
    if key_char_len >= 3 {
        let key_with_space = format!("{key} ");
        if let Some((app, _)) = normalized_apps.iter().find(|(_, norm)| {
            norm.starts_with(&key_with_space)
                || (norm.starts_with(key) && norm.chars().count().saturating_sub(key_char_len) <= 2)
        }) {
            return Some(VoiceRouteDestination::App((*app).clone()));
        }

        let key_squashed = key.replace(' ', "");
        if let Some((app, _)) = normalized_apps
            .iter()
            .find(|(_, norm)| norm.replace(' ', "") == key_squashed)
        {
            return Some(VoiceRouteDestination::App((*app).clone()));
        }
    }

    None
}

fn matches_process_name(actual: &str, expected_exe: &str) -> bool {
    let actual_base = actual
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(actual.trim());
    if actual_base.eq_ignore_ascii_case(expected_exe) {
        return true;
    }
    if let Some(stem) = expected_exe.strip_suffix(".exe") {
        if actual_base.eq_ignore_ascii_case(stem) {
            return true;
        }
    }
    false
}

fn is_word_boundary_after(rest: &str) -> bool {
    match rest.chars().next() {
        None => true,
        Some(ch) => !ch.is_alphanumeric(),
    }
}

fn strip_ci_word<'a>(input: &'a str, word: &str) -> Option<&'a str> {
    let byte_len = word.len();
    if input.len() < byte_len || !input.is_char_boundary(byte_len) {
        return None;
    }
    let head = &input[..byte_len];
    if !head.eq_ignore_ascii_case(word) {
        return None;
    }
    let tail = &input[byte_len..];
    if is_word_boundary_after(tail) {
        Some(tail)
    } else {
        None
    }
}

fn skip_leading_ws(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    if trimmed.len() < s.len() {
        Some(trimmed)
    } else {
        None
    }
}

/// Strips optional leading filler:
/// `(?:(?:ok(?:ay)?|hey|so|alright|now)[,.]?\s+)?(?:please\s+)?(?:can you\s+)?`
fn strip_filler(mut s: &str) -> &str {
    for &starter in FILLER_STARTERS {
        if let Some(after) = strip_ci_word(s, starter) {
            let after_punct = after
                .strip_prefix(',')
                .or_else(|| after.strip_prefix('.'))
                .unwrap_or(after);
            if let Some(after_ws) = skip_leading_ws(after_punct) {
                s = after_ws;
                break;
            }
        }
    }
    if let Some(after_please) = strip_ci_word(s, "please") {
        if let Some(after_ws) = skip_leading_ws(after_please) {
            s = after_ws;
        }
    }
    if let Some(after_can_you) = strip_ci_word(s, "can you") {
        if let Some(after_ws) = skip_leading_ws(after_can_you) {
            s = after_ws;
        }
    }
    s
}

fn strip_verb(s: &str) -> Option<&str> {
    for &verb in VERBS {
        if let Some(rest) = strip_ci_word(s, verb) {
            return Some(rest);
        }
    }
    None
}

fn strip_optional_pronoun(mut s: &str) -> &str {
    if let Some(after_ws) = skip_leading_ws(s) {
        for &head in PRONOUN_HEADS {
            if let Some(rest) = strip_ci_word(after_ws, head) {
                s = rest;
                break;
            }
        }
    }
    if let Some(after_ws) = skip_leading_ws(s) {
        for &tail in PRONOUN_TAILS {
            if let Some(rest) = strip_ci_word(after_ws, tail) {
                s = rest;
                break;
            }
        }
    }
    s
}

fn strip_preposition_and_optional_the(s: &str) -> Option<&str> {
    let after_ws = skip_leading_ws(s)?;
    for &prep in PREPOSITIONS {
        if let Some(after_prep) = strip_ci_word(after_ws, prep) {
            let after_prep_ws = skip_leading_ws(after_prep)?;
            let after_the = strip_ci_word(after_prep_ws, "the")
                .and_then(skip_leading_ws)
                .unwrap_or(after_prep_ws);
            return Some(after_the);
        }
    }
    None
}

fn is_target_char(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, ' ' | '.' | '+' | '&' | '\'' | '-')
}

fn is_valid_target(s: &str) -> bool {
    let trimmed = s.trim();
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_alphanumeric() {
        return false;
    }
    let count = 1 + chars.clone().count();
    count <= 41 && chars.all(is_target_char)
}

fn is_delimiter_char(ch: char) -> bool {
    matches!(ch, ',' | ':' | ';' | '.' | '-' | '\u{2013}' | '\u{2014}')
}

/// Form 1: `"type in terminal, git status"` / `"Type in Terminal: npm run dev"` /
/// `"Type this in WhatsApp. Running ten minutes late, sorry!"`
fn parse_leading_with_delimiter(input: &str) -> Option<VoiceRouteCandidate> {
    let after_filler = strip_filler(input);
    let after_verb = strip_verb(after_filler)?;
    let after_pronoun = strip_optional_pronoun(after_verb);
    let rest = strip_preposition_and_optional_the(after_pronoun)?;

    // Scan left-to-right (lazy target match) for a delimiter run followed by non-empty payload.
    let mut iter = rest.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        if !is_delimiter_char(ch) {
            continue;
        }
        // Keep internal dots (e.g. `google.com`) and hyphenated words (e.g. `wezterm-gui`)
        // intact unless followed by whitespace or another delimiter.
        let prev_is_space = idx > 0 && rest[..idx].ends_with(char::is_whitespace);
        let next_ch = iter.peek().map(|&(_, c)| c);
        if (ch == '.' || ch == '-') && !prev_is_space && next_ch.is_some_and(char::is_alphanumeric)
        {
            continue;
        }

        let target_raw = rest[..idx].trim();
        if !is_valid_target(target_raw) {
            continue;
        }

        let mut end = idx + ch.len_utf8();
        while let Some(&(next_idx, next_c)) = iter.peek() {
            if is_delimiter_char(next_c) {
                end = next_idx + next_c.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        let text_raw = rest[end..].trim();
        if !text_raw.is_empty() {
            return Some(VoiceRouteCandidate {
                target: target_raw.to_owned(),
                text: text_raw.to_owned(),
            });
        }
    }

    None
}

/// Form 2: `"type in visual studio code fix the login bug"` (no delimiter: try 3..=1 words).
fn parse_leading_no_delimiter(input: &str) -> Vec<VoiceRouteCandidate> {
    let after_filler = strip_filler(input);
    let Some(after_verb) = strip_verb(after_filler) else {
        return Vec::new();
    };
    let after_pronoun = strip_optional_pronoun(after_verb);
    let Some(rest) = strip_preposition_and_optional_the(after_pronoun) else {
        return Vec::new();
    };

    let words: Vec<&str> = rest.split_whitespace().collect();
    if words.len() < 2 {
        return Vec::new();
    }

    let max_n = 3.min(words.len() - 1);
    let mut out = Vec::with_capacity(max_n);
    for n in (1..=max_n).rev() {
        out.push(VoiceRouteCandidate {
            target: words[..n].join(" "),
            text: words[n..].join(" "),
        });
    }
    out
}

/// Form 3: `"Type hello world in terminal."` / `"Search best biryani near me on Google"`
fn parse_wrapped(input: &str) -> Vec<VoiceRouteCandidate> {
    let after_filler = strip_filler(input);
    let Some(after_verb) = strip_verb(after_filler) else {
        return Vec::new();
    };
    let Some(body_raw) = skip_leading_ws(after_verb) else {
        return Vec::new();
    };
    let body =
        body_raw.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?'));
    if body.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for (idx, ch) in body.char_indices() {
        if !ch.is_whitespace() {
            continue;
        }
        let text_part = body[..idx].trim();
        if text_part.is_empty() {
            continue;
        }
        if let Some(target_raw) = strip_preposition_and_optional_the(&body[idx..]) {
            let target = target_raw.trim();
            if is_valid_target(target) {
                out.push(VoiceRouteCandidate {
                    target: target.to_owned(),
                    text: text_part.to_owned(),
                });
            }
        }
    }
    out
}

/// Form 4: `"Can we push the call to Friday, send it on WhatsApp."`
fn parse_trailing(input: &str) -> Option<VoiceRouteCandidate> {
    let trimmed =
        input.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '!' | '?'));
    if trimmed.is_empty() {
        return None;
    }

    let is_sep = |c: char| c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':');

    let mut in_sep = false;
    let mut sep_start = 0usize;

    for (idx, ch) in trimmed.char_indices() {
        if is_sep(ch) {
            if !in_sep {
                sep_start = idx;
                in_sep = true;
            }
            continue;
        }

        if in_sep {
            in_sep = false;
            let prefix = trimmed[..sep_start].trim();
            if prefix.is_empty() {
                continue;
            }
            let mut tail = &trimmed[idx..];
            if let Some(after_and) = strip_ci_word(tail, "and").and_then(skip_leading_ws) {
                tail = after_and;
            }
            if let Some(after_then) = strip_ci_word(tail, "then").and_then(skip_leading_ws) {
                tail = after_then;
            }
            if let Some(after_verb) = strip_verb(tail) {
                let after_pronoun = strip_optional_pronoun(after_verb);
                if let Some(target_raw) = strip_preposition_and_optional_the(after_pronoun) {
                    let target = target_raw.trim();
                    if is_valid_target(target) {
                        return Some(VoiceRouteCandidate {
                            target: target.to_owned(),
                            text: prefix.to_owned(),
                        });
                    }
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, process_name: &str, hwnd: isize) -> VoiceRouteApp {
        VoiceRouteApp {
            name: name.to_owned(),
            process_name: process_name.to_owned(),
            window_handle: hwnd,
        }
    }

    fn standard_running_apps() -> (
        VoiceRouteApp,
        VoiceRouteApp,
        VoiceRouteApp,
        VoiceRouteApp,
        VoiceRouteApp,
        Vec<VoiceRouteApp>,
    ) {
        let terminal = app("Terminal", "WindowsTerminal.exe", 101);
        let whatsapp = app("WhatsApp", "WhatsApp.exe", 102);
        let slack = app("Slack", "slack.exe", 103);
        let vscode = app("Visual Studio Code", "Code.exe", 104);
        let chrome = app("Google Chrome", "chrome.exe", 105);
        let running = vec![
            terminal.clone(),
            whatsapp.clone(),
            slack.clone(),
            vscode.clone(),
            chrome.clone(),
        ];
        (terminal, whatsapp, slack, vscode, chrome, running)
    }

    #[test]
    fn ports_all_reference_voice_routing_assertions() {
        let (terminal, whatsapp, slack, vscode, chrome, running) = standard_running_apps();

        let expect_route = |said: &str, destination: VoiceRouteDestination, text: &str| {
            assert_eq!(
                VoiceRouting::route(said, &running),
                Some(VoiceRoute {
                    destination,
                    text: text.to_owned(),
                }),
                "for transcript `{said}`"
            );
        };

        let expect_no_route = |said: &str| {
            assert_eq!(
                VoiceRouting::route(said, &running),
                None,
                "expected no route for `{said}`"
            );
        };

        // Leading command with a delimiter, as Whisper usually punctuates it.
        expect_route(
            "Okay, type in terminal, git status",
            VoiceRouteDestination::App(terminal.clone()),
            "git status",
        );
        expect_route(
            "Type in Terminal: npm run dev",
            VoiceRouteDestination::App(terminal.clone()),
            "npm run dev",
        );
        expect_route(
            "Type this in WhatsApp. Running ten minutes late, sorry!",
            VoiceRouteDestination::App(whatsapp.clone()),
            "Running ten minutes late, sorry!",
        );

        // Leading command without a delimiter: longest matching app name wins.
        expect_route(
            "type in visual studio code fix the login bug",
            VoiceRouteDestination::App(vscode.clone()),
            "fix the login bug",
        );
        expect_route(
            "write in slack standup is moved to eleven",
            VoiceRouteDestination::App(slack.clone()),
            "standup is moved to eleven",
        );

        // Wrapped and trailing forms.
        expect_route(
            "Type hello world in terminal.",
            VoiceRouteDestination::App(terminal.clone()),
            "hello world",
        );
        expect_route(
            "Search best biryani near me on Google",
            VoiceRouteDestination::GoogleSearch,
            "best biryani near me",
        );
        expect_route(
            "Type this thing in Google: cheap flights to Goa",
            VoiceRouteDestination::GoogleSearch,
            "cheap flights to Goa",
        );
        expect_route(
            "Can we push the call to Friday, send it on WhatsApp.",
            VoiceRouteDestination::App(whatsapp.clone()),
            "Can we push the call to Friday",
        );

        // Aliases resolve to a running app.
        expect_route(
            "type in the browser: notype.so",
            VoiceRouteDestination::App(chrome.clone()),
            "notype.so",
        );
        expect_route(
            "type in vs code, refactor this",
            VoiceRouteDestination::App(vscode.clone()),
            "refactor this",
        );

        // Ordinary dictation must never be routed.
        expect_no_route("Let's discuss this in Slack tomorrow.");
        expect_no_route("I'll see you in Paris next week.");
        expect_no_route("Please type faster in the meeting.");
        expect_no_route("Type in Figma, change the button color"); // Figma is not running
        expect_no_route("type in terminal"); // nothing to type
        expect_no_route("");

        // Normalization & resolution.
        assert_eq!(VoiceRouting::normalize("The WhatsApp app."), "whatsapp");
        assert_eq!(
            VoiceRouting::resolve("whats app", &running),
            Some(VoiceRouteDestination::App(whatsapp.clone()))
        );
        assert_eq!(
            VoiceRouting::resolve("google", &[]),
            Some(VoiceRouteDestination::GoogleSearch)
        );
        assert_eq!(VoiceRouting::resolve("terminal", &[]), None);
        assert!(VoiceRouting::is_terminal("WindowsTerminal.exe"));
        assert!(!VoiceRouting::is_terminal("WhatsApp.exe"));
    }

    #[test]
    fn windows_executable_aliases_and_terminal_detection_are_case_insensitive() {
        for exe in [
            "windowsterminal.exe",
            "WindowsTerminal.EXE",
            "wt.exe",
            "pwsh.exe",
            "powershell.exe",
            "cmd.exe",
            "alacritty.exe",
            "wezterm-gui.exe",
        ] {
            assert!(
                VoiceRouting::is_terminal(exe),
                "expected `{exe}` to be detected as terminal"
            );
        }

        for non_term in [
            "code.exe",
            "cursor.exe",
            "chrome.exe",
            "msedge.exe",
            "brave.exe",
            "firefox.exe",
            "winword.exe",
            "whatsapp.exe",
            "discord.exe",
            "slack.exe",
            "notepad.exe",
            "outlook.exe",
            "olk.exe",
        ] {
            assert!(
                !VoiceRouting::is_terminal(non_term),
                "expected `{non_term}` NOT to be detected as terminal"
            );
        }

        let windows_apps = vec![
            app("Microsoft Edge", "msedge.exe", 201),
            app("Discord", "DISCORD.EXE", 202),
            app("Notepad", "notepad.exe", 203),
            app("Outlook (new)", "olk.exe", 204),
            app("Microsoft Word", "WINWORD.EXE", 205),
            app("Cursor", "Cursor.exe", 206),
            app("PowerShell", "pwsh.exe", 207),
        ];

        assert_eq!(
            VoiceRouting::route("type in the browser: rust-lang.org", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[0].clone()),
                text: "rust-lang.org".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("send in discord: gg everyone", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[1].clone()),
                text: "gg everyone".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("write in notes: buy coffee", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[2].clone()),
                text: "buy coffee".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("type in mail: See attached", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[3].clone()),
                text: "See attached".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("paste in word: Executive Summary", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[4].clone()),
                text: "Executive Summary".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("type in cursor: explain this error", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[5].clone()),
                text: "explain this error".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route("enter in terminal: cargo test", &windows_apps),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::App(windows_apps[6].clone()),
                text: "cargo test".into(),
            })
        );
    }

    #[test]
    fn launch_command_parsing_closed_app_routing_and_extension_safety() {
        let installed = vec![
            LaunchableApp {
                name: "Google Chrome".into(),
                process_name: "chrome.exe".into(),
                launch_target: "chrome.exe".into(),
            },
            LaunchableApp {
                name: "Notepad".into(),
                process_name: "notepad.exe".into(),
                launch_target: "notepad.exe".into(),
            },
            LaunchableApp {
                name: "Visual Studio Code".into(),
                process_name: "Code.exe".into(),
                launch_target: "code.exe".into(),
            },
            LaunchableApp {
                name: "Calculator".into(),
                process_name: "calc.exe".into(),
                launch_target: "calc.exe".into(),
            },
        ];

        assert_eq!(
            VoiceRouting::parse_launch_command("Open Chrome"),
            Some(VoiceLaunchCommand {
                raw_target: "Chrome".into(),
                normalized_target: "chrome".into(),
                explicit_file_hint: false,
            })
        );
        assert_eq!(
            VoiceRouting::parse_launch_command("Launch Visual Studio Code."),
            Some(VoiceLaunchCommand {
                raw_target: "Visual Studio Code".into(),
                normalized_target: "visual studio code".into(),
                explicit_file_hint: false,
            })
        );
        assert_eq!(
            VoiceRouting::parse_launch_command("Hey please open Downloads"),
            Some(VoiceLaunchCommand {
                raw_target: "Downloads".into(),
                normalized_target: "downloads".into(),
                explicit_file_hint: false,
            })
        );
        assert_eq!(
            VoiceRouting::known_folder_key("downloads"),
            Some("Downloads")
        );
        assert_eq!(VoiceRouting::known_folder_key("desktop"), Some("Desktop"));
        assert_eq!(VoiceRouting::known_folder_key("home"), Some(""));

        let file_cmd = VoiceRouting::parse_launch_command("Open resume.pdf").unwrap();
        assert_eq!(file_cmd.raw_target, "resume.pdf");
        assert!(file_cmd.explicit_file_hint);

        let spoken_ext = VoiceRouting::parse_launch_command("Open resume pdf").unwrap();
        assert_eq!(
            VoiceRouting::normalize_spoken_file_query(&spoken_ext.raw_target),
            "resume.pdf"
        );

        let explicit = VoiceRouting::parse_launch_command("Open file notes").unwrap();
        assert_eq!(explicit.raw_target, "notes");
        assert!(explicit.explicit_file_hint);

        assert_eq!(
            VoiceRouting::route_or_launch("Type in Notepad, buy milk", &[], &installed),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::LaunchApp(installed[1].clone()),
                text: "buy milk".into(),
            })
        );
        assert_eq!(
            VoiceRouting::resolve_launchable_app("calc", &installed),
            Some(installed[3].clone())
        );

        assert!(VoiceRouting::parse_launch_command("Let's open a discussion about this").is_none());
        assert!(VoiceRouting::parse_launch_command(
            "Please open the door and let everyone come into the conference room now"
        )
        .is_none());
        assert!(VoiceRouting::parse_launch_command("Good morning everyone").is_none());

        for ext in ["exe", ".BAT", "ps1", "vbs", "cmd", "msi", "dll", "lnk"] {
            assert!(
                VoiceRouting::is_blocked_file_extension(ext),
                "expected `{ext}` to be blocked"
            );
        }
        for safe in ["pdf", "txt", "docx", "xlsx", "pptx", "png", "md", "csv"] {
            assert!(
                !VoiceRouting::is_blocked_file_extension(safe),
                "expected `{safe}` to be allowed"
            );
        }
    }

    #[test]
    fn rejects_generic_pronouns_and_resolves_aumid_display_aliases() {
        let tricky_installed = vec![
            LaunchableApp {
                name: "This PC".into(),
                process_name: "This PC.exe".into(),
                launch_target: "aumid:Microsoft.Windows.Computer".into(),
            },
            LaunchableApp {
                name: "Box".into(),
                process_name: "Box.exe".into(),
                launch_target: "aumid:Box.Box".into(),
            },
            LaunchableApp {
                name: "Google Chrome".into(),
                process_name: "Google Chrome.exe".into(),
                launch_target: "aumid:Chrome".into(),
            },
            LaunchableApp {
                name: "Visual Studio Code".into(),
                process_name: "Visual Studio Code.exe".into(),
                launch_target: "aumid:Microsoft.VisualStudioCode".into(),
            },
            LaunchableApp {
                name: "Word".into(),
                process_name: "WINWORD.EXE".into(),
                launch_target: "aumid:Microsoft.Office.WINWORD.EXE.15".into(),
            },
            LaunchableApp {
                name: "Calculator".into(),
                process_name: "Calculator.exe".into(),
                launch_target: "aumid:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
            },
            LaunchableApp {
                name: "WhatsApp".into(),
                process_name: "WhatsApp.exe".into(),
                launch_target: "aumid:5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".into(),
            },
        ];

        let tricky_running = vec![
            app("This PC", "explorer.exe", 901),
            app("Box", "box.exe", 902),
        ];

        // Generic pronouns & UI nouns must NEVER trigger routing or app launches.
        for phrase in [
            "type in this hello world",
            "type in this, hello",
            "type hello in this",
            "write in the box hello",
            "type in it: testing",
        ] {
            assert_eq!(
                VoiceRouting::route_or_launch(phrase, &tricky_running, &tricky_installed),
                None,
                "expected no route/launch for `{phrase}`"
            );
        }
        for launch_phrase in ["open this", "open it", "open that", "open here", "open box"] {
            assert_eq!(
                VoiceRouting::parse_launch_command(launch_phrase),
                None,
                "expected parse_launch_command to reject `{launch_phrase}`"
            );
        }

        // Display-name aliases resolve cleanly even with AUMID launch targets and bogus stem exes.
        assert_eq!(
            VoiceRouting::resolve_launchable_app("Chrome", &tricky_installed)
                .map(|a| a.launch_target),
            Some("aumid:Chrome".into())
        );
        assert_eq!(
            VoiceRouting::resolve_launchable_app("VS Code", &tricky_installed)
                .map(|a| a.launch_target),
            Some("aumid:Microsoft.VisualStudioCode".into())
        );
        assert_eq!(
            VoiceRouting::resolve_launchable_app("Word", &tricky_installed)
                .map(|a| a.launch_target),
            Some("aumid:Microsoft.Office.WINWORD.EXE.15".into())
        );
        assert_eq!(
            VoiceRouting::resolve_launchable_app("Calculator", &tricky_installed)
                .map(|a| a.launch_target),
            Some("aumid:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into())
        );
        assert_eq!(
            VoiceRouting::resolve_launchable_app("WhatsApp", &tricky_installed)
                .map(|a| a.launch_target),
            Some("aumid:5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".into())
        );
        assert_eq!(
            VoiceRouting::route_or_launch("Type in VS Code, fix bug", &[], &tricky_installed),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::LaunchApp(tricky_installed[3].clone()),
                text: "fix bug".into(),
            })
        );
        assert_eq!(
            VoiceRouting::route_or_launch("Type in Chrome, github.com", &[], &tricky_installed),
            Some(VoiceRoute {
                destination: VoiceRouteDestination::LaunchApp(tricky_installed[2].clone()),
                text: "github.com".into(),
            })
        );
        assert_eq!(
            VoiceRouting::alias_processes_for_app_name("Visual Studio Code"),
            &["code.exe", "visual studio code", "code", "electron"]
        );
        assert_eq!(
            VoiceRouting::alias_processes_for_app_name("Google Chrome"),
            &["chrome.exe", "google chrome"]
        );
    }

    #[test]
    fn macos_terminals_apps_and_blocked_extensions_are_supported() {
        for proc in [
            "Terminal",
            "Terminal.app",
            "iTerm2",
            "Ghostty",
            "kitty",
            "Warp",
            "wezterm-gui",
        ] {
            assert!(
                VoiceRouting::is_terminal(proc),
                "expected `{proc}` to be recognized as a terminal"
            );
        }
        assert!(!VoiceRouting::is_terminal("Safari"));

        let mac_running = vec![
            app("Safari", "Safari", 101),
            app("Notes", "Notes", 102),
            app("Finder", "Finder", 103),
            app("iTerm2", "iTerm2", 104),
            app("Visual Studio Code", "Electron", 105),
        ];
        assert_eq!(
            VoiceRouting::route("Type in Safari, rust lang", &mac_running)
                .map(|r| (r.destination, r.text)),
            Some((
                VoiceRouteDestination::App(mac_running[0].clone()),
                "rust lang".into()
            ))
        );
        assert_eq!(
            VoiceRouting::route("Write in Notes, buy milk", &mac_running)
                .map(|r| (r.destination, r.text)),
            Some((
                VoiceRouteDestination::App(mac_running[1].clone()),
                "buy milk".into()
            ))
        );
        assert_eq!(
            VoiceRouting::route("Type in iTerm2, ls -la", &mac_running)
                .map(|r| (r.destination, r.text)),
            Some((
                VoiceRouteDestination::App(mac_running[3].clone()),
                "ls -la".into()
            ))
        );
        assert_eq!(
            VoiceRouting::route("Type in VS Code, cargo test", &mac_running)
                .map(|r| (r.destination, r.text)),
            Some((
                VoiceRouteDestination::App(mac_running[4].clone()),
                "cargo test".into()
            ))
        );
        assert_eq!(VoiceRouting::known_folder_key("movies"), Some("Movies"));
        assert_eq!(
            VoiceRouting::known_folder_key("applications"),
            Some("Applications")
        );
        for ext in ["app", "command", "sh", "zsh", "pkg", "dmg", "scpt", "dylib"] {
            assert!(
                VoiceRouting::is_blocked_file_extension(ext),
                "expected `.{ext}` to be blocked"
            );
        }
    }
}
