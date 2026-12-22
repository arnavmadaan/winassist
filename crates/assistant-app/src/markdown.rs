//! Just enough Markdown for model answers: paragraphs, headings, lists, code
//! and bold. Anything else is shown as typed.

use crate::theme::{pal, semi};
use eframe::egui::{
    self, Color32, FontId, Frame, Margin, RichText, ScrollArea, Ui,
    text::{LayoutJob, TextFormat},
};

#[derive(Debug, PartialEq)]
enum Block<'a> {
    Text(String),
    Heading(&'a str),
    /// Marker ("•" or "3."), nesting depth, text.
    Item(String, usize, &'a str),
    /// Code, or a table (its columns only line up in a fixed-width font).
    Code(String),
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut out: Vec<Block> = vec![];
    let mut code: Option<String> = None;
    let mut fresh = true; // the next plain line starts a new paragraph
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with("```") {
            match code.take() {
                Some(c) => out.push(Block::Code(c)),
                None => code = Some(String::new()),
            }
            fresh = true;
            continue;
        }
        if let Some(c) = &mut code {
            if !c.is_empty() {
                c.push('\n');
            }
            c.push_str(line);
            continue;
        }
        if t.is_empty() {
            fresh = true;
            continue;
        }
        let depth = (line.len() - t.len()) / 2;
        if let Some(h) = heading(t) {
            out.push(Block::Heading(h));
            fresh = true;
        } else if let Some((mark, rest)) = item(t) {
            out.push(Block::Item(mark, depth, rest));
            fresh = true;
        } else if t.starts_with('|') {
            match out.last_mut() {
                Some(Block::Code(c)) if !fresh => {
                    c.push('\n');
                    c.push_str(t);
                }
                _ => out.push(Block::Code(t.into())),
            }
            fresh = false;
        } else {
            match out.last_mut() {
                Some(Block::Text(p)) if !fresh => {
                    p.push('\n');
                    p.push_str(line);
                }
                _ => out.push(Block::Text(line.into())),
            }
            fresh = false;
        }
    }
    // Still streaming, or never closed.
    if let Some(c) = code {
        out.push(Block::Code(c));
    }
    out
}

fn heading(t: &str) -> Option<&str> {
    let rest = t.trim_start_matches('#');
    let n = t.len() - rest.len();
    (1..=6).contains(&n).then_some(rest)?.strip_prefix(' ')
}

fn item(t: &str) -> Option<(String, &str)> {
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(("•".into(), r));
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let rest = t[digits..].strip_prefix(". ")?;
    (1..=3)
        .contains(&digits)
        .then(|| (format!("{}.", &t[..digits]), rest))
}

/// (text, bold, code) pieces of one paragraph.
fn spans(text: &str) -> Vec<(&str, bool, bool)> {
    let mut out = vec![];
    let mut rest = text;
    let mut plain = 0; // bytes of `rest` that are ordinary text so far
    while let Some(c) = rest[plain..].chars().next() {
        let at = &rest[plain..];
        let hit = [("**", true, false), ("`", false, true)]
            .into_iter()
            .find_map(|(m, bold, code)| {
                let inner = at.strip_prefix(m)?;
                let end = inner.find(m)?;
                let s = &inner[..end];
                (!s.is_empty() && !s.contains('\n') && (code || s.trim() == s)).then_some((
                    s,
                    bold,
                    code,
                    m.len() * 2 + end,
                ))
            });
        match hit {
            Some((s, bold, code, len)) => {
                if plain > 0 {
                    out.push((&rest[..plain], false, false));
                }
                out.push((s, bold, code));
                rest = &rest[plain + len..];
                plain = 0;
            }
            None => plain += c.len_utf8(),
        }
    }
    if !rest.is_empty() {
        out.push((rest, false, false));
    }
    out
}

fn job(ui: &Ui, text: &str, size: f32, color: Color32) -> LayoutJob {
    let p = pal(ui);
    let mut j = LayoutJob::default();
    for (s, bold, code) in spans(text) {
        let mut f = TextFormat::simple(
            match (bold, code) {
                (_, true) => FontId::monospace(size - 1.5),
                (true, _) => semi(size),
                // Short results are set large, and large type is heavy.
                _ if size > 20.0 => semi(size),
                _ => FontId::proportional(size),
            },
            color,
        );
        f.line_height = Some(size * if size > 20.0 { 1.2 } else { 1.42 });
        if code {
            f.background = p.field;
        }
        j.append(s, 0.0, f);
    }
    j
}

pub fn show(ui: &mut Ui, text: &str, size: f32) {
    let p = pal(ui);
    ui.spacing_mut().item_spacing.y = 6.0;
    for (i, b) in blocks(text).iter().enumerate() {
        match b {
            Block::Text(t) => {
                let j = job(ui, t, size, p.ink);
                ui.add(egui::Label::new(j).wrap());
            }
            Block::Heading(t) => {
                if i > 0 {
                    ui.add_space(4.0);
                }
                let bare = t.replace("**", "");
                ui.label(RichText::new(bare).font(crate::theme::display(size + 2.0)));
            }
            Block::Item(mark, depth, t) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(2.0 + 16.0 * (*depth).min(4) as f32);
                    ui.label(job(ui, mark, size, p.muted));
                    let j = job(ui, t, size, p.ink);
                    ui.add(egui::Label::new(j).wrap());
                });
            }
            Block::Code(c) => {
                Frame::new()
                    .fill(p.field)
                    .stroke(egui::Stroke::new(2.0, p.ink))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ScrollArea::horizontal()
                            .id_salt(("code", i))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(RichText::new(c).monospace().size(size - 1.5))
                                        .extend(),
                                );
                            });
                    });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_blocks() {
        let b = blocks(
            "Hi\nthere\n\n## Next\n- one\n  - two\n10. ten\n```sh\na\n\nb\n```\n|a|b|\n|1|2|",
        );
        assert_eq!(
            b,
            vec![
                Block::Text("Hi\nthere".into()),
                Block::Heading("Next"),
                Block::Item("•".into(), 0, "one"),
                Block::Item("•".into(), 1, "two"),
                Block::Item("10.".into(), 0, "ten"),
                Block::Code("a\n\nb".into()),
                Block::Code("|a|b|\n|1|2|".into()),
            ]
        );
    }

    #[test]
    fn half_streamed_and_odd_text_survives() {
        assert_eq!(blocks("```\nlet x"), vec![Block::Code("let x".into())]);
        assert_eq!(blocks("#hashtag"), vec![Block::Text("#hashtag".into())]);
        for s in ["2 ** 3 ** 4", "*.exe and `open", "**", "``", "a**é"] {
            let joined: String = spans(s).iter().map(|x| x.0).collect();
            assert_eq!(joined, s);
        }
    }

    #[test]
    fn finds_bold_and_code() {
        assert_eq!(
            spans("run `a**b**` and **stop** é"),
            vec![
                ("run ", false, false),
                ("a**b**", false, true),
                (" and ", false, false),
                ("stop", true, false),
                (" é", false, false),
            ]
        );
    }
}
