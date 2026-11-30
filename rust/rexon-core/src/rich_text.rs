//! Store descriptions → safe markup for a Qt `RichText` label.
//!
//! WHY. Item descriptions come from other people's sites in whatever the
//! author typed: the KDE Store (OCS) sends HTML with Markdown written inside
//! it (`### ✨ Features:<br />- <strong>…</strong>`), GitHub READMEs are
//! Markdown, Cinnamon Spices and AUR give plain text, Steam-style authors use
//! BBCode. The card showed all of it as is: heading marks, list dashes, `**`
//! and even `<br>` stood in the text (27.11.2026, «Windows XP Professional -
//! Luna Blue and Classic Suite»). Now every description goes through ONE
//! function, [`store_description_html`]:
//!
//! * real HTML tags are kept, but only from a whitelist ([`ALLOWED`]) and only
//!   with the attributes that matter (`href` of a link, `color` of `font`);
//! * `<script>`, `<style>`, `<iframe>`, `<object>`… are removed WITH their
//!   content; any other unknown tag is shown as text (`<name>` in a README is
//!   a word, not markup — the README dialog used to lose such words);
//! * a link keeps only an `http`, `https` or `mailto` address; the ↗ mark and
//!   the «open the site in the browser?» question are added by the window's
//!   shared link path (`link_policy`, `RexonLinkText`);
//! * a picture from the network is NEVER loaded by itself: `<img>` becomes a
//!   «🖼 picture ↗» link to it (Qt would otherwise fetch it silently);
//! * BBCode tags are turned into the same HTML ([`crate::we_util`]);
//! * Markdown, line by line: headings `#…######`, lists `-`/`*`/`+`/`1.`,
//!   quotes `>`, rules `---`, fenced code ```` ``` ````; inline `**bold**`,
//!   `__bold__`, `*italic*`, `` `code` ``, `~~struck~~`, `[text](url)`;
//! * line breaks: `<br>` (also an escaped `&lt;br /&gt;`) and `\n` in text
//!   without HTML structure;
//! * code (`<pre>`, `<code>`, fenced blocks) is left exactly as written.
//!
//! The function is idempotent: its own output passes through unchanged, so it
//! can run both before the machine translation (the translator then sees
//! tags, not `**` and `###`, and translates only the text between them) and
//! on display.

use crate::i18n::tr;

/// Tags kept as they are (lower case). Everything else is either dropped
/// with its content ([`DROPPED_WITH_CONTENT`]) or shown as text.
pub const ALLOWED: &[&str] = &[
    "a",
    "b",
    "strong",
    "i",
    "em",
    "u",
    "s",
    "strike",
    "del",
    "code",
    "tt",
    "kbd",
    "pre",
    "br",
    "p",
    "div",
    "span",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "hr",
    "sub",
    "sup",
    "small",
    "big",
    "font",
    "center",
    "table",
    "thead",
    "tbody",
    "tr",
    "td",
    "th",
    "dl",
    "dt",
    "dd",
];

/// Tags removed together with everything inside them.
pub const DROPPED_WITH_CONTENT: &[&str] = &[
    "script", "style", "iframe", "object", "embed", "applet", "noscript", "template", "svg",
    "math", "form", "select", "textarea", "head", "title",
];

/// Tags that start a new line by themselves (a Markdown line ends there).
const BLOCK: &[&str] = &[
    "br",
    "p",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "blockquote",
    "hr",
    "pre",
    "table",
    "tr",
    "center",
    "dl",
    "dt",
    "dd",
];

/// Link schemes that may stay in a description.
const SAFE_SCHEMES: &[&str] = &["http://", "https://", "mailto:"];

/// A piece of the description: a tag (raw text, lower-case name, closing?) or text.
#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Tag {
        raw: String,
        name: String,
        close: bool,
    },
    Text(String),
}

/// `<[a-zA-Z/!][^>]*>` — the same rule the translator uses for tags.
fn tokenize(src: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let b = src.as_bytes();
    let mut text_from = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<'
            && i + 1 < b.len()
            && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'/' || b[i + 1] == b'!')
        {
            if let Some(rel) = src[i..].find('>') {
                if i > text_from {
                    out.push(Tok::Text(src[text_from..i].to_string()));
                }
                let raw = &src[i..i + rel + 1];
                let inner = raw[1..raw.len() - 1].trim();
                let close = inner.starts_with('/');
                let name: String = inner
                    .trim_start_matches('/')
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '!' || *c == '-')
                    .collect::<String>()
                    .to_ascii_lowercase();
                out.push(Tok::Tag {
                    raw: raw.to_string(),
                    name,
                    close,
                });
                i += rel + 1;
                text_from = i;
                continue;
            }
        }
        i += 1;
    }
    if text_from < src.len() {
        out.push(Tok::Text(src[text_from..].to_string()));
    }
    out
}

/// The value of attribute `name` in a raw tag (quoted or bare).
fn attr(raw: &str, name: &str) -> Option<String> {
    let low = raw.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = low[from..].find(name) {
        let at = from + rel;
        from = at + name.len();
        let before_ok = at > 0 && low.as_bytes()[at - 1].is_ascii_whitespace();
        let rest = low[from..].trim_start();
        if !before_ok || !rest.starts_with('=') {
            continue;
        }
        let vstart = raw.len() - rest.len() + 1;
        let v = raw[vstart..].trim_start();
        let value = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v
                .split(|c: char| c.is_ascii_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        };
        return Some(crate::translator::html_unescape(value.trim()));
    }
    None
}

/// Escape for a text node (`&` of existing entities stays).
fn escape_text(s: &str) -> String {
    s.replace('<', "&lt;").replace('>', "&gt;")
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A link address that may stay, or `None`.
pub fn safe_href(href: &str) -> Option<String> {
    let h = href.trim();
    let low = h.to_ascii_lowercase();
    SAFE_SCHEMES
        .iter()
        .any(|s| low.starts_with(s))
        .then(|| h.to_string())
}

/// «🖼 picture ↗»-style link instead of a network picture.
fn picture_link(src: &str, alt: &str) -> String {
    let label = if alt.trim().is_empty() {
        // TRANSLATORS: a link in an item description in place of a picture that
        // Rexon doesn't download by itself.
        tr("picture")
    } else {
        alt.trim().to_string()
    };
    match safe_href(src) {
        Some(h) => format!(
            "🖼 <a href=\"{}\">{}</a>",
            escape_attr(&h),
            escape_text(&label)
        ),
        None => String::new(),
    }
}

/// Whitelist pass: tags as described in the module header.
fn sanitize(tokens: Vec<Tok>) -> Vec<Tok> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut skip: Option<String> = None;
    for t in tokens {
        if let Some(name) = &skip {
            if matches!(&t, Tok::Tag { name: n, close: true, .. } if n == name) {
                skip = None;
            }
            continue;
        }
        match t {
            // A lone `<`/`>` in text (`a < b`, `<3`) must not start markup.
            Tok::Text(s) => out.push(Tok::Text(escape_text(&s))),
            Tok::Tag { raw, name, close } => {
                if name.starts_with('!') {
                    continue; // comments, doctype
                }
                if DROPPED_WITH_CONTENT.contains(&name.as_str()) {
                    if !close && !raw.ends_with("/>") {
                        skip = Some(name);
                    }
                    continue;
                }
                if name == "img" {
                    let src = attr(&raw, "src").unwrap_or_default();
                    let alt = attr(&raw, "alt").unwrap_or_default();
                    out.push(Tok::Text(picture_link(&src, &alt)));
                    continue;
                }
                if !ALLOWED.contains(&name.as_str()) {
                    out.push(Tok::Text(escape_text(&raw)));
                    continue;
                }
                // Every heading level the author wrote is shown as one of
                // TWO page levels ([`shown_heading`]): a description must
                // never outgrow the item name above it.
                let name = shown_heading(&name).map(str::to_string).unwrap_or(name);
                let clean = if close {
                    format!("</{name}>")
                } else {
                    match name.as_str() {
                        "table" => table_open_tag(&raw),
                        "a" => match attr(&raw, "href").and_then(|h| safe_href(&h)) {
                            Some(h) => format!("<a href=\"{}\">", escape_attr(&h)),
                            None => "<a>".to_string(),
                        },
                        "font" => match attr(&raw, "color")
                            .filter(|c| c.chars().all(|c| c.is_ascii_alphanumeric() || c == '#'))
                        {
                            Some(c) => format!("<font color=\"{c}\">"),
                            None => "<font>".to_string(),
                        },
                        _ => format!("<{name}>"),
                    }
                };
                out.push(Tok::Tag {
                    raw: clean,
                    name,
                    close,
                });
            }
        }
    }
    out
}

/// The page level a heading tag is shown at, or `None` for a non-heading.
///
/// ⭐ WHY TWO LEVELS. Qt's rich text sizes headings relative to the body
/// (`h1` = 2×, `h2` = 1.5×, `h3` = 1.2×, `h4` = 1×, `h5` = 0.8×, `h6` = 0.7×),
/// while the item name above the description is a fixed 15 pt. Authors pick
/// levels freely: «Batman conky theme» (OCS 2366693) puts its title in `<h1>`
/// — larger than the item name — and the old one-step-down mapping turned
/// `### Features` into `h5`, SMALLER than the body text. So: the top three
/// levels are a section heading (`h3`, a little larger than the body), the
/// rest a sub-heading (`h4`, body size, bold).
pub fn shown_heading(name: &str) -> Option<&'static str> {
    match name {
        "h1" | "h2" | "h3" => Some("h3"),
        "h4" | "h5" | "h6" => Some("h4"),
        _ => None,
    }
}

/// The markup of a table the description renders ([`md_table`]): thin
/// collapsed borders and some padding. The sanitizer keeps exactly these
/// attributes ([`table_open_tag`]), so rendering stays idempotent.
pub const TABLE_OPEN: &str =
    "<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\" style=\"border-collapse:collapse\">";

/// `<table …>` from a description: only the layout attributes Qt honours,
/// and only harmless values (numbers; the one collapse style).
fn table_open_tag(raw: &str) -> String {
    let mut out = String::from("<table");
    for key in ["border", "cellspacing", "cellpadding"] {
        if let Some(v) = attr(raw, key)
            .filter(|v| !v.is_empty() && v.len() <= 2 && v.chars().all(|c| c.is_ascii_digit()))
        {
            out.push_str(&format!(" {key}=\"{v}\""));
        }
    }
    if attr(raw, "style").is_some_and(|v| v.replace(' ', "") == "border-collapse:collapse") {
        out.push_str(" style=\"border-collapse:collapse\"");
    }
    out.push('>');
    out
}

/// Words a fenced code block may start with to name its language
/// (```` ```bash ````). The OCS editor turns such a block into
/// `<code>bash&lt;br&gt;…</code>`, so the word ends up as the first code line.
const CODE_LANGUAGE_HINTS: &[&str] = &[
    "bash",
    "sh",
    "shell",
    "console",
    "zsh",
    "fish",
    "lua",
    "ini",
    "conf",
    "toml",
    "yaml",
    "yml",
    "json",
    "python",
    "py",
    "text",
    "txt",
    "plaintext",
    "qml",
    "js",
    "javascript",
    "css",
    "xml",
    "diff",
    "rust",
];

/// Block fixes over sanitized tokens, before the Markdown pass:
///
/// * a heading tag that holds line breaks is closed at the first one. Store
///   authors wrap WHOLE descriptions in a heading («Batman conky theme»,
///   «Candy icons»: everything inside one `<h1>`/`<h2>`), and Qt then draws
///   all the text — lists, paragraphs — huge and bold. The first line stays
///   the heading, the rest becomes body text; the stray closing tag goes;
/// * inline `<code>` that holds line breaks is a code block written by the
///   store's editor (```` ``` ```` → `<code>…&lt;br&gt;…</code>`): it becomes
///   `<pre>` with real line ends, without empty edge lines and without the
///   language word ([`CODE_LANGUAGE_HINTS`]).
/// The OCS editor turns a Markdown `* item` list into emphasis: «<br><em>
/// CPU…<br></em> Weather…<br><em> Moon phases» (OCS 2287070, 28.11) — the
/// whole description came out italic, without list markers. A line that
/// STARTS with an `<em>`/`</em>` (or `<i>`) followed by a space is such a
/// bullet; when there are at least two of them, the tags at line starts go
/// and the lines become `- item`.
fn emphasis_bullets(tokens: Vec<Tok>) -> Vec<Tok> {
    let is_em = |t: &Tok| matches!(t, Tok::Tag { name, .. } if name == "em" || name == "i");
    let is_break = |t: &Tok| matches!(t, Tok::Tag { name, .. } if name == "br" || name == "p" || name == "h1" || name == "h2" || name == "h3" || name == "h4");
    let starts: Vec<usize> = (0..tokens.len())
        .filter(|&i| {
            is_em(&tokens[i])
                && (i == 0 || is_break(&tokens[i - 1]))
                && matches!(tokens.get(i + 1), Some(Tok::Text(s)) if s.starts_with(' ') && s.trim_start().chars().next().is_some_and(|c| c.is_alphanumeric()))
        })
        .collect();
    if starts.len() < 2 {
        return tokens;
    }
    let mut out = Vec::with_capacity(tokens.len());
    for (i, t) in tokens.into_iter().enumerate() {
        if starts.contains(&i) {
            continue;
        }
        if i > 0 && starts.contains(&(i - 1)) {
            if let Tok::Text(s) = &t {
                out.push(Tok::Text(format!("- {}", s.trim_start())));
                continue;
            }
        }
        // A stray emphasis tag left at a line end (`…<br></em>`) belongs to the
        // same broken list.
        if is_em(&t) {
            continue;
        }
        out.push(t);
    }
    out
}

fn fix_blocks(tokens: Vec<Tok>) -> Vec<Tok> {
    let tokens = emphasis_bullets(tokens);
    let is_br = |t: &Tok| matches!(t, Tok::Tag { name, .. } if name == "br");
    let mut out: Vec<Tok> = Vec::with_capacity(tokens.len());
    // An open heading (its name), and closings to drop later.
    let mut heading: Option<String> = None;
    let mut stray_closings: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < tokens.len() {
        let t = &tokens[i];
        match t {
            Tok::Tag {
                name, close: false, ..
            } if shown_heading(name).is_some() => {
                heading = Some(name.clone());
                out.push(t.clone());
            }
            Tok::Tag {
                name, close: true, ..
            } if shown_heading(name).is_some() => {
                if heading.as_deref() == Some(name.as_str()) {
                    heading = None;
                    out.push(t.clone());
                } else if let Some(at) = stray_closings.iter().position(|n| n == name) {
                    stray_closings.remove(at);
                } else {
                    out.push(t.clone());
                }
            }
            Tok::Tag {
                name, close: false, ..
            } if name == "br" && heading.is_some() => {
                // An empty heading so far (`<h1><br>`): keep waiting for text.
                let has_text = out
                    .iter()
                    .rev()
                    .take_while(|t| !matches!(t, Tok::Tag { name, close: false, .. } if shown_heading(name).is_some()))
                    .any(|t| matches!(t, Tok::Text(s) if !s.trim().is_empty()));
                if has_text {
                    let name = heading.take().unwrap_or_default();
                    out.push(Tok::Tag {
                        raw: format!("</{name}>"),
                        name: name.clone(),
                        close: true,
                    });
                    stray_closings.push(name);
                }
                out.push(t.clone());
            }
            Tok::Tag {
                name, close: false, ..
            } if name == "code" => {
                let end = tokens[i + 1..]
                    .iter()
                    .position(|t| matches!(t, Tok::Tag { name, close: true, .. } if name == "code"))
                    .map(|rel| i + 1 + rel);
                let inner = end.map(|e| &tokens[i + 1..e]);
                let block = inner.is_some_and(|inner| {
                    inner.iter().any(is_br)
                        && inner.iter().all(|t| is_br(t) || matches!(t, Tok::Text(_)))
                });
                let (Some(end), true) = (end, block) else {
                    out.push(t.clone());
                    i += 1;
                    continue;
                };
                let mut lines: Vec<String> = vec![String::new()];
                for t in &tokens[i + 1..end] {
                    match t {
                        Tok::Text(s) => {
                            if let Some(line) = lines.last_mut() {
                                line.push_str(s);
                            }
                        }
                        _ => lines.push(String::new()),
                    }
                }
                while lines.first().is_some_and(|l| l.trim().is_empty()) {
                    lines.remove(0);
                }
                while lines.last().is_some_and(|l| l.trim().is_empty()) {
                    lines.pop();
                }
                if lines.len() > 1
                    && CODE_LANGUAGE_HINTS.contains(&lines[0].trim().to_ascii_lowercase().as_str())
                {
                    lines.remove(0);
                }
                out.push(Tok::Tag {
                    raw: "<pre>".into(),
                    name: "pre".into(),
                    close: false,
                });
                out.push(Tok::Text(lines.join("\n")));
                out.push(Tok::Tag {
                    raw: "</pre>".into(),
                    name: "pre".into(),
                    close: true,
                });
                i = end + 1;
                continue;
            }
            _ => out.push(t.clone()),
        }
        i += 1;
    }
    out
}

// ── Markdown ───────────────────────────────────────────────────────────────

/// Inline Markdown in one text node (outside code): `` `code` `` first, so
/// nothing inside it is touched, then links, bold, struck and italics.
fn inline_md(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        let code = rest
            .find('`')
            .and_then(|a| rest[a + 1..].find('`').map(|rel| (a, a + 1 + rel)));
        match code {
            Some((a, b)) if b > a + 1 => {
                out.push_str(&inline_plain(&rest[..a]));
                out.push_str("<code>");
                out.push_str(&rest[a + 1..b]);
                out.push_str("</code>");
                rest = &rest[b + 1..];
            }
            _ => {
                out.push_str(&inline_plain(rest));
                return out;
            }
        }
    }
}

fn inline_plain(text: &str) -> String {
    let mut s = md_links(text);
    for (mark, open, close) in [
        ("**", "<b>", "</b>"),
        ("__", "<b>", "</b>"),
        ("~~", "<s>", "</s>"),
    ] {
        s = md_pair(&s, mark, open, close);
    }
    md_pair(&s, "*", "<i>", "</i>")
}

/// `mark…mark` → `open…close`; the body is not empty, does not start or end
/// with a space, and stays on the line.
fn md_pair(s: &str, mark: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find(mark) {
        let body_from = a + mark.len();
        let Some(rel) = rest[body_from..].find(mark) else {
            break;
        };
        let body = &rest[body_from..body_from + rel];
        let ok = !body.is_empty()
            && !body.starts_with(char::is_whitespace)
            && !body.ends_with(char::is_whitespace)
            && !body.contains('\n')
            // `2 * 3 * 4` is not italics.
            && !(mark == "*" && body.trim().chars().all(|c| c.is_ascii_digit() || c.is_whitespace()));
        if !ok {
            out.push_str(&rest[..body_from]);
            rest = &rest[body_from..];
            continue;
        }
        out.push_str(&rest[..a]);
        out.push_str(open);
        out.push_str(body);
        out.push_str(close);
        rest = &rest[body_from + rel + mark.len()..];
    }
    out.push_str(rest);
    out
}

/// `[text](url)` → a link (only a safe address; otherwise the text alone),
/// `![alt](url)` → a picture link.
fn md_links(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('[') {
        let Some(mid_rel) = rest[a..].find("](") else {
            break;
        };
        let mid = a + mid_rel;
        let label = &rest[a + 1..mid];
        let Some(end_rel) = rest[mid + 2..].find(')') else {
            break;
        };
        let url = &rest[mid + 2..mid + 2 + end_rel];
        if label.contains('[') || url.contains(char::is_whitespace) || url.is_empty() {
            out.push_str(&rest[..a + 1]);
            rest = &rest[a + 1..];
            continue;
        }
        let image = a > 0 && rest.as_bytes()[a - 1] == b'!';
        out.push_str(&rest[..if image { a - 1 } else { a }]);
        if image {
            out.push_str(&picture_link(&crate::translator::html_unescape(url), label));
        } else {
            match safe_href(&crate::translator::html_unescape(url)) {
                Some(h) => out.push_str(&format!("<a href=\"{}\">{label}</a>", escape_attr(&h))),
                None => out.push_str(label),
            }
        }
        rest = &rest[mid + 2 + end_rel + 1..];
    }
    out.push_str(rest);
    out
}

/// What a Markdown line starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
enum LineKind {
    Plain,
    Heading(usize),
    Bullet,
    Numbered,
    Quote,
    Rule,
    Fence,
}

/// The kind of a line by its first text, and how many bytes of the marker to cut.
fn line_kind(first: &str) -> (LineKind, usize) {
    let lead = first.len() - first.trim_start().len();
    let t = &first[lead..];
    if t.starts_with("```") || t.starts_with("~~~") {
        return (LineKind::Fence, first.len());
    }
    let hashes = t.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
        return (LineKind::Heading(hashes), lead + hashes + 1);
    }
    let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() >= 3
        && (compact.chars().all(|c| c == '-')
            || compact.chars().all(|c| c == '*')
            || compact.chars().all(|c| c == '_'))
    {
        return (LineKind::Rule, first.len());
    }
    for m in ["- ", "* ", "+ ", "• "] {
        if t.starts_with(m) {
            return (LineKind::Bullet, lead + m.len());
        }
    }
    let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && digits <= 3 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
    {
        return (LineKind::Numbered, lead + digits + 2);
    }
    if t.starts_with("&gt; ") {
        return (LineKind::Quote, lead + 5);
    }
    if t.starts_with("> ") {
        return (LineKind::Quote, lead + 2);
    }
    (LineKind::Plain, 0)
}

/// A line: its tokens and how it ended (`<br>`/`\n` — a soft end that the
/// Markdown structure may swallow; a block tag — kept).
struct Line {
    toks: Vec<Tok>,
    /// The tag that ended the line (kept in the output), if any.
    end: Option<Tok>,
    /// Ended by `<br>` or `\n`.
    soft: bool,
}

/// Split into lines at `<br>`, block tags and (when `newlines`) `\n`.
fn split_lines(tokens: Vec<Tok>, newlines: bool) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut pre = 0usize;
    for t in tokens {
        match &t {
            Tok::Tag { name, close, .. } if name == "pre" => {
                pre = if *close {
                    pre.saturating_sub(1)
                } else {
                    pre + 1
                };
                lines.push(Line {
                    toks: std::mem::take(&mut cur),
                    end: Some(t),
                    soft: false,
                });
            }
            Tok::Tag { name, .. } if pre == 0 && name == "br" => {
                lines.push(Line {
                    toks: std::mem::take(&mut cur),
                    end: Some(t),
                    soft: true,
                });
            }
            Tok::Tag { name, .. } if pre == 0 && BLOCK.contains(&name.as_str()) => {
                lines.push(Line {
                    toks: std::mem::take(&mut cur),
                    end: Some(t),
                    soft: false,
                });
            }
            Tok::Text(s) if pre == 0 && newlines && s.contains('\n') => {
                let parts: Vec<&str> = s.split('\n').collect();
                for (k, part) in parts.iter().enumerate() {
                    let part = part.strip_suffix('\r').unwrap_or(part);
                    if !part.is_empty() {
                        cur.push(Tok::Text(part.to_string()));
                    }
                    if k + 1 < parts.len() {
                        let br = Tok::Tag {
                            raw: "<br>".into(),
                            name: "br".into(),
                            close: false,
                        };
                        lines.push(Line {
                            toks: std::mem::take(&mut cur),
                            end: Some(br),
                            soft: true,
                        });
                    }
                }
            }
            _ => cur.push(t),
        }
    }
    lines.push(Line {
        toks: cur,
        end: None,
        soft: false,
    });
    lines
}

fn render(toks: &[Tok], code: &mut usize, md: bool) -> String {
    let mut out = String::new();
    for t in toks {
        match t {
            Tok::Tag { raw, name, close } => {
                if name == "code" || name == "tt" || name == "kbd" {
                    *code = if *close {
                        code.saturating_sub(1)
                    } else {
                        *code + 1
                    };
                }
                out.push_str(raw);
            }
            Tok::Text(s) => {
                if md && *code == 0 {
                    out.push_str(&inline_md(s));
                } else {
                    out.push_str(s);
                }
            }
        }
    }
    out
}

/// Markdown line structure over sanitized tokens.
fn markdown(tokens: Vec<Tok>, newlines: bool) -> String {
    let lines = split_lines(tokens, newlines);
    let mut out = String::new();
    let mut list: Option<&'static str> = None; // "ul" | "ol"
    let mut fence = false;
    // The last thing written ends a block (a heading, a list, a paragraph…):
    // an empty soft line right after it is only spacing, not a line break.
    let mut after_block = true;
    let mut pre_depth = 0usize;
    let mut code = 0usize;
    let close_list = |out: &mut String, list: &mut Option<&'static str>| {
        if let Some(l) = list.take() {
            out.push_str(&format!("</{l}>"));
        }
    };
    let mut lines = lines.into_iter().peekable();
    while let Some(line) = lines.next() {
        // A Markdown table: a `| a | b |` row followed by a `|---|---|` one.
        if !fence && pre_depth == 0 {
            if let Some(header) = table_row(&line) {
                if lines
                    .peek()
                    .and_then(table_row)
                    .is_some_and(|sep| is_table_separator(&sep))
                {
                    lines.next();
                    close_list(&mut out, &mut list);
                    let mut rows = vec![header];
                    let mut last_end = None;
                    while let Some(row) = lines.peek().and_then(table_row) {
                        rows.push(row);
                        last_end = lines
                            .next()
                            .and_then(|l| (!l.soft).then_some(l.end).flatten());
                    }
                    trim_breaks(&mut out);
                    out.push_str(&md_table(&rows, &mut code));
                    if let Some(Tok::Tag { raw, .. }) = last_end {
                        out.push_str(&raw);
                    }
                    after_block = true;
                    continue;
                }
            }
        }
        let first_text = line.toks.iter().find_map(|t| match t {
            Tok::Text(s) if !s.trim().is_empty() => Some(s.clone()),
            Tok::Text(_) => None,
            Tok::Tag { .. } => Some(String::new()),
        });
        let in_pre = pre_depth > 0;
        let (mut kind, mut cut) = if in_pre {
            (LineKind::Plain, 0)
        } else {
            first_text
                .as_deref()
                .map(line_kind)
                .unwrap_or((LineKind::Plain, 0))
        };
        // A tight dash list («-jq<br>-xmlstarlet<br>-playerctl», OCS 2328802
        // «Ridge V2»): no space after the dash. A lone `-word` line could be a
        // command switch, so it is a list item only next to another one.
        if kind == LineKind::Plain && !in_pre {
            if let Some(lead) = first_text.as_deref().and_then(tight_dash) {
                let next_tight = lines
                    .peek()
                    .and_then(|l| line_first_text(l))
                    .as_deref()
                    .and_then(tight_dash)
                    .is_some();
                if list == Some("ul") || next_tight {
                    kind = LineKind::Bullet;
                    cut = lead;
                }
            }
        }
        let end_raw = line.end.as_ref().map(|t| match t {
            Tok::Tag { raw, .. } => raw.clone(),
            Tok::Text(s) => s.clone(),
        });
        if let Some(Tok::Tag { name, close, .. }) = &line.end {
            if name == "pre" {
                pre_depth = if *close {
                    pre_depth.saturating_sub(1)
                } else {
                    pre_depth + 1
                };
            }
        }
        if kind == LineKind::Fence {
            close_list(&mut out, &mut list);
            if !fence {
                trim_breaks(&mut out);
            }
            out.push_str(if fence { "</pre>" } else { "<pre>" });
            fence = !fence;
            after_block = true;
            continue;
        }
        if fence {
            out.push_str(&render(&line.toks, &mut code, false));
            if line.end.is_some() {
                out.push('\n');
            }
            continue;
        }
        // Cut the marker off the first text token.
        let mut toks = line.toks;
        if cut > 0 {
            if let Some(pos) = toks
                .iter()
                .position(|t| matches!(t, Tok::Text(s) if !s.trim().is_empty()))
            {
                if let Tok::Text(s) = &toks[pos] {
                    let rest = s[cut.min(s.len())..].to_string();
                    toks[pos] = Tok::Text(rest);
                }
            }
        }
        let body = render(&toks, &mut code, !in_pre);
        match kind {
            LineKind::Heading(level) => {
                close_list(&mut out, &mut list);
                trim_breaks(&mut out);
                // Two page levels for any Markdown level ([`shown_heading`]).
                let h = if level <= 3 { "h3" } else { "h4" };
                out.push_str(&format!("<{h}>{}</{h}>", body.trim()));
                if !line.soft {
                    out.push_str(&end_raw.unwrap_or_default());
                }
            }
            LineKind::Bullet | LineKind::Numbered => {
                let want = if kind == LineKind::Bullet { "ul" } else { "ol" };
                if list != Some(want) {
                    close_list(&mut out, &mut list);
                    trim_breaks(&mut out);
                    out.push_str(&format!("<{want}>"));
                    list = Some(want);
                }
                out.push_str(&format!("<li>{}</li>", body.trim()));
                if !line.soft {
                    close_list(&mut out, &mut list);
                    out.push_str(&end_raw.unwrap_or_default());
                }
            }
            LineKind::Quote => {
                close_list(&mut out, &mut list);
                out.push_str(&format!("<blockquote>{}</blockquote>", body.trim()));
                if !line.soft {
                    out.push_str(&end_raw.unwrap_or_default());
                }
            }
            LineKind::Rule => {
                close_list(&mut out, &mut list);
                out.push_str("<hr>");
                if !line.soft {
                    out.push_str(&end_raw.unwrap_or_default());
                }
            }
            LineKind::Fence => unreachable!(),
            LineKind::Plain => {
                if list.is_some() {
                    close_list(&mut out, &mut list);
                    after_block = true;
                }
                let empty = body.trim().is_empty();
                if empty && line.soft && after_block {
                    continue;
                }
                // Blank lines before a block (a heading, code, a table) are
                // spacing the block already has.
                if empty
                    && matches!(&line.end, Some(Tok::Tag { name, close: false, .. }) if BLOCK_STARTS.contains(&name.as_str()))
                {
                    trim_breaks(&mut out);
                }
                out.push_str(&body);
                out.push_str(&end_raw.unwrap_or_default());
                after_block = (empty && !line.soft) || (!line.soft && line.end.is_some());
                continue;
            }
        }
        after_block = true;
    }
    close_list(&mut out, &mut list);
    if fence {
        out.push_str("</pre>");
    }
    out
}

/// Block tags that bring their own spacing.
const BLOCK_STARTS: &[&str] = &[
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "table",
    "ul",
    "ol",
    "blockquote",
    "hr",
];

/// Drop the line breaks the output ends with: they are spacing before a
/// block, and Qt adds the block's own margin on top (a «Batman conky theme»
/// heading stood under three empty lines).
fn trim_breaks(out: &mut String) {
    loop {
        let t = out.trim_end_matches([' ', '\n']);
        match t.strip_suffix("<br>") {
            Some(rest) => {
                let keep = rest.len();
                out.truncate(keep);
            }
            None => {
                let keep = t.len();
                out.truncate(keep);
                return;
            }
        }
    }
}

/// A tight dash item `-word`: the bytes to cut (leading space + dash), or `None`.
fn tight_dash(first: &str) -> Option<usize> {
    let lead = first.len() - first.trim_start().len();
    let rest = first[lead..].strip_prefix('-')?;
    rest.chars()
        .next()
        .filter(|c| c.is_alphanumeric())
        .map(|_| lead + 1)
}

/// The first text of a line, the way the Markdown pass sees it.
fn line_first_text(line: &Line) -> Option<String> {
    line.toks.iter().find_map(|t| match t {
        Tok::Text(s) if !s.trim().is_empty() => Some(s.clone()),
        Tok::Text(_) => None,
        Tok::Tag { .. } => Some(String::new()),
    })
}

/// The cells of a Markdown table row (`| a | b |`), or `None`: the line's
/// text starts and ends with `|`. A `|` inside `<code>` does not split.
fn table_row(line: &Line) -> Option<Vec<Vec<Tok>>> {
    let texts: Vec<&str> = line
        .toks
        .iter()
        .filter_map(|t| match t {
            Tok::Text(s) if !s.trim().is_empty() => Some(s.as_str()),
            _ => None,
        })
        .collect();
    let starts = line
        .toks
        .iter()
        .find(|t| !matches!(t, Tok::Text(s) if s.trim().is_empty()));
    let ends = line
        .toks
        .iter()
        .rev()
        .find(|t| !matches!(t, Tok::Text(s) if s.trim().is_empty()));
    let edge_ok = |t: Option<&Tok>, first: bool| match t {
        Some(Tok::Text(s)) => {
            let s = s.trim();
            if first {
                s.starts_with('|')
            } else {
                s.ends_with('|')
            }
        }
        _ => false,
    };
    if texts.is_empty() || !edge_ok(starts, true) || !edge_ok(ends, false) {
        return None;
    }
    let mut cells: Vec<Vec<Tok>> = Vec::new();
    let mut cur: Vec<Tok> = Vec::new();
    let mut code = 0usize;
    let mut opened = false;
    for t in &line.toks {
        match t {
            Tok::Tag { name, close, .. } => {
                if name == "code" || name == "tt" || name == "kbd" {
                    code = if *close {
                        code.saturating_sub(1)
                    } else {
                        code + 1
                    };
                }
                cur.push(t.clone());
            }
            Tok::Text(s) if code == 0 => {
                let mut parts = s.split('|');
                if let Some(first) = parts.next() {
                    if !first.is_empty() {
                        cur.push(Tok::Text(first.to_string()));
                    }
                }
                for part in parts {
                    if opened {
                        cells.push(std::mem::take(&mut cur));
                    } else {
                        // Whatever stood before the opening `|` is only spacing.
                        cur.clear();
                        opened = true;
                    }
                    if !part.is_empty() {
                        cur.push(Tok::Text(part.to_string()));
                    }
                }
            }
            Tok::Text(_) => cur.push(t.clone()),
        }
    }
    (cells.len() >= 1 && opened).then_some(cells)
}

/// `|---|:---:|` — the line under a table header.
fn is_table_separator(cells: &[Vec<Tok>]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let text: String = cell
                .iter()
                .map(|t| match t {
                    Tok::Text(s) => s.as_str(),
                    Tok::Tag { .. } => "x",
                })
                .collect();
            let t = text.trim().trim_start_matches(':').trim_end_matches(':');
            t.len() >= 3 && t.chars().all(|c| c == '-')
        })
}

/// A Markdown table → a Qt rich text table: the first row is the header.
fn md_table(rows: &[Vec<Vec<Tok>>], code: &mut usize) -> String {
    let mut out = String::from(TABLE_OPEN);
    for (r, row) in rows.iter().enumerate() {
        let cell_tag = if r == 0 { "th" } else { "td" };
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!(
                "<{cell_tag}>{}</{cell_tag}>",
                render(cell, code, true).trim()
            ));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
    out
}

/// Whether the text breaks its lines with `<br>` (then `\n` is just
/// whitespace, as a browser reads it).
fn has_breaks(tokens: &[Tok]) -> bool {
    tokens
        .iter()
        .any(|t| matches!(t, Tok::Tag { name, .. } if name == "br"))
}

/// Whether the text uses BBCode tags.
fn looks_like_bbcode(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    [
        "[b]", "[i]", "[u]", "[url", "[list]", "[*]", "[h1]", "[h2]", "[h3]", "[img]", "[code]",
        "[quote", "[hr]", "[s]",
    ]
    .iter()
    .any(|t| low.contains(t))
}

/// An escaped line break written as text (`&lt;br /&gt;`) → a real one: the
/// store sometimes double-escapes it, and the reader saw `<br>` in the text.
fn unescape_breaks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find("&lt;") {
        let tail = &rest[a + 4..];
        let low: String = tail
            .chars()
            .take(12)
            .collect::<String>()
            .to_ascii_lowercase();
        let len = ["br&gt;", "br/&gt;", "br /&gt;"]
            .iter()
            .find(|m| low.starts_with(*m))
            .map(|m| m.len());
        out.push_str(&rest[..a]);
        match len {
            Some(n) => {
                out.push_str("<br>");
                rest = &tail[n..];
            }
            None => {
                out.push_str("&lt;");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A store item description (HTML, Markdown, BBCode, plain text or a mix)
/// → safe markup for a `RichText` label. See the module header.
pub fn store_description_html(src: &str) -> String {
    if src.trim().is_empty() {
        return String::new();
    }
    let mut s = unescape_breaks(src);
    if looks_like_bbcode(&s) {
        s = crate::we_util::bbcode_markup(&s);
    }
    let tokens = fix_blocks(sanitize(tokenize(&s)));
    // Who breaks lines with `<br>` does not mean anything by `\n`; otherwise
    // (Markdown, plain text, a README with some HTML at the top) `\n` is a line.
    let newlines = !has_breaks(&tokens);
    let html = markdown(tokens, newlines);
    crate::we_util::autolink(&html).trim().to_string()
}

/// Plain text (an extension description, a package summary) → the same safe
/// markup: escaped, with Markdown and line breaks.
pub fn plain_text_html(text: &str) -> String {
    store_description_html(&crate::translator::html_escape(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin() {
        crate::i18n::set_language(Some("en"));
    }

    /// The KDE Store sample of 27.11.2026: HTML with Markdown inside.
    #[test]
    fn ocs_html_with_markdown_renders_headings_lists_and_bold() {
        pin();
        let src = "<p>Authentic <strong>Windows XP</strong> suite!<br /><br />### ✨ Features:<br />- <strong>Start Menu (<code>nl.steelhull.xpstart</code>)</strong>: Green button.<br />- <strong>Tray</strong>: blue.<br /><br />### 🚀 1-Command Install:<br />Run it.</p>";
        let out = store_description_html(src);
        assert!(out.contains("<h3>✨ Features:</h3>"), "{out}");
        assert!(out.contains("<h3>🚀 1-Command Install:</h3>"), "{out}");
        assert!(out.contains("<ul><li><strong>Start Menu (<code>nl.steelhull.xpstart</code>)</strong>: Green button.</li><li><strong>Tray</strong>: blue.</li></ul>"), "{out}");
        assert!(!out.contains("###") && !out.contains("- <strong>"), "{out}");
        assert!(out.contains("Run it."), "{out}");
    }

    /// Heading levels: whatever the author wrote, a description has two page
    /// levels, `h3` (a little larger than the body) and `h4` (body size,
    /// bold) — never larger than the item name, never smaller than the body.
    #[test]
    fn headings_have_two_page_levels() {
        pin();
        let out = store_description_html("# A\n## B\n### C\n#### D\n###### E");
        assert_eq!(out, "<h3>A</h3><h3>B</h3><h3>C</h3><h4>D</h4><h4>E</h4>");
        let raw = store_description_html("<h1>A</h1><h2>B</h2><h5>C</h5><h6>D</h6>");
        assert_eq!(raw, "<h3>A</h3><h3>B</h3><h4>C</h4><h4>D</h4>");
    }

    /// A whole description wrapped in one heading (OCS «Batman conky theme»,
    /// «Candy icons»): only the first line stays the heading.
    #[test]
    fn a_heading_wrapping_the_whole_description_keeps_only_its_first_line() {
        pin();
        let out = store_description_html("<h1>Title<br /><br />Body text.<br />- item</h1>");
        assert_eq!(out, "<h3>Title</h3>Body text.<ul><li>item</li></ul>");
        // A heading with an empty first line waits for its text.
        let out = store_description_html("<h2><br />Title<br />Body</h2>");
        assert!(
            out.starts_with("<h3><br>Title</h3>") || out.starts_with("<h3>Title</h3>"),
            "{out}"
        );
        assert!(out.ends_with("Body"), "{out}");
    }

    /// A code block the OCS editor wrote as `<code>bash&lt;br&gt;…</code>`
    /// becomes `<pre>` without the language word and edge lines.
    #[test]
    fn multi_line_inline_code_becomes_a_block() {
        pin();
        let out = store_description_html(
            "<code>bash&lt;br&gt;~/a/start.sh&lt;br&gt;</code> and <code>x</code>",
        );
        assert_eq!(out, "<pre>~/a/start.sh</pre> and <code>x</code>");
        let out = store_description_html(
            "<code>&lt;br&gt;mkdir -p ~/a&lt;br&gt;cp -r B ~/a/B&lt;br&gt;</code>",
        );
        assert_eq!(out, "<pre>mkdir -p ~/a\ncp -r B ~/a/B</pre>");
    }

    /// A Markdown table → a real table; `|` inside code does not split cells.
    #[test]
    fn markdown_tables_become_tables() {
        pin();
        let out = store_description_html(
            "Look:<br /><br />| Setting | Purpose |<br />|---------|:---:|<br />| <code>A|B</code> | One |<br />| <code>C</code> | Two |",
        );
        assert!(out.contains(&format!("{TABLE_OPEN}<tr><th>Setting</th><th>Purpose</th></tr><tr><td><code>A|B</code></td><td>One</td></tr><tr><td><code>C</code></td><td>Two</td></tr></table>")), "{out}");
        assert!(!out.contains("---"), "{out}");
        // Plain newline Markdown too.
        let out = store_description_html("| a | b |\n|---|---|\n| 1 | 2 |\n\nafter");
        assert!(
            out.starts_with(&format!(
                "{TABLE_OPEN}<tr><th>a</th><th>b</th></tr><tr><td>1</td><td>2</td></tr></table>"
            )),
            "{out}"
        );
        assert!(out.ends_with("after"), "{out}");
        // A lone row with pipes is not a table.
        let out = store_description_html("| just | text |");
        assert!(!out.contains("<table"), "{out}");
        assert_eq!(
            store_description_html(&format!("{TABLE_OPEN}<tr><td>x</td></tr></table>")),
            format!("{TABLE_OPEN}<tr><td>x</td></tr></table>")
        );
        // Foreign table attributes are dropped.
        assert_eq!(
            store_description_html(
                "<table onclick=\"x\" border=\"2\" width=\"100%\"><tr><td>x</td></tr></table>"
            ),
            "<table border=\"2\"><tr><td>x</td></tr></table>"
        );
    }

    /// A tight dash list (no space after the dash) is a list; a lone
    /// `-word` line (a command switch) is not.
    #[test]
    fn tight_dash_lists() {
        pin();
        let out = store_description_html("<p>Requires:<br />-jq<br />-xmlstarlet<br />-lua <br /><br />FEATURES<br />-Calendar</p>");
        assert!(
            out.contains("<ul><li>jq</li><li>xmlstarlet</li><li>lua</li></ul>"),
            "{out}"
        );
        assert!(out.contains("FEATURES"), "{out}");
        let lone = store_description_html("Run it with<br />-v<br />to see more");
        assert!(!lone.contains("<li>"), "{lone}");
    }

    /// `* item` lists the OCS editor turned into emphasis become a list.
    #[test]
    fn emphasis_bullets_become_a_list() {
        pin();
        let out = store_description_html("Includes:<br /><br /><em> CPU usage<br /></em> Weather<br /><em> Moon phases<br /><br />End.");
        assert!(
            out.contains("<ul><li>CPU usage</li><li>Weather</li><li>Moon phases</li></ul>"),
            "{out}"
        );
        assert!(!out.contains("<em>") && !out.contains("</em>"), "{out}");
        // A real emphasis stays.
        assert_eq!(
            store_description_html("A <em>very</em> nice theme"),
            "A <em>very</em> nice theme"
        );
    }

    #[test]
    fn markdown_inline_bold_italic_code_links() {
        pin();
        let out = store_description_html("Some **bold**, *italic*, `x = 1`, ~~old~~ and [site](https://example.org/a).\n2 * 3 * 4");
        assert!(
            out.contains("<b>bold</b>") && out.contains("<i>italic</i>"),
            "{out}"
        );
        assert!(
            out.contains("<code>x = 1</code>") && out.contains("<s>old</s>"),
            "{out}"
        );
        assert!(
            out.contains("<a href=\"https://example.org/a\">site</a>"),
            "{out}"
        );
        assert!(out.contains("<br>2 * 3 * 4"), "{out}");
    }

    #[test]
    fn plain_markdown_with_newlines_lists_and_fences() {
        pin();
        let out = store_description_html(
            "# Title\n\n1. one\n2. two\n\nText\n```\n**not bold**\n```\n> quoted\n---",
        );
        assert!(out.starts_with("<h3>Title</h3>"), "{out}");
        assert!(out.contains("<ol><li>one</li><li>two</li></ol>"), "{out}");
        assert!(out.contains("<pre>**not bold**\n</pre>"), "{out}");
        assert!(out.contains("<blockquote>quoted</blockquote>"), "{out}");
        assert!(out.contains("<hr>"), "{out}");
    }

    #[test]
    fn escaped_breaks_become_line_breaks() {
        pin();
        assert_eq!(
            store_description_html("a&lt;br&gt;b&lt;br /&gt;c &lt;b&gt;"),
            "a<br>b<br>c &lt;b&gt;"
        );
    }

    /// Security: no scripts, no styles, no event attributes, no dangerous link
    /// schemes, and no network pictures loaded by themselves.
    #[test]
    fn unsafe_markup_is_removed_and_pictures_become_links() {
        pin();
        let out = store_description_html(
            "<script>alert(1)</script><style>p{}</style><p onclick=\"x()\" style=\"color:red\">Hi</p>\
             <a href=\"javascript:alert(1)\">bad</a> <a href='https://ok.example/'>ok</a>\
             <img src=\"https://cdn.example/p.png\" onerror=\"x()\"><iframe src=\"https://e\">in</iframe>",
        );
        assert!(
            !out.contains("script") && !out.contains("alert") && !out.contains("style"),
            "{out}"
        );
        assert!(
            !out.contains("onclick") && !out.contains("onerror") && !out.contains("iframe"),
            "{out}"
        );
        assert!(out.contains("<p>Hi</p>"), "{out}");
        assert!(out.contains("<a>bad</a>"), "{out}");
        assert!(
            out.contains("<a href=\"https://ok.example/\">ok</a>"),
            "{out}"
        );
        assert!(!out.contains("<img"), "{out}");
        assert!(
            out.contains("🖼 <a href=\"https://cdn.example/p.png\">picture</a>"),
            "{out}"
        );
        let md = store_description_html("![shot](https://cdn.example/s.png) [x](javascript:y)");
        assert!(
            md.contains("🖼 <a href=\"https://cdn.example/s.png\">shot</a>") && md.ends_with(" x"),
            "{md}"
        );
    }

    /// An unknown tag is a word, not markup: `<name>` in a README stays visible.
    #[test]
    fn unknown_tags_are_shown_as_text() {
        pin();
        assert_eq!(
            store_description_html("Run <name> --help"),
            "Run &lt;name&gt; --help"
        );
    }

    #[test]
    fn bbcode_descriptions_are_rendered_through_the_shared_passes() {
        pin();
        let out = store_description_html(
            "[b]Big[/b] [url=https://x.example]site[/url]\n[list][*]one[*]two[/list]",
        );
        assert!(out.contains("<b>Big</b>"), "{out}");
        assert!(
            out.contains("<a href=\"https://x.example\">site</a>"),
            "{out}"
        );
        assert!(out.contains("<li>one"), "{out}");
    }

    #[test]
    fn code_is_left_as_written() {
        pin();
        let out = store_description_html(
            "<pre>### not a heading\n- not a list **x**</pre><code>**y**</code>",
        );
        assert!(
            out.contains("<pre>### not a heading\n- not a list **x**</pre>"),
            "{out}"
        );
        assert!(out.contains("<code>**y**</code>"), "{out}");
    }

    /// The output passes through unchanged: the function runs before the
    /// translation and again on display.
    #[test]
    fn rendering_is_idempotent() {
        pin();
        for src in [
            "<p>Hi<br />### H<br />- <strong>a</strong><br />- b<br /><br />End</p>",
            "# T\n\n- a\n- b\n\nText **x** [l](https://e.example)\n```\ncode\n```",
            "Plain https://example.org text",
            "<img src=\"https://e.example/p.png\"> ok",
            "<h1>T<br /><br />## S<br />| a | b |<br />|---|---|<br />| <code>X</code> | y |</h1>",
            "<code>bash&lt;br&gt;run.sh&lt;br&gt;</code>",
        ] {
            let once = store_description_html(src);
            assert_eq!(store_description_html(&once), once, "{src}");
        }
    }

    #[test]
    fn bare_addresses_become_links_and_plain_text_is_escaped() {
        pin();
        let out = store_description_html("See https://example.org/x for more");
        assert_eq!(
            out,
            "See <a href=\"https://example.org/x\">https://example.org/x</a> for more"
        );
        assert_eq!(plain_text_html("a < b\n**c**"), "a &lt; b<br><b>c</b>");
        assert_eq!(store_description_html("  "), "");
    }
}
