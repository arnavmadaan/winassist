//! Provider-neutral image handling for multimodal messages.
//!
//! * [`prepare`]: applied by every provider right before serializing: drops
//!   images on assistant messages, strips them for text-only models, and
//!   hoists tool-result images into a user message for providers that don't
//!   accept images in tool results.
//! * [`prune`]: applied by the agent to its history so old screenshots and
//!   window snapshots don't blow up the context (and the bill).

use super::{Message, Role};
use std::borrow::Cow;

/// Placeholder for an image a text-only model can't see.
pub const NO_VISION_NOTE: &str = "[image omitted: the current model does not accept images]";
/// Placeholder for an old screenshot removed from history.
pub const PRUNED_IMAGE_NOTE: &str = "[screenshot removed to save context]";

/// Make `messages` acceptable for a provider. Borrowed when nothing changes.
pub fn prepare(
    messages: &[Message],
    supports_images: bool,
    tool_images: bool,
) -> Cow<'_, [Message]> {
    let needs_work = messages.iter().any(|m| {
        !m.images.is_empty()
            && (!supports_images
                || m.role == Role::Assistant
                || m.role == Role::System
                || (m.role == Role::Tool && !tool_images))
    });
    if !needs_work {
        return Cow::Borrowed(messages);
    }
    let mut out: Vec<Message> = messages.to_vec();
    for m in &mut out {
        if m.images.is_empty() {
            continue;
        }
        if matches!(m.role, Role::Assistant | Role::System) {
            m.images.clear();
        } else if !supports_images {
            m.images.clear();
            append_note(&mut m.content, NO_VISION_NOTE);
        }
    }
    if supports_images && !tool_images {
        out = hoist_tool_images(out);
    }
    Cow::Owned(out)
}

/// Move images out of tool messages into one synthetic user message placed
/// right after the run of tool results they belong to.
pub fn hoist_tool_images(messages: Vec<Message>) -> Vec<Message> {
    let mut out = Vec::with_capacity(messages.len() + 1);
    let mut pending: Vec<(String, Vec<super::ImagePart>)> = vec![];
    let flush = |out: &mut Vec<Message>, pending: &mut Vec<(String, Vec<super::ImagePart>)>| {
        if pending.is_empty() {
            return;
        }
        let ids: Vec<&str> = pending.iter().map(|(id, _)| id.as_str()).collect();
        let text = format!("[Screenshot from tool call {}]", ids.join(", "));
        let imgs = pending.drain(..).flat_map(|(_, i)| i).collect();
        out.push(Message::user(text).with_images(imgs));
    };
    for mut m in messages {
        if m.role != Role::Tool {
            flush(&mut out, &mut pending);
        }
        if m.role == Role::Tool && !m.images.is_empty() {
            let imgs = std::mem::take(&mut m.images);
            append_note(&mut m.content, "(image attached in the next user message)");
            pending.push((m.tool_call_id.clone().unwrap_or_default(), imgs));
        }
        out.push(m);
    }
    flush(&mut out, &mut pending);
    out
}

/// Replace every image with a note. True if there was one.
pub fn strip(history: &mut [Message]) -> bool {
    let mut any = false;
    for m in history.iter_mut().filter(|m| !m.images.is_empty()) {
        m.images.clear();
        append_note(&mut m.content, NO_VISION_NOTE);
        any = true;
    }
    any
}

/// Keep only the newest `keep_images` images and the newest `keep_bulky`
/// prunable tool results (snapshots) in full; older ones are replaced by notes.
/// Returns how many items were pruned.
pub fn prune(history: &mut [Message], keep_images: usize, keep_bulky: usize) -> usize {
    let mut seen_images = 0;
    let mut seen_bulky = 0;
    let mut pruned = 0;
    for m in history.iter_mut().rev() {
        if !m.images.is_empty() {
            let n = m.images.len();
            if seen_images >= keep_images {
                m.images.clear();
                append_note(&mut m.content, PRUNED_IMAGE_NOTE);
                pruned += n;
            } else if seen_images + n > keep_images {
                let keep = keep_images - seen_images;
                m.images.truncate(keep);
                append_note(&mut m.content, PRUNED_IMAGE_NOTE);
                pruned += n - keep;
            }
            seen_images += n;
        }
        if let Some(note) = &m.prune_note {
            if seen_bulky >= keep_bulky {
                m.content = note.clone();
                m.prune_note = None;
                pruned += 1;
            } else {
                seen_bulky += 1;
            }
        }
    }
    pruned
}

/// Rough token estimate (4 chars per token, ~800 tokens per image).
pub fn estimate_tokens(history: &[Message]) -> usize {
    history
        .iter()
        .map(|m| {
            m.content.len() / 4
                + m.images.len() * 800
                + m.tool_calls
                    .iter()
                    .map(|c| c.arguments.to_string().len() / 4)
                    .sum::<usize>()
        })
        .sum()
}

fn append_note(content: &mut String, note: &str) {
    if content.contains(note) {
        return;
    }
    if !content.is_empty() {
        content.push('\n');
    }
    content.push_str(note);
}

#[cfg(test)]
mod tests {
    use super::super::{ImageDetail, ImagePart};
    use super::*;

    fn img() -> ImagePart {
        ImagePart {
            mime: "image/jpeg".into(),
            data_b64: "AAAA".into(),
            detail: ImageDetail::Auto,
        }
    }

    #[test]
    fn borrowed_when_nothing_to_do() {
        let m = vec![Message::user("hi").with_images(vec![img()])];
        assert!(matches!(prepare(&m, true, true), Cow::Borrowed(_)));
    }

    #[test]
    fn strips_for_text_only_models_and_assistants() {
        let mut a = Message::assistant("x");
        a.images.push(img());
        let m = vec![Message::user("look").with_images(vec![img()]), a];
        let p = prepare(&m, false, true);
        assert!(p.iter().all(|m| m.images.is_empty()));
        assert!(p[0].content.contains(NO_VISION_NOTE));
        let p = prepare(&m, true, true);
        assert_eq!(p[0].images.len(), 1);
        assert!(p[1].images.is_empty());
    }

    #[test]
    fn hoists_after_the_tool_run() {
        let m = vec![
            Message::user("u"),
            Message::assistant("a"),
            Message::tool_result("t1", "{}", false).with_images(vec![img()]),
            Message::tool_result("t2", "{}", false),
            Message::assistant("done"),
        ];
        let p = prepare(&m, true, false);
        assert_eq!(p.len(), 6);
        assert_eq!(p[4].role, Role::User);
        assert_eq!(p[4].content, "[Screenshot from tool call t1]");
        assert_eq!(p[4].images.len(), 1);
        assert!(p[2].images.is_empty());
        assert_eq!(p[5].role, Role::Assistant);
    }

    #[test]
    fn prune_keeps_latest_two_images_and_snapshots() {
        let snap = |n: usize| {
            let mut m = Message::tool_result(format!("s{n}"), "x".repeat(1000), false);
            m.prune_note = Some(format!("[snapshot {n} removed]"));
            m
        };
        let mut h = vec![
            Message::tool_result("1", "{}", false).with_images(vec![img()]),
            snap(1),
            Message::tool_result("2", "{}", false).with_images(vec![img()]),
            snap(2),
            Message::tool_result("3", "{}", false).with_images(vec![img()]),
            snap(3),
        ];
        let before = estimate_tokens(&h);
        assert_eq!(prune(&mut h, 2, 2), 2);
        assert!(h[0].images.is_empty() && h[0].content.contains(PRUNED_IMAGE_NOTE));
        assert_eq!(h[1].content, "[snapshot 1 removed]");
        assert_eq!(h[2].images.len(), 1);
        assert_eq!(h[3].content.len(), 1000);
        assert!(estimate_tokens(&h) < before);
        // Idempotent.
        assert_eq!(prune(&mut h, 2, 2), 0);
    }
}
