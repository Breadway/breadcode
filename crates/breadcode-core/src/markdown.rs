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
    Table(Table),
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

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct Cell {
    pub markup: String,
    pub plain: String,
}

#[derive(Debug, PartialEq, Eq, Clone, Default)]
pub struct Table {
    /// The first row is the heading. Every row has a cell for every column.
    pub rows: Vec<Vec<Cell>>,
    /// The share of the width each column gets, roughly in characters.
    pub widths: Vec<u16>,
}

fn table(mut rows: Vec<Vec<Cell>>) -> Table {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    for row in &mut rows {
        row.resize_with(columns, || Cell {
            markup: String::new(),
            plain: String::new(),
        });
    }
    let widths = (0..columns)
        .map(|c| {
            let cells = || rows.iter().map(|r| r[c].plain.as_str());
            let longest = cells().map(|s| s.chars().count()).max().unwrap_or(0);
            let word = cells()
                .flat_map(str::split_whitespace)
                .map(|w| w.chars().count())
                .max()
                .unwrap_or(0);
            // A long column wraps rather than squeezing the others, and a
            // short one keeps its longest word whole.
            longest.clamp(4, 40).max(word.min(28)) as u16
        })
        .collect();
    Table { rows, widths }
}

/// Stands for the colour of bold text, for the window to fill in. Fonts such as
/// Varela Round have no bold face, so weight alone would not show.
pub const BOLD: &str = "@bold";

/// With `breaks`, a line ends where it was typed, as people expect of their own.
pub fn blocks(source: &str, breaks: bool) -> Vec<Block> {
    let mut out = Vec::new();
    let (mut markup, mut plain) = (String::new(), String::new());
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut mark = String::new();
    let mut code: Option<String> = None;
    let mut rows: Vec<Vec<Cell>> = Vec::new();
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

    for event in Parser::new_ext(source, Options::ENABLE_TABLES) {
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
            Event::End(TagEnd::TableCell) => {
                if let Some(row) = rows.last_mut() {
                    row.push(Cell {
                        markup: std::mem::take(&mut markup),
                        plain: std::mem::take(&mut plain),
                    });
                }
            }
            Event::End(TagEnd::Table) => {
                out.push(Block::Table(table(std::mem::take(&mut rows))));
            }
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
            Event::End(
                TagEnd::Item | TagEnd::Paragraph | TagEnd::BlockQuote(_) | TagEnd::HtmlBlock,
            ) => {
                flush!();
            }
            Event::Start(Tag::Strong) => {
                markup.push_str(&format!("<font color=\"{BOLD}\">**"));
            }
            Event::End(TagEnd::Strong) => markup.push_str("**</font>"),
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => {
                markup.push('*');
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                markup.push('[');
                // The address is put after the words when the link ends.
                lists_link(&mut plain, &dest_url);
            }
            Event::End(TagEnd::Link) => {
                if let Some(url) = take_link(&mut plain) {
                    markup.push_str(&format!("]({url})"));
                }
            }
            Event::Text(text) => {
                if let Some(code) = &mut code {
                    code.push_str(&text);
                } else {
                    escape(&text, &mut markup);
                    plain.push_str(&text);
                }
            }
            Event::Code(text) => {
                let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let ticks = "`".repeat(longest + 1);
                let pad = if text.starts_with('`')
                    || text.ends_with('`')
                    || (text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty())
                {
                    " "
                } else {
                    ""
                };
                markup.push_str(&format!("{ticks}{pad}{text}{pad}{ticks}"));
                plain.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak => {
                let end = if breaks { '\n' } else { ' ' };
                markup.push(end);
                plain.push(end);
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
    if !rows.is_empty() {
        out.push(Block::Table(table(rows)));
    }
    if let Some(text) = code {
        out.push(Block::Code(text));
    }
    out
}

// The address of the link being read is carried at the end of the plain text,
// between marks that no reply holds, until the link ends.
fn lists_link(plain: &mut String, url: &str) {
    plain.push('\u{1}');
    plain.push_str(&url.replace([' ', '\u{1}', '\u{2}'], ""));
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
    fn punctuation_survives_inline_round_trip() {
        let all = blocks("[x](https://example.org/Foo_(bar)) `` ` `` ~~gone~~", false);
        let Block::Text { markup, plain, .. } = &all[0] else {
            panic!()
        };
        assert!(markup.contains("Foo_(bar)"));
        assert!(markup.contains("`` ` ``"));
        assert_eq!(plain, "x ` ~~gone~~");
    }
    #[test]
    fn blocks_are_taken_apart() {
        let all = blocks(
            "## Title\n\nOne **two** `x`.\n\n1. a\n2. b\n\n```sh\nls\n```\n\n| a | bb |\n|---|---|\n| **ccc** | [d](https://e.f) |\n",
            false,
        );
        assert_eq!(all[0], Block::Heading("Title".into()));
        let Block::Text { markup, plain, .. } = &all[1] else {
            panic!()
        };
        assert_eq!(markup, "One <font color=\"@bold\">**two**</font> `x`\\.");
        assert_eq!(plain, "One two x.");
        let Block::Text { mark, indent, .. } = &all[3] else {
            panic!()
        };
        assert_eq!((mark.as_str(), *indent), ("2.", 1));
        assert_eq!(all[4], Block::Code("ls".into()));
        let Block::Table(table) = &all[5] else {
            panic!()
        };
        assert_eq!(table.widths, [4, 4]);
        assert_eq!(
            table.rows[1][0].markup,
            "<font color=\"@bold\">**ccc**</font>"
        );
        assert_eq!(table.rows[1][1].markup, "[d](https://e.f)");
        assert_eq!(table.rows[1][1].plain, "d");
    }

    #[test]
    fn links_keep_their_address_and_an_unfinished_reply_shows() {
        let all = blocks("see [here](https://a.b/c) now", false);
        let Block::Text { markup, plain, .. } = &all[0] else {
            panic!()
        };
        assert_eq!(markup, "see [here](https://a.b/c) now");
        assert_eq!(plain, "see here now");
        assert_eq!(blocks("```\nhalf", false), vec![Block::Code("half".into())]);
    }

    #[test]
    fn typed_lines_are_kept_when_asked() {
        let all = blocks("one\ntwo", true);
        let Block::Text { plain, .. } = &all[0] else {
            panic!()
        };
        assert_eq!(plain, "one\ntwo");
    }
}
