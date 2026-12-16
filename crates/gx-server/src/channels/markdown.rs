//! Agents reply in Markdown; chat apps each read their own format. [`telegram_html`]
//! turns a reply into the HTML subset Telegram's `parse_mode: HTML` accepts.
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[derive(Default)]
struct Html {
    out: String,
    /// One entry per open list: the next number of an ordered one.
    lists: Vec<Option<u64>>,
    /// The rows of the table being read, its cells as plain text.
    table: Option<Vec<Vec<String>>>,
    /// Whether the open code block was given a language.
    code_lang: bool,
}

impl Html {
    fn text(&mut self, s: &str) {
        match &mut self.table {
            Some(rows) => {
                if let Some(cell) = rows.last_mut().and_then(|r| r.last_mut()) {
                    cell.push_str(s);
                }
            }
            None => self.out.push_str(&esc(s)),
        }
    }

    /// Inline markup, which a table (shown as preformatted text) leaves out.
    fn tag(&mut self, s: &str) {
        if self.table.is_none() {
            self.out.push_str(s);
        }
    }

    fn end_block(&mut self) {
        let t = self.out.trim_end_matches([' ', '\n']).len();
        self.out.truncate(t);
        self.out.push_str(if self.lists.is_empty() { "\n\n" } else { "\n" });
    }

    fn table(&mut self, rows: Vec<Vec<String>>) {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        let width = |c: usize| rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0);
        let widths: Vec<usize> = (0..cols).map(width).collect();
        let mut lines = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let cells: Vec<String> = (0..cols)
                .map(|c| {
                    let s = row.get(c).map(String::as_str).unwrap_or("");
                    format!("{s}{}", " ".repeat(widths[c] - s.chars().count()))
                })
                .collect();
            lines.push(cells.join(" | ").trim_end().to_string());
            if i == 0 {
                lines.push(widths.iter().map(|w| "-".repeat(*w)).collect::<Vec<_>>().join("-+-"));
            }
        }
        self.out.push_str(&format!("<pre>{}</pre>", esc(&lines.join("\n"))));
        self.end_block();
    }
}

/// Markdown as Telegram HTML: bold, italic, strikethrough, inline code, code blocks,
/// links and quotes keep their markup; headings turn bold, lists get bullets or
/// numbers, and tables become preformatted text.
pub fn telegram_html(md: &str) -> String {
    let opts = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS;
    let mut h = Html::default();
    for ev in Parser::new_ext(md, opts) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Heading { .. } => h.out.push_str("<b>"),
                Tag::BlockQuote(_) => h.out.push_str("<blockquote>"),
                Tag::CodeBlock(kind) => {
                    let lang = match kind {
                        CodeBlockKind::Fenced(l) => l.split_whitespace().next().unwrap_or("").to_string(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    h.code_lang = !lang.is_empty();
                    if h.code_lang {
                        h.out.push_str(&format!("<pre><code class=\"language-{}\">", esc(&lang)));
                    } else {
                        h.out.push_str("<pre>");
                    }
                }
                Tag::List(start) => {
                    if !h.lists.is_empty() && !h.out.ends_with('\n') {
                        h.out.push('\n');
                    }
                    h.lists.push(start);
                }
                Tag::Item => {
                    let depth = h.lists.len().saturating_sub(1);
                    h.out.push_str(&"    ".repeat(depth));
                    match h.lists.last_mut() {
                        Some(Some(n)) => {
                            h.out.push_str(&format!("{n}. "));
                            *n += 1;
                        }
                        _ => h.out.push_str("• "),
                    }
                }
                Tag::Emphasis => h.tag("<i>"),
                Tag::Strong => h.tag("<b>"),
                Tag::Strikethrough => h.tag("<s>"),
                Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => {
                    h.tag(&format!("<a href=\"{}\">", esc(&dest_url)))
                }
                Tag::Table(_) => h.table = Some(Vec::new()),
                Tag::TableHead | Tag::TableRow => {
                    if let Some(rows) = &mut h.table {
                        rows.push(Vec::new());
                    }
                }
                Tag::TableCell => {
                    if let Some(row) = h.table.as_mut().and_then(|r| r.last_mut()) {
                        row.push(String::new());
                    }
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => {
                    if h.table.is_none() {
                        h.end_block();
                    }
                }
                TagEnd::Heading(_) => {
                    h.out.push_str("</b>");
                    h.end_block();
                }
                TagEnd::BlockQuote(_) => {
                    let t = h.out.trim_end_matches([' ', '\n']).len();
                    h.out.truncate(t);
                    h.out.push_str("</blockquote>");
                    h.end_block();
                }
                TagEnd::CodeBlock => {
                    if h.out.ends_with('\n') {
                        h.out.pop();
                    }
                    h.out.push_str(if h.code_lang { "</code></pre>" } else { "</pre>" });
                    h.end_block();
                }
                TagEnd::List(_) => {
                    h.lists.pop();
                    if h.lists.is_empty() {
                        h.end_block();
                    }
                }
                TagEnd::Item => {
                    let t = h.out.trim_end_matches([' ', '\n']).len();
                    h.out.truncate(t);
                    h.out.push('\n');
                }
                TagEnd::Emphasis => h.tag("</i>"),
                TagEnd::Strong => h.tag("</b>"),
                TagEnd::Strikethrough => h.tag("</s>"),
                TagEnd::Link | TagEnd::Image => h.tag("</a>"),
                TagEnd::Table => {
                    if let Some(rows) = h.table.take() {
                        h.table(rows);
                    }
                }
                _ => {}
            },
            Event::Text(t) => h.text(&t),
            Event::Code(t) => {
                if h.table.is_some() {
                    h.text(&t);
                } else {
                    h.out.push_str(&format!("<code>{}</code>", esc(&t)));
                }
            }
            Event::Html(t) | Event::InlineHtml(t) => h.text(&t),
            Event::SoftBreak | Event::HardBreak => h.text("\n"),
            Event::Rule => {
                h.out.push_str("──────────");
                h.end_block();
            }
            Event::TaskListMarker(done) => h.text(if done { "☑ " } else { "☐ " }),
            _ => {}
        }
    }
    h.out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::telegram_html as html;

    #[test]
    fn inline_markup_and_escaping() {
        assert_eq!(html("**bold** *it* ~~gone~~ `a<b` & [link](https://x.io/?a=1&b=\"2\")"),
            "<b>bold</b> <i>it</i> <s>gone</s> <code>a&lt;b</code> &amp; <a href=\"https://x.io/?a=1&amp;b=&quot;2&quot;\">link</a>");
        assert_eq!(html("1 < 2 <span>"), "1 &lt; 2 &lt;span&gt;");
    }

    #[test]
    fn blocks() {
        assert_eq!(
            html("# Title\n\nText one\nline two\n\n---\n\nEnd"),
            "<b>Title</b>\n\nText one\nline two\n\n──────────\n\nEnd"
        );
        assert_eq!(html("> quoted\n\nafter"), "<blockquote>quoted</blockquote>\n\nafter");
        assert_eq!(
            html("```rust\nfn x() {}\n```\nafter"),
            "<pre><code class=\"language-rust\">fn x() {}</code></pre>\n\nafter"
        );
        assert_eq!(html("```\n<a>\n```"), "<pre>&lt;a&gt;</pre>");
    }

    #[test]
    fn lists() {
        assert_eq!(html("- a\n- b\n  - c\n\nafter"), "• a\n• b\n    • c\n\nafter");
        assert_eq!(html("3. x\n4. y"), "3. x\n4. y");
        assert_eq!(html("- [x] done\n- [ ] todo"), "• ☑ done\n• ☐ todo");
        assert_eq!(html("- one\n\n- two"), "• one\n• two");
    }

    #[test]
    fn tables_become_preformatted() {
        let t = html("| Name | **Size** |\n|---|--:|\n| a<b | 10 |\n| long name | 2 |\n\nafter");
        assert_eq!(t, "<pre>Name      | Size\n----------+-----\na&lt;b       | 10\nlong name | 2</pre>\n\nafter");
    }
}
