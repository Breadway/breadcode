//! Replies are Markdown. Slint draws only the inline kind, so the blocks are
//! taken apart here.

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Block {
    /// Inline Markdown that Slint's styled text takes, and the same words
    /// without any, for when it does not.
    Text {
        markup: String,
        plain: String,
        indent: u8,
        mark: String,
    },
    Heading(String),
    Code(String),
    /// Columns are padded, to be shown in the fixed width font.
    Table(String),
}

fn escape(text: &str, into: &mut String) {
    for c in text.chars() {
        if c == '<' {
            into.push_str("&lt;");
            continue;
        }
        if c == '&' {
            into.push_str("&amp;");
            continue;
        }
        if c.is_ascii_punctuation() {
            into.push('\\');
        }
        into.push(c);
    }
}

fn table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let wide: Vec<usize> = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|s| s.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    let line = |row: &Vec<String>| {
        let cells: Vec<String> = row
            .iter()
            .enumerate()
            .map(|(c, s)| format!("{s}{}", " ".repeat(wide[c] - s.chars().count())))
            .collect();
        cells.join("   ").trim_end().to_owned()
    };
    let mut out: Vec<String> = rows.iter().map(line).collect();
    if out.len() > 1 {
        let rule = "─".repeat(wide.iter().sum::<usize>() + 3 * columns.saturating_sub(1));
        out.insert(1, rule);
    }
    out.join("\n")
}

/// Bold text is drawn in `accent`, a colour such as `#71b6e0`.
pub fn blocks(source: &str, accent: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let (mut markup, mut plain) = (String::new(), String::new());
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut mark = String::new();
    let mut code: Option<String> = None;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cell: Option<String> = None;
    let mut heading = false;

    macro_rules! flush {
        () => {
            if !plain.trim().is_empty() {
                let indent = lists.len().saturating_sub(1).min(4) as u8;
                if heading {
                    out.push(Block::Heading(std::mem::take(&mut plain)));
                } else {
                    out.push(Block::Text {
                        markup: std::mem::take(&mut markup),
                        plain: std::mem::take(&mut plain),
                        indent: if lists.is_empty() { 0 } else { indent + 1 },
                        mark: std::mem::take(&mut mark),
                    });
                }
            }
            markup.clear();
            plain.clear();
        };
    }

    for event in Parser::new_ext(
        source,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH,
    ) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => {
                flush!();
                code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(text) = code.take() {
                    out.push(Block::Code(text.trim_end().to_owned()));
                }
            }
            Event::Start(Tag::Table(_)) => {
                flush!();
                rows.clear();
            }
            Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
            Event::Start(Tag::TableCell) => cell = Some(String::new()),
            Event::End(TagEnd::TableCell) => {
                if let (Some(row), Some(text)) = (rows.last_mut(), cell.take()) {
                    row.push(text);
                }
            }
            Event::End(TagEnd::Table) => out.push(Block::Table(table(&rows))),
            Event::Start(Tag::Heading { .. }) => {
                flush!();
                heading = true;
            }
            Event::End(TagEnd::Heading(_)) => {
                flush!();
                heading = false;
            }
            Event::Start(Tag::List(first)) => {
                flush!();
                lists.push(first);
            }
            Event::End(TagEnd::List(_)) => {
                flush!();
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush!();
                mark = match lists.last_mut() {
                    Some(Some(n)) => {
                        let now = format!("{n}.");
                        *n += 1;
                        now
                    }
                    _ => "•".into(),
                };
            }
            Event::End(TagEnd::Item | TagEnd::Paragraph | TagEnd::BlockQuote(_)) => {
                flush!();
            }
            Event::Start(Tag::Strong) if cell.is_none() => {
                markup.push_str(&format!("<font color=\"{accent}\">"));
            }
            Event::End(TagEnd::Strong) if cell.is_none() => markup.push_str("</font>"),
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) if cell.is_none() => {
                markup.push('*');
            }
            Event::Start(Tag::Link { dest_url, .. }) if cell.is_none() => {
                markup.push('[');
                // The address is put after the words when the link ends.
                lists_link(&mut plain, &dest_url);
            }
            Event::End(TagEnd::Link) if cell.is_none() => {
                if let Some(url) = take_link(&mut plain) {
                    markup.push_str(&format!("]({url})"));
                }
            }
            Event::Text(text) => {
                if let Some(code) = &mut code {
                    code.push_str(&text);
                } else if let Some(cell) = &mut cell {
                    cell.push_str(&text);
                } else {
                    escape(&text, &mut markup);
                    plain.push_str(&text);
                }
            }
            Event::Code(text) => {
                if let Some(cell) = &mut cell {
                    cell.push_str(&text);
                } else {
                    let ticks = if text.contains('`') { "``" } else { "`" };
                    markup.push_str(&format!("{ticks}{text}{ticks}"));
                    plain.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                markup.push(' ');
                plain.push(' ');
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                escape(&text, &mut markup);
                plain.push_str(&text);
            }
            _ => {}
        }
    }
    // A reply that is still arriving may end inside anything.
    flush!();
    if let Some(text) = code {
        out.push(Block::Code(text));
    }
    out
}

// The address of the link being read is carried at the end of the plain text,
// between marks that no reply holds, until the link ends.
fn lists_link(plain: &mut String, url: &str) {
    plain.push('\u{1}');
    plain.push_str(&url.replace([')', '(', ' ', '\u{1}', '\u{2}'], ""));
    plain.push('\u{2}');
}

fn take_link(plain: &mut String) -> Option<String> {
    let from = plain.find('\u{1}')?;
    let to = plain[from..].find('\u{2}')? + from;
    let url = plain[from + 1..to].to_owned();
    plain.replace_range(from..=to, "");
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_taken_apart() {
        let all = blocks(
            "## Title\n\nOne **two** `x`.\n\n1. a\n2. b\n\n```sh\nls\n```\n\n| a | bb |\n|---|---|\n| ccc | d |\n",
            "#123456",
        );
        assert_eq!(all[0], Block::Heading("Title".into()));
        let Block::Text { markup, plain, .. } = &all[1] else {
            panic!()
        };
        assert_eq!(markup, "One <font color=\"#123456\">two</font> `x`\\.");
        assert_eq!(plain, "One two x.");
        let Block::Text { mark, indent, .. } = &all[3] else {
            panic!()
        };
        assert_eq!((mark.as_str(), *indent), ("2.", 1));
        assert_eq!(all[4], Block::Code("ls".into()));
        assert_eq!(all[5], Block::Table("a     bb\n────────\nccc   d".into()));
    }

    #[test]
    fn links_keep_their_address_and_an_unfinished_reply_shows() {
        let all = blocks("see [here](https://a.b/c) now", "#000000");
        let Block::Text { markup, plain, .. } = &all[0] else {
            panic!()
        };
        assert_eq!(markup, "see [here](https://a.b/c) now");
        assert_eq!(plain, "see here now");
        assert_eq!(
            blocks("```\nhalf", "#000000"),
            vec![Block::Code("half".into())]
        );
    }
}
