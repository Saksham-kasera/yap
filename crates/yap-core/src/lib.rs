//! Pure-Rust core logic for Yap.
//!
//! This crate intentionally has zero OS, audio-hardware, or network dependencies
//! so every state machine, parser, prompt-injection guard, and insertion rule
//! can be unit-tested deterministically and instantaneously.

pub mod config;
pub mod identity;
pub mod insertion;
pub mod insights;
pub mod lexicon;
pub mod notch;
pub mod pipeline;
pub mod prompts;
pub mod routing;
pub mod security;
pub mod shortcut;
pub mod snippets;
pub mod traits;
pub mod transcript;
pub mod wer;
