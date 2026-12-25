//! Discs of tinted glass for the model picker: the mark of a provider, the kind of a model.
//! The marks in `logos/` are from Simple Icons (CC0 1.0).
use super::*;
use tezbar_ui::tokens::Tokens;

macro_rules! line {
    ($body:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">"##,
            $body,
            "</svg>"
        )
    };
}
const PLUG: &str = line!(r#"<path d="M12 22v-5M9 8V2M15 8V2M18 8v5a4 4 0 0 1-4 4h-4a4 4 0 0 1-4-4V8Z"/>"#);

fn provider(id: &str) -> (u32, &'static str) {
    match id {
        "openai" => (0x10a37f, include_str!("logos/openai.svg")),
        "deepseek" => (0x4d6bfe, include_str!("logos/deepseek.svg")),
        "gemini" => (0x3b82f6, include_str!("logos/gemini.svg")),
        "anthropic" => (0xd97757, include_str!("logos/anthropic.svg")),
        "ollama" => (0x71717a, include_str!("logos/ollama.svg")),
        "copilot" => (0x8b5cf6, include_str!("logos/copilot.svg")),
        "opencode" => (0xf59e0b, include_str!("logos/opencode.svg")),
        "antigravity" => (
            0x06b6d4,
            line!(r#"<path d="M4 20C8 20 8 4 12 4s4 16 8 16"/>"#),
        ),
        "tokenrouter" => (
            0xec4899,
            line!(
                r#"<circle cx="6" cy="19" r="3"/><path d="M9 19h8.5a3.5 3.5 0 0 0 0-7h-11a3.5 3.5 0 0 1 0-7H15"/><circle cx="18" cy="5" r="3"/>"#
            ),
        ),
        "openai-compatible" => (0x64748b, PLUG),
        _ => (0x6366f1, PLUG),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Thinking,
    Code,
    Media,
    Lite,
    Fast,
    Large,
    Plain,
}
/// What sets a model apart from its siblings, as far as its name tells.
pub(super) fn kind(model: &str) -> Kind {
    let model = model.to_lowercase();
    let has = |words: &[&str]| {
        model
            .split(|c: char| !c.is_alphanumeric())
            .any(|part| words.contains(&part))
    };
    if has(&["thinking", "think", "reasoning", "reasoner", "r1", "o1", "o3", "o4"]) {
        Kind::Thinking
    } else if has(&["code", "coder", "codex", "codestral", "devstral"]) {
        Kind::Code
    } else if has(&["image", "audio", "tts", "whisper", "speech", "live", "video"]) {
        Kind::Media
    } else if has(&["lite", "mini", "nano", "small", "tiny", "haiku"]) {
        Kind::Lite
    } else if has(&["flash", "fast", "turbo", "instant"]) {
        Kind::Fast
    } else if has(&["pro", "max", "ultra", "large", "opus", "high", "xhigh"]) {
        Kind::Large
    } else {
        Kind::Plain
    }
}
fn model(id: &str) -> (u32, &'static str) {
    match kind(id) {
        Kind::Thinking => (
            0x8b5cf6,
            line!(
                r#"<path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5M9 18h6M10 22h4"/>"#
            ),
        ),
        Kind::Code => (
            0x22c55e,
            line!(r#"<path d="m18 16 4-4-4-4M6 8l-4 4 4 4M14.5 4l-5 16"/>"#),
        ),
        Kind::Media => (
            0xec4899,
            line!(r#"<path d="M2 10v3M6 6v11M10 3v18M14 8v7M18 5v13M22 10v3"/>"#),
        ),
        Kind::Lite => (
            0x14b8a6,
            line!(
                r#"<path d="M12.67 19a2 2 0 0 0 1.416-.588l6.154-6.172a6 6 0 0 0-8.49-8.49L5.586 9.914A2 2 0 0 0 5 11.328V18a1 1 0 0 0 1 1zM16 8 2 22M17.5 15H9"/>"#
            ),
        ),
        Kind::Fast => (
            0xf59e0b,
            line!(
                r#"<path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/>"#
            ),
        ),
        Kind::Large => (
            0x6366f1,
            line!(r#"<path d="M6 3h12l4 6-10 13L2 9ZM11 3 8 9l4 13 4-13-3-6M2 9h20"/>"#),
        ),
        Kind::Plain => (
            0x64748b,
            line!(
                r#"<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16ZM3.3 7 12 12l8.7-5M12 22V12"/>"#
            ),
        ),
    }
}
fn disc((color, data): (u32, &'static str), edge: f32, t: Tokens) -> Div {
    icons::disc(color, edge, t).child(
        svg()
            .data(data.as_bytes())
            .size(px((edge * 0.58).round()))
            .text_color(icons::disc_ink(color, t.light)),
    )
}
pub(super) fn provider_disc(id: &str, edge: f32, t: Tokens) -> Div {
    disc(provider(id), edge, t)
}
pub(super) fn model_disc(id: &str, edge: f32, t: Tokens) -> Div {
    disc(model(id), edge, t)
}

#[cfg(test)]
mod tests {
    use super::{Kind, kind};
    #[::core::prelude::v1::test]
    fn the_kind_of_a_model_is_read_from_whole_words_of_its_name() {
        for (id, expected) in [
            ("gemini-2.5-flash-thinking", Kind::Thinking),
            ("gemini-3.5-flash-lite", Kind::Lite),
            ("tab_jump_flash_lite_preview", Kind::Lite),
            ("gemini-3-flash", Kind::Fast),
            ("gemini-4-hydrogen-tiered-xhigh", Kind::Large),
            ("claude-opus-4", Kind::Large),
            ("qwen2.5-coder:7b", Kind::Code),
            // "mini" and "pro" are parts of these words, not words of them.
            ("gemini-4-carbon-disabled", Kind::Plain),
            ("prototype", Kind::Plain),
        ] {
            assert_eq!(kind(id), expected, "{id}");
        }
    }
}
