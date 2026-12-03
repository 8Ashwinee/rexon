//! Nemo actions for Caja: translating a Cinnamon Spices `.nemo_action` into a
//! caja-actions menu item (the DES-EMA `.desktop` format, `Type=Action`, read
//! from `$XDG_DATA_DIRS/file-manager/actions`).
//!
//! Only decisions live here: parsing the Nemo keyfile, the token table, the
//! conditions, the output text. Installing (where the files go, enabling,
//! removal) is `cinnamon_spices` with the `caja-action` spice type.
//!
//! What the two programs do with a command line (measured against the Nemo
//! `sample.nemo_action` and the caja-actions sources, 29.11.2026):
//! * **Nemo** substitutes its tokens TEXTUALLY into `Exec` (paths are escaped
//!   with backslashes, or wrapped in `Quote`, joined with `Separator`) and then
//!   splits the result like a shell (`g_shell_parse_argv`). Without a
//!   selection `%F` and `%e` give the current folder, `%U` its URI, `%f` its
//!   name. `<…>` around `Exec` means "relative to the actions folder".
//! * **caja-actions** substitutes ITS tokens with every name already in single
//!   quotes (`g_shell_quote`), so quotes around a token in the source must go.
//!   The letters overlap but mean other things: `%f` is a full path, `%d` the
//!   folder of a file, `%b` a base name, `%w` a base name without the
//!   extension, `%D` a list of folders. If the FIRST token of a command is a
//!   singular one, the command runs once per selected file. In the background
//!   menu the "selection" is the current folder itself.
//! * `ShowIfTrue` of a PROFILE gets the same parameters expanded against the
//!   selection (`caja-actions.c`, `expand_tokens_context`; in the
//!   `[Desktop Entry]` group it is checked before that expansion), but the
//!   names go in UNQUOTED, so they are passed to `sh -c` as positional
//!   parameters — a path with a space still breaks the check (fixed upstream
//!   by mate-desktop/caja-actions#41). It passes only when the output is
//!   exactly `true` — `echo true` prints a newline and fails.
//! * `ShowIfRegistered` hides an action whatever the name (that check never
//!   passes in caja-actions 1.28), so D-Bus conditions go through `ShowIfTrue`.
//! * `ExecutionMode=Terminal` uses a terminal pattern that is empty by
//!   default — the command then runs without any terminal. A terminal is
//!   therefore put into `Exec` explicitly.
//!
//! When a command cannot be expressed with caja tokens alone (a token inside
//! a word, a "first file" value in a multi-file command, a non-blank
//! separator, an `exec` condition that looks at the files), it becomes a small
//! `sh -c` wrapper that gets the files as positional parameters and computes
//! the Nemo values from them.

use crate::i18n::trf;

/// The keyfile group of a Nemo action.
pub const NEMO_GROUP: &str = "Nemo Action";
/// The keyfile group of a caja action.
pub const CAJA_GROUP: &str = "Desktop Entry";
/// The profile name in the files we write.
pub const PROFILE: &str = "main";
/// Our mark in a written file: the spice key it came from.
pub const ORIGIN_KEY: &str = "X-Rexon-Nemo-Action";
/// Our mark on the second file of a `Selection=any` action (the folder
/// background menu): it is enabled, disabled and removed together with the
/// first one and has no tile of its own.
pub const COMPANION_KEY: &str = "X-Rexon-Companion";
/// The file name prefix of the actions Rexon writes.
pub const FILE_PREFIX: &str = "rexon-";
/// The file name suffix of a written action.
pub const FILE_EXT: &str = ".desktop";

/// The file names of a translated action: the main one and, for
/// `Selection=any`, the background menu companion.
pub fn file_names(key: &str) -> (String, String) {
    (
        format!("{FILE_PREFIX}{key}{FILE_EXT}"),
        format!("{FILE_PREFIX}{key}-folder{FILE_EXT}"),
    )
}

/// The spice key from a file name we wrote (`rexon-<key>.desktop`, also the
/// companion `rexon-<key>-folder.desktop`).
pub fn key_of_file(name: &str) -> Option<&str> {
    let stem = name.strip_prefix(FILE_PREFIX)?.strip_suffix(FILE_EXT)?;
    Some(stem.strip_suffix("-folder").unwrap_or(stem))
}

// ═══════════════════════════════════════════════════════════════════════
//  Catalog actions that make no sense in Caja
// ═══════════════════════════════════════════════════════════════════════

/// Catalog actions the section does not offer: they need Cinnamon or Nemo
/// themselves (checked against the archives on 29.11.2026; the same verdict
/// [`foreign_refusal`] gives for their files, the test keeps both in step).
/// New catalog entries are judged at install time by [`translate`].
pub const HIDDEN_KEYS: &[&str] = &[
    // Opens the Cinnamon settings, shown only while Cinnamon is on D-Bus.
    "cinnamon-system-settings@100savage",
    // Reloads Cinnamon desklets.
    "reload-all-desklets@rcalixte",
    // Restarts the Cinnamon shell.
    "restart-cinnamon@claudiux",
    // Opens the link target in a new Nemo tab (`nemo -t --existing-window`).
    "link-target-to-tab@mdpenguin",
    // Takes the terminal from the Cinnamon settings schema.
    "run-in-terminal@alextpedro",
    // Works only in Nemo search results and opens a Nemo tab.
    "search-path-to-tab@mdpenguin",
];

/// Whether the catalog entry is hidden from the Caja section: it needs
/// Cinnamon or Nemo ([`HIDDEN_KEYS`]).
pub fn hidden(key: &str) -> bool {
    HIDDEN_KEYS.contains(&key)
}

// ═══════════════════════════════════════════════════════════════════════
//  The Nemo keyfile
// ═══════════════════════════════════════════════════════════════════════

/// One key of a keyfile group, in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
}

/// GKeyFile value escapes: `\s \n \t \r \\`.
fn unescape_value(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// A value written back into a keyfile (the reverse of [`unescape_value`]).
pub fn escape_value(v: &str) -> String {
    let mut out = String::new();
    for (i, c) in v.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if i == 0 => out.push_str("\\s"),
            _ => out.push(c),
        }
    }
    out
}

/// The keys of one group (`[Nemo Action]`, `[Desktop Entry]`), values
/// unescaped. Spaces around `=` are ignored, as GKeyFile does.
pub fn group_entries(text: &str, group: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let t = line.trim_start();
        if t.starts_with('[') {
            inside = t.trim_end() == format!("[{group}]");
            continue;
        }
        if !inside || t.starts_with('#') || t.is_empty() {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            out.push(Entry {
                key: k.trim().to_string(),
                value: unescape_value(v.trim_start().trim_end_matches(['\r', '\n'])),
            });
        }
    }
    out
}

fn get<'a>(entries: &'a [Entry], key: &str) -> Option<&'a str> {
    entries
        .iter()
        .find(|e| e.key == key)
        .map(|e| e.value.as_str())
}

/// A `;` list (`\;` keeps a semicolon), empty items dropped.
fn list(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut it = v.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&';') => {
                it.next();
                cur.push(';');
            }
            ';' => {
                out.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

// ═══════════════════════════════════════════════════════════════════════
//  Why an action is not translated
// ═══════════════════════════════════════════════════════════════════════

/// Why an action is not offered for Caja. The text for the person —
/// [`Refusal::message`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No `Exec` (Nemo does not load such a file either).
    NoCommand,
    /// It controls the Cinnamon desktop itself; `what` — what gave it away.
    Cinnamon { what: String },
    /// It drives the Nemo window (tabs, search results).
    Nemo { what: String },
    /// A token Caja has nothing for (`%D` — a device, `%X` — a window).
    Token { token: char },
    /// A condition Caja has nothing for (`removable`, `sidebar-only`,
    /// a gsettings comparison).
    Condition { what: String },
    /// The command line can't be split into words (an unclosed quote) or uses
    /// a token in a way the translation can't keep.
    Command { what: String },
}

impl Refusal {
    /// The explanation for the person; `name` — the action name on the card.
    pub fn message(&self, name: &str) -> String {
        match self {
            Refusal::NoCommand => trf(
                "“%1” is damaged: it doesn't say what to run.",
                &[&name],
            ),
            Refusal::Cinnamon { .. } => trf(
                "“%1” only works in the Cinnamon desktop, so it isn't added to Caja.",
                &[&name],
            ),
            Refusal::Nemo { .. } => trf(
                "“%1” controls the Nemo file manager window, so it can't work in Caja.",
                &[&name],
            ),
            Refusal::Token { .. } | Refusal::Command { .. } => trf(
                "“%1” uses a Nemo feature Caja doesn't have, so it isn't added to Caja.",
                &[&name],
            ),
            Refusal::Condition { .. } => trf(
                "“%1” is shown in Nemo only in a situation Caja can't recognize, so it isn't added to Caja.",
                &[&name],
            ),
        }
    }

    /// The developer detail for the log.
    pub fn detail(&self) -> String {
        match self {
            Refusal::NoCommand => "no Exec".into(),
            Refusal::Cinnamon { what } => format!("needs Cinnamon: {what}"),
            Refusal::Nemo { what } => format!("needs Nemo: {what}"),
            Refusal::Token { token } => format!("token %{token}"),
            Refusal::Condition { what } => format!("condition {what}"),
            Refusal::Command { what } => format!("command: {what}"),
        }
    }
}

// ═══════════════════════════════════════════════════════════════════════
//  Files of the action that need Cinnamon or Nemo
// ═══════════════════════════════════════════════════════════════════════

fn word_at(line: &str, word: &str) -> bool {
    let b = line.as_bytes();
    let w = word.len();
    let boundary =
        |c: u8| !(c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'.' || c == b'/');
    let mut from = 0;
    while let Some(pos) = line[from..].find(word) {
        let i = from + pos;
        let before_ok = i == 0 || boundary(b[i - 1]);
        let after_ok = i + w == b.len() || boundary(b[i + w]);
        if before_ok && after_ok {
            return true;
        }
        from = i + w;
    }
    false
}

/// What in one line of code ties it to Cinnamon or Nemo.
fn foreign_line(line: &str) -> Option<Refusal> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with("//") {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    for marker in ["org.cinnamon", "cinnamon-dbus-command", "cinnamon-settings"] {
        if lower.contains(marker) {
            return Some(Refusal::Cinnamon {
                what: marker.to_string(),
            });
        }
    }
    if word_at(t, "cinnamon") && (t.contains("cinnamon -r") || t.contains("cinnamon --replace")) {
        return Some(Refusal::Cinnamon {
            what: "cinnamon --replace".into(),
        });
    }
    // `nemo` as a program: at the start of a command, after a separator or as a
    // quoted argv item. `.local/share/nemo/actions`, `NEMO_DEBUG` and
    // `.nemo_action` are not that.
    let starts_cmd = |i: usize| -> bool {
        let before = t[..i].trim_end();
        before.is_empty()
            || before.ends_with(['|', ';', '&', '(', '`'])
            || before.ends_with("$(")
            || before.ends_with("exec")
    };
    let mut from = 0;
    while let Some(pos) = t[from..].find("nemo") {
        let i = from + pos;
        let end = i + 4;
        let after = t[end..].chars().next();
        let after_ok = after.is_none_or(|c| c.is_whitespace() || c == '"' || c == '\'');
        let before = t[..i].chars().last();
        let quoted =
            matches!(before, Some('"') | Some('\'')) && matches!(after, Some('"') | Some('\''));
        if after_ok && (quoted || (before.is_none_or(char::is_whitespace) && starts_cmd(i))) {
            return Some(Refusal::Nemo {
                what: t.trim().chars().take(80).collect(),
            });
        }
        from = end;
    }
    None
}

/// The first sign that the action needs Cinnamon or Nemo: in its own
/// `Exec`/`Conditions` or in the code files next to it (`(path, text)`).
/// Comment lines don't count.
pub fn foreign_refusal(entries: &[Entry], scripts: &[(String, String)]) -> Option<Refusal> {
    for key in ["Exec", "Conditions"] {
        if let Some(v) = get(entries, key) {
            if v.to_ascii_lowercase().contains("org.cinnamon") {
                return Some(Refusal::Cinnamon {
                    what: format!("{key}: {v}"),
                });
            }
            if let Some(r) = foreign_line(v.trim_start_matches('<')) {
                return Some(r);
            }
        }
    }
    for (_, text) in scripts {
        if let Some(r) = text.lines().find_map(foreign_line) {
            return Some(r);
        }
    }
    None
}

// ═══════════════════════════════════════════════════════════════════════
//  xenity → zenity
// ═══════════════════════════════════════════════════════════════════════

/// Which zenity replaces xenity (Linux Mint's zenity fork: the same command
/// line, only Arch packages it). zenity 4 renamed `--icon-name` to `--icon`;
/// every other option the catalog uses (checked 29.11.2026 against
/// `zenity --help-all` 4.2 and `xenity --help-all` 3.44) is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zenity {
    V3,
    V4,
}

impl Zenity {
    /// From `zenity --version` (`4.2.2`).
    pub fn from_version(v: &str) -> Option<Zenity> {
        let major: u32 = v.trim().split('.').next()?.parse().ok()?;
        Some(if major >= 4 { Zenity::V4 } else { Zenity::V3 })
    }
}

fn replace_words(text: &str, from: &str, to: &str) -> String {
    let b = text.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'-';
    let mut out = String::new();
    let mut last = 0;
    let mut from_i = 0;
    while let Some(pos) = text[from_i..].find(from) {
        let i = from_i + pos;
        let e = i + from.len();
        let ok = (i == 0 || !ident(b[i - 1])) && (e == b.len() || !ident(b[e]));
        if ok {
            out.push_str(&text[last..i]);
            out.push_str(to);
            last = e;
        }
        from_i = e;
    }
    out.push_str(&text[last..]);
    out
}

/// The text with xenity replaced by zenity (and `--icon-name` → `--icon` for
/// zenity 4). `None` — the text has no xenity.
pub fn with_zenity(text: &str, z: Zenity) -> Option<String> {
    let swapped = replace_words(text, "xenity", "zenity");
    if swapped == text {
        return None;
    }
    Some(match z {
        Zenity::V4 => swapped.replace("--icon-name", "--icon"),
        Zenity::V3 => swapped,
    })
}

/// Whether the action uses xenity: in its dependencies, command or files.
pub fn uses_xenity(entries: &[Entry], scripts: &[(String, String)]) -> bool {
    let has = |t: &str| replace_words(t, "xenity", "zenity") != t;
    ["Exec", "Conditions", "Dependencies"]
        .iter()
        .filter_map(|k| get(entries, k))
        .any(has)
        || scripts.iter().any(|(_, t)| has(t))
}

// ═══════════════════════════════════════════════════════════════════════
//  Shell words with Nemo tokens
// ═══════════════════════════════════════════════════════════════════════

/// The Nemo tokens (`sample.nemo_action`, `nemo-action-symbols.h`).
const NEMO_TOKENS: &str = "FUPRfNpDeX";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Bare,
    Single,
    Double,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// Literal text after shell unquoting.
    Lit(String),
    /// A Nemo token and the quoting it stood in.
    Tok(char, Ctx),
}

type Word = Vec<Part>;

fn push_lit(w: &mut Word, c: char) {
    if let Some(Part::Lit(s)) = w.last_mut() {
        s.push(c);
    } else {
        w.push(Part::Lit(c.to_string()));
    }
}

/// Split a command line like `g_shell_parse_argv` does, keeping where the
/// Nemo tokens stood. `%%` is a literal percent sign; a `%` before any other
/// letter stays literal (Nemo does not touch it).
fn lex(s: &str) -> Result<Vec<Word>, Refusal> {
    let mut words: Vec<Word> = Vec::new();
    let mut cur: Word = Vec::new();
    let mut in_word = false;
    let mut ctx = Ctx::Bare;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '%' {
            match it.peek().copied() {
                Some('%') => {
                    it.next();
                    push_lit(&mut cur, '%');
                    in_word = true;
                    continue;
                }
                Some(t) if NEMO_TOKENS.contains(t) => {
                    it.next();
                    cur.push(Part::Tok(t, ctx));
                    in_word = true;
                    continue;
                }
                _ => {}
            }
        }
        match ctx {
            Ctx::Single => {
                if c == '\'' {
                    ctx = Ctx::Bare;
                } else {
                    push_lit(&mut cur, c);
                }
            }
            Ctx::Double => match c {
                '"' => ctx = Ctx::Bare,
                '\\' => match it.peek().copied() {
                    Some(n @ ('$' | '`' | '"' | '\\')) => {
                        it.next();
                        push_lit(&mut cur, n);
                    }
                    Some('\n') => {
                        it.next();
                    }
                    _ => push_lit(&mut cur, '\\'),
                },
                _ => push_lit(&mut cur, c),
            },
            Ctx::Bare => match c {
                ' ' | '\t' | '\n' => {
                    if in_word {
                        words.push(std::mem::take(&mut cur));
                        in_word = false;
                    }
                }
                '\'' => {
                    ctx = Ctx::Single;
                    in_word = true;
                }
                '"' => {
                    ctx = Ctx::Double;
                    in_word = true;
                }
                '\\' => {
                    match it.next() {
                        Some('\n') => {}
                        Some(n) => {
                            push_lit(&mut cur, n);
                            in_word = true;
                        }
                        None => push_lit(&mut cur, '\\'),
                    };
                }
                '#' if !in_word => {
                    for n in it.by_ref() {
                        if n == '\n' {
                            break;
                        }
                    }
                }
                _ => {
                    push_lit(&mut cur, c);
                    in_word = true;
                }
            },
        }
    }
    if ctx != Ctx::Bare {
        return Err(Refusal::Command {
            what: format!("unclosed quote in {s}"),
        });
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

fn lit_of(w: &Word) -> Option<&str> {
    match w.as_slice() {
        [Part::Lit(s)] => Some(s),
        _ => None,
    }
}

fn has_tokens(w: &Word) -> bool {
    w.iter().any(|p| matches!(p, Part::Tok(..)))
}

// ═══════════════════════════════════════════════════════════════════════
//  What a token means
// ═══════════════════════════════════════════════════════════════════════

/// The menu an action is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Menu {
    /// Right click on files; `single` — exactly one file is selected.
    Files { single: bool },
    /// Right click on the folder background (Nemo `Selection=none`).
    Folder,
}

/// A Nemo value in terms of the caja "selection" (in the background menu
/// that is the current folder itself, `$1` in a wrapper).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Val {
    /// Paths of all selected files; `sep` — joined into one argument with it.
    Paths { sep: Option<String> },
    /// URIs of all selected files.
    Uris,
    /// The path of the first item (the folder itself in the background menu).
    Path1,
    /// The URI of the first item.
    Uri1,
    /// The folder of the first item.
    Dir1,
    /// The name of the first item.
    Base1,
    /// The name of the first item without the extension.
    Stem1,
    /// The name of the folder of the first item.
    DirName1,
}

impl Val {
    fn is_list(&self) -> bool {
        matches!(self, Val::Paths { .. } | Val::Uris)
    }

    /// The caja token that gives exactly this value.
    fn caja_token(&self) -> Option<&'static str> {
        match self {
            Val::Paths { sep: None } => Some("%F"),
            Val::Uris => Some("%U"),
            Val::Path1 => Some("%f"),
            Val::Uri1 => Some("%u"),
            Val::Dir1 => Some("%d"),
            Val::Base1 => Some("%b"),
            Val::Stem1 => Some("%w"),
            Val::Paths { sep: Some(_) } | Val::DirName1 => None,
        }
    }

    /// The same value computed in `sh` from the positional parameters (the
    /// selected paths), as text that goes INSIDE double quotes.
    fn shell_inner(&self) -> Option<String> {
        Some(match self {
            Val::Paths { sep: None } => "$*".into(),
            Val::Paths { sep: Some(sep) } => {
                let sep = dquote_inner(sep);
                format!("$(s=; for a; do s=\"$s${{s:+{sep}}}$a\"; done; printf %s \"$s\")")
            }
            Val::Path1 => "$1".into(),
            Val::Dir1 => "$(dirname -- \"$1\")".into(),
            Val::Base1 => "$(basename -- \"$1\")".into(),
            Val::Stem1 => "$(b=$(basename -- \"$1\"); printf %s \"${b%.*}\")".into(),
            Val::DirName1 => "$(basename -- \"$(dirname -- \"$1\")\")".into(),
            Val::Uris | Val::Uri1 => return None,
        })
    }
}

/// Text made safe inside `"…"`.
fn dquote_inner(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if matches!(c, '$' | '`' | '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What the Nemo token gives in this menu (`nemo-action.c`,
/// `get_insertion_string`: without a selection the list tokens fall back to the
/// current folder).
fn nemo_value(tok: char, menu: Menu, sep: &Option<String>) -> Result<Val, Refusal> {
    let files = matches!(menu, Menu::Files { .. });
    Ok(match tok {
        'F' if files => Val::Paths { sep: sep.clone() },
        'U' if files => Val::Uris,
        'F' => Val::Path1,
        'U' => Val::Uri1,
        'P' if files => Val::Dir1,
        'P' => Val::Path1,
        'R' if files => {
            return Err(Refusal::Command {
                what: "%R with a selection".into(),
            })
        }
        'R' => Val::Uri1,
        'f' | 'N' => Val::Base1,
        'p' if files => Val::DirName1,
        'p' => Val::Base1,
        'e' if files => Val::Stem1,
        'e' => Val::Path1,
        other => return Err(Refusal::Token { token: other }),
    })
}

// ═══════════════════════════════════════════════════════════════════════
//  Commands
// ═══════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, PartialEq, Eq)]
enum Frag {
    Lit(String),
    Val(Val),
}

/// One argument: literal pieces and values glued together.
type Arg = Vec<Frag>;

fn lit(s: &str) -> Arg {
    vec![Frag::Lit(s.to_string())]
}

/// What the translation needs to know about the Nemo action.
struct Shape {
    menu: Menu,
    /// The joining separator for list tokens (`Separator` after shell
    /// unquoting), when it is not just blanks.
    sep: Option<String>,
    /// The folder the `<…>` commands live in.
    dir: String,
    /// The home folder (for `$HOME` inside a simple `sh -c` command).
    home: String,
}

fn is_shell(argv0: &str) -> bool {
    matches!(
        argv0.rsplit('/').next().unwrap_or(""),
        "sh" | "bash" | "dash" | "zsh"
    )
}

/// The `<…>` form: the command is relative to the actions folder (Nemo
/// prepends `<folder>/` to the whole string).
fn strip_custom(raw: &str, dir: &str) -> String {
    let t = raw.trim();
    if t.starts_with('<') && t.ends_with('>') {
        let inner = t.trim_start_matches('<');
        let inner = inner.split(['<', '>']).next().unwrap_or("");
        format!("{}/{inner}", dir.trim_end_matches('/'))
    } else {
        t.to_string()
    }
}

fn word_to_arg(w: &Word, shape: &Shape) -> Result<Arg, Refusal> {
    let mut out = Vec::new();
    let alone = w.len() == 1;
    for p in w {
        match p {
            Part::Lit(s) => out.push(Frag::Lit(s.clone())),
            Part::Tok(t, _) => {
                let mut v = nemo_value(*t, shape.menu, &shape.sep)?;
                // A list glued to other text ("--files=%F"): Nemo glues the
                // FIRST path and lets the others become words of their own.
                // With one file selected that is exactly the first path.
                if v.is_list() && !alone {
                    match (shape.menu, &v) {
                        (Menu::Files { single: true }, Val::Paths { .. }) => v = Val::Path1,
                        (Menu::Files { single: true }, Val::Uris) => v = Val::Uri1,
                        _ => {
                            return Err(Refusal::Command {
                                what: "a file list glued to other text".into(),
                            })
                        }
                    }
                }
                out.push(Frag::Val(v));
            }
        }
    }
    Ok(out)
}

/// A simple command inside `sh -c '…'`: words without operators, redirections,
/// substitutions or globs; `$HOME` is the only variable. Such a command is
/// unwrapped and translated as a plain one.
fn simple_code(code: &str, home: &str) -> Option<String> {
    let mut out = String::new();
    let mut ctx = Ctx::Bare;
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        match (ctx, c) {
            (Ctx::Single, '\'') => ctx = Ctx::Bare,
            (Ctx::Single, _) => {}
            (Ctx::Bare, '\'') => ctx = Ctx::Single,
            (Ctx::Bare, '"') => ctx = Ctx::Double,
            (Ctx::Double, '"') => ctx = Ctx::Bare,
            (Ctx::Bare | Ctx::Double, '$') => {
                let rest: String = it.clone().take(6).collect();
                let name = if rest.starts_with("{HOME}") {
                    "{HOME}"
                } else if rest.starts_with("HOME")
                    && !rest[4..].starts_with(|n: char| n.is_ascii_alphanumeric() || n == '_')
                {
                    "HOME"
                } else {
                    return None;
                };
                for _ in 0..name.len() {
                    it.next();
                }
                // The home path in single quotes keeps any character.
                out.push_str(&format!("'{}'", home.replace('\'', "'\\''")));
                if ctx == Ctx::Double {
                    // Close and reopen the double quotes around it.
                    out.insert(out.len() - home.len() - 2, '"');
                    out.push('"');
                }
                continue;
            }
            (
                Ctx::Bare,
                '|' | '&' | ';' | '<' | '>' | '(' | ')' | '`' | '*' | '?' | '[' | '~' | '{' | '}',
            )
            | (Ctx::Double, '`') => return None,
            _ => {}
        }
        out.push(c);
    }
    Some(out)
}

/// Rewrite the Nemo tokens inside shell code for positional parameters.
fn rewrite_code(code: &str, shape: &Shape) -> Result<String, Refusal> {
    // The code's own parameters would now mean the selected files.
    for p in [
        "$1", "$2", "$3", "$4", "$5", "$6", "$7", "$8", "$9", "$@", "$*", "$#", "${1",
    ] {
        if code.contains(p) {
            return Err(Refusal::Command {
                what: format!("sh -c code with its own {p} and Nemo tokens"),
            });
        }
    }
    let mut out = String::new();
    let mut ctx = Ctx::Bare;
    let mut it = code.chars().peekable();
    while let Some(c) = it.next() {
        if c == '%' {
            match it.peek().copied() {
                Some('%') => {
                    it.next();
                    out.push('%');
                    continue;
                }
                Some(t) if NEMO_TOKENS.contains(t) => {
                    it.next();
                    let v = nemo_value(t, shape.menu, &shape.sep)?;
                    let inner = v.shell_inner().ok_or_else(|| Refusal::Command {
                        what: format!("%{t} inside sh -c code"),
                    })?;
                    let whole_list = matches!(v, Val::Paths { sep: None });
                    match ctx {
                        Ctx::Bare if whole_list => out.push_str("\"$@\""),
                        Ctx::Bare => out.push_str(&format!("\"{inner}\"")),
                        Ctx::Double => out.push_str(&inner),
                        Ctx::Single => out.push_str(&format!("'\"{inner}\"'")),
                    }
                    continue;
                }
                _ => {}
            }
        }
        match (ctx, c) {
            (Ctx::Bare, '\'') => ctx = Ctx::Single,
            (Ctx::Single, '\'') => ctx = Ctx::Bare,
            (Ctx::Bare, '"') => ctx = Ctx::Double,
            (Ctx::Double, '"') => ctx = Ctx::Bare,
            (Ctx::Bare | Ctx::Double, '\\') => {
                out.push(c);
                if let Some(n) = it.next() {
                    out.push(n);
                }
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    Ok(out)
}

/// The Nemo command (after `<…>`) as caja arguments. `Ok(argv)` where each
/// argument is literal text or Nemo values.
fn command_args(raw: &str, shape: &Shape) -> Result<Vec<Arg>, Refusal> {
    let line = strip_custom(raw, &shape.dir);
    let words = lex(&line)?;
    if words.is_empty() {
        return Err(Refusal::NoCommand);
    }
    // `sh -c 'code'` / `env bash -c 'code'` with tokens inside the code.
    let c_at = words.iter().position(|w| lit_of(w) == Some("-c"));
    if let Some(ci) = c_at.filter(|&ci| ci + 1 < words.len()) {
        let prefix_shell = match words[..ci].iter().map(lit_of).collect::<Option<Vec<_>>>() {
            Some(p) => {
                matches!(p.as_slice(), [s] if is_shell(s))
                    || matches!(p.as_slice(), [e, s] if e.rsplit('/').next() == Some("env") && is_shell(s))
            }
            None => false,
        };
        let code_word = &words[ci + 1];
        if prefix_shell && has_tokens(code_word) {
            // The code text with the tokens put back where they stood.
            let mut code = String::new();
            for p in code_word {
                match p {
                    Part::Lit(s) => code.push_str(&s.replace('%', "%%")),
                    Part::Tok(t, _) => {
                        code.push('%');
                        code.push(*t);
                    }
                }
            }
            if words.len() > ci + 2 {
                return Err(Refusal::Command {
                    what: "sh -c code with tokens and its own arguments".into(),
                });
            }
            if let Some(simple) = simple_code(&code, &shape.home) {
                return command_args(
                    &simple,
                    &Shape {
                        dir: String::new(),
                        ..shape_clone(shape)
                    },
                );
            }
            let rewritten = rewrite_code(&code, shape)?;
            let mut argv: Vec<Arg> = words[..ci]
                .iter()
                .map(|w| lit(lit_of(w).unwrap_or("")))
                .collect();
            argv.push(lit("-c"));
            argv.push(lit(&rewritten));
            argv.push(lit("sh"));
            argv.push(vec![Frag::Val(match shape.menu {
                Menu::Files { .. } => Val::Paths { sep: None },
                Menu::Folder => Val::Path1,
            })]);
            return Ok(argv);
        }
    }
    words.iter().map(|w| word_to_arg(w, shape)).collect()
}

fn shape_clone(s: &Shape) -> Shape {
    Shape {
        menu: s.menu,
        sep: s.sep.clone(),
        dir: s.dir.clone(),
        home: s.home.clone(),
    }
}

/// A word for `g_shell_parse_argv`: as is or in single quotes.
fn sh_word(s: &str) -> String {
    crate::compositor_autostart::shell_quote(s)
}

/// An argument rendered as shell text for a wrapper body.
fn render_shell(arg: &Arg) -> Result<String, Refusal> {
    if let [Frag::Val(Val::Paths { sep: None })] = arg.as_slice() {
        return Ok("\"$@\"".into());
    }
    let mut out = String::new();
    for f in arg {
        match f {
            Frag::Lit(s) if arg.len() == 1 => out.push_str(&sh_word(s)),
            Frag::Lit(s) => out.push_str(&format!("'{}'", s.replace('\'', "'\\''"))),
            Frag::Val(v) => {
                let inner = v.shell_inner().ok_or_else(|| Refusal::Command {
                    what: "a URI in a command that needs a wrapper".into(),
                })?;
                out.push('"');
                out.push_str(&inner);
                out.push('"');
            }
        }
    }
    if out.is_empty() {
        out.push_str("''");
    }
    Ok(out)
}

/// A caja `Exec` fragment for literal text: quoted, `%` doubled.
fn caja_lit(s: &str) -> String {
    sh_word(s).replace('%', "%%")
}

/// The argv as a caja command if it can be one: every argument is literal or
/// exactly one value with a caja token, and the run count matches Nemo (one
/// run: no "first file" value in a command that may get several files).
fn direct_exec(argv: &[Arg], menu: Menu) -> Option<String> {
    let mut parts = Vec::new();
    let mut singular = false;
    for a in argv {
        match a.as_slice() {
            [Frag::Val(v)] => {
                singular |= !v.is_list();
                parts.push(v.caja_token()?.to_string());
            }
            frags if frags.iter().all(|f| matches!(f, Frag::Lit(_))) => {
                let text: String = frags
                    .iter()
                    .map(|f| match f {
                        Frag::Lit(s) => s.as_str(),
                        Frag::Val(_) => "",
                    })
                    .collect();
                parts.push(caja_lit(&text));
            }
            _ => return None,
        }
    }
    if singular && menu == (Menu::Files { single: false }) {
        return None;
    }
    Some(parts.join(" "))
}

/// The arguments of a wrapper: the selected paths (in the background menu —
/// the folder), the same `$@` the body computes everything from.
fn wrapper_args(menu: Menu) -> &'static str {
    match menu {
        Menu::Files { .. } => "%F",
        Menu::Folder => "%f",
    }
}

fn render_line(argv: &[Arg]) -> Result<String, Refusal> {
    Ok(argv
        .iter()
        .map(render_shell)
        .collect::<Result<Vec<_>, _>>()?
        .join(" "))
}

/// `sh -c '<body>' sh %F` as a caja command.
fn wrapper_exec(body: &str, menu: Menu) -> String {
    format!(
        "sh -c {} sh {}",
        sh_word(body).replace('%', "%%"),
        wrapper_args(menu)
    )
}

// ═══════════════════════════════════════════════════════════════════════
//  Translation
// ═══════════════════════════════════════════════════════════════════════

/// The circumstances of the machine the action is written for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    /// Where the action folders lie (`~/.local/share/nemo/actions`: the
    /// catalog code has this path written into it, so the files stay there).
    pub actions_dir: String,
    /// The home folder.
    pub home: String,
    /// The terminal command for `Terminal=true` (`mate-terminal -x`).
    pub terminal: Vec<String>,
    /// Put zenity instead of xenity.
    pub zenity: Option<Zenity>,
}

/// A translated action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Translation {
    /// `(file name, text)`: the main file and, for `Selection=any`, the
    /// background menu companion.
    pub files: Vec<(String, String)>,
    /// An `exec` condition looks at the selection: its check is in the
    /// profile's `ShowIfTrue`, the selected paths are its positional
    /// parameters (until caja-actions#41 a path with a space fails the check).
    pub file_checks: bool,
    /// Programs from `Dependencies` (xenity already swapped when asked).
    pub programs: Vec<String>,
}

/// Nemo `Selection` → the menus to write.
fn menus(selection: &str) -> Result<(Vec<Menu>, Option<String>), Refusal> {
    let s = selection.trim().to_ascii_lowercase();
    Ok(match s.as_str() {
        "s" => (vec![Menu::Files { single: true }], Some("=1".into())),
        "m" => (vec![Menu::Files { single: false }], Some(">1".into())),
        "notnone" => (vec![Menu::Files { single: false }], Some(">0".into())),
        "none" => (vec![Menu::Folder], None),
        "any" => (
            vec![Menu::Files { single: false }, Menu::Folder],
            Some(">0".into()),
        ),
        n => match n.parse::<u32>() {
            Ok(1) => (vec![Menu::Files { single: true }], Some("=1".into())),
            Ok(k) if k > 1 => (vec![Menu::Files { single: false }], Some(format!("={k}"))),
            _ => {
                return Err(Refusal::Command {
                    what: format!("Selection={selection}"),
                })
            }
        },
    })
}

/// `Extensions` / `Mimetypes` → `(MimeTypes, Basenames)`.
fn file_filters(entries: &[Entry]) -> Result<(Vec<String>, Vec<String>), Refusal> {
    let mut mimes: Vec<String> = get(entries, "Mimetypes").map(list).unwrap_or_default();
    let mut names = Vec::new();
    for e in get(entries, "Extensions").map(list).unwrap_or_default() {
        match e.to_ascii_lowercase().as_str() {
            "any" => {}
            "dir" => mimes.push("inode/directory".into()),
            "nodirs" => mimes.push("all/allfiles".into()),
            "none" => {
                names.push("*".into());
                names.push("!*.*".into());
            }
            _ => names.push(format!("*.{}", e.trim_start_matches('.'))),
        }
    }
    Ok((mimes, names))
}

/// One `Conditions` item, sorted.
enum Cond {
    /// A check of the machine (no file tokens): goes to `ShowIfTrue`.
    Probe(String),
    /// A check that looks at the files: goes inside the command.
    Guard(Vec<Arg>),
    /// `Capabilities=` item.
    Capability(String),
    /// Only on the desktop.
    Desktop,
}

fn conditions(entries: &[Entry], shape: &Shape) -> Result<Vec<Cond>, Refusal> {
    let mut out = Vec::new();
    for c in get(entries, "Conditions").map(list).unwrap_or_default() {
        if let Some(cmd) = c.strip_prefix("exec") {
            let cmd = cmd.trim();
            let line = strip_custom(cmd, &shape.dir);
            let words = lex(&line)?;
            // `test [!] -x %F` — exactly what the caja `Capabilities` key checks.
            let texts: Vec<Option<&str>> = words.iter().map(lit_of).collect();
            let file_tok = |w: &Word| matches!(w.as_slice(), [Part::Tok('F' | 'f', _)]);
            match (texts.as_slice(), words.len()) {
                ([Some("test"), Some("!"), Some("-x"), None], 4) if file_tok(&words[3]) => {
                    out.push(Cond::Capability("!Executable".into()));
                    continue;
                }
                ([Some("test"), Some("-x"), None], 3) if file_tok(&words[2]) => {
                    out.push(Cond::Capability("Executable".into()));
                    continue;
                }
                _ => {}
            }
            if words.iter().any(has_tokens) {
                let argv = words
                    .iter()
                    .map(|w| word_to_arg(w, shape))
                    .collect::<Result<Vec<_>, _>>()?;
                out.push(Cond::Guard(argv));
            } else {
                let plain: Vec<String> = words
                    .iter()
                    .map(|w| sh_word(lit_of(w).unwrap_or("")))
                    .collect();
                out.push(Cond::Probe(plain.join(" ")));
            }
        } else if let Some(name) = c.strip_prefix("dbus") {
            let name = name.trim();
            out.push(Cond::Probe(format!(
                "dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
                 org.freedesktop.DBus.NameHasOwner string:{} | grep -q 'boolean true'",
                sh_word(name)
            )));
        } else if let Some(rest) = c.strip_prefix("gsettings") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            match parts.as_slice() {
                [schema, key] => out.push(Cond::Probe(format!(
                    "test \"$(gsettings get {} {})\" = true",
                    sh_word(schema),
                    sh_word(key)
                ))),
                _ => {
                    return Err(Refusal::Condition {
                        what: format!("gsettings{rest}"),
                    })
                }
            }
        } else if c == "desktop" {
            out.push(Cond::Desktop);
        } else if c == "sidebar-allow" {
            // Caja has no actions in the side panel; the normal menu stays.
        } else {
            return Err(Refusal::Condition { what: c });
        }
    }
    Ok(out)
}

/// `Dependencies` as shell checks: a program in `PATH`, an absolute path that
/// exists, `!x` — x must NOT be there.
fn dependency_checks(deps: &[String]) -> Vec<String> {
    deps.iter()
        .map(|d| {
            let (neg, name) = match d.strip_prefix('!') {
                Some(n) => ("! ", n),
                None => ("", d.as_str()),
            };
            if name.starts_with('/') {
                format!("{neg}test -e {}", sh_word(name))
            } else {
                format!("{neg}command -v {} >/dev/null 2>&1", sh_word(name))
            }
        })
        .collect()
}

/// Display tokens of a Nemo label → caja ones (labels are expanded by caja too).
fn label_text(raw: &str, menu: Menu) -> String {
    let mut out = String::new();
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match it.peek().copied() {
            Some(t) if NEMO_TOKENS.contains(t) || t == '%' => {
                it.next();
                let caja = match (t, menu) {
                    ('%', _) => "%%",
                    ('f' | 'N', _) => "%b",
                    ('F', Menu::Folder) | ('P', Menu::Folder) | ('e', Menu::Folder) => "%f",
                    ('F', _) => "%B",
                    ('U', _) => "%U",
                    ('P', _) => "%d",
                    ('e', _) => "%w",
                    _ => "",
                };
                out.push_str(caja);
            }
            _ => out.push_str("%%"),
        }
    }
    out
}

/// Keys of the label in file order with the caja names
/// (`Name` → `Name`, `Comment` → `Tooltip`).
fn labels(entries: &[Entry], menu: Menu) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in entries {
        let (base, lang) = match e.key.split_once('[') {
            Some((b, l)) => (b, Some(l)),
            None => (e.key.as_str(), None),
        };
        let caja = match base {
            "Name" => "Name",
            "Comment" => "Tooltip",
            _ => continue,
        };
        let key = match lang {
            Some(l) => format!("{caja}[{l}"),
            None => caja.to_string(),
        };
        out.push((key, label_text(&e.value, menu)));
    }
    out
}

fn icon(entries: &[Entry], dir: &str) -> Option<String> {
    let raw = get(entries, "Icon-Name").or_else(|| get(entries, "Stock-Id"))?;
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    Some(if raw.starts_with('<') && raw.ends_with('>') {
        strip_custom(raw, dir)
    } else {
        raw.to_string()
    })
}

/// The separator for list tokens after shell unquoting; `None` — blanks only
/// (then the files are separate arguments, as caja gives them).
fn joining_separator(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| raw.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(raw);
    (!inner.chars().all(|c| c == ' ' || c == '\t')).then(|| inner.to_string())
}

/// Translate one Nemo action. `key` — its spice key, `text` — the
/// `.nemo_action`, `scripts` — the code files in its folder `(path, text)`,
/// `enabled` — the `Enabled=` value to write.
pub fn translate(
    key: &str,
    text: &str,
    scripts: &[(String, String)],
    env: &Env,
    enabled: bool,
) -> Result<Translation, Refusal> {
    let mut entries = group_entries(text, NEMO_GROUP);
    if let Some(r) = foreign_refusal(&entries, scripts) {
        return Err(r);
    }
    if let Some(z) = env.zenity {
        for e in entries
            .iter_mut()
            .filter(|e| matches!(e.key.as_str(), "Exec" | "Conditions" | "Dependencies"))
        {
            if let Some(t) = with_zenity(&e.value, z) {
                e.value = t;
            }
        }
    }
    let exec = get(&entries, "Exec")
        .filter(|e| !e.trim().is_empty())
        .ok_or(Refusal::NoCommand)?
        .to_string();
    let quote = get(&entries, "Quote")
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if quote == "backtick" {
        return Err(Refusal::Command {
            what: "Quote=backtick".into(),
        });
    }
    let sep = joining_separator(get(&entries, "Separator"));
    let (menu_list, count) = menus(get(&entries, "Selection").unwrap_or("s"))?;
    let (mimes, names) = file_filters(&entries)?;
    let terminal = get(&entries, "Terminal").is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    let scheme = get(&entries, "UriScheme")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let deps = get(&entries, "Dependencies").map(list).unwrap_or_default();
    let dir = env.actions_dir.trim_end_matches('/').to_string();
    let icon = icon(&entries, &dir);
    let (main_name, folder_name) = file_names(key);

    let mut files = Vec::new();
    let mut file_checks = false;
    for menu in &menu_list {
        let menu = *menu;
        let shape = Shape {
            menu,
            sep: sep.clone(),
            dir: dir.clone(),
            home: env.home.clone(),
        };
        let argv = command_args(&exec, &shape)?;
        let conds = conditions(&entries, &shape)?;
        let desktop = conds.iter().any(|c| matches!(c, Cond::Desktop));
        if desktop && menu != Menu::Folder {
            // Nemo's desktop condition means the desktop background.
            continue;
        }
        let guards: Vec<&Vec<Arg>> = conds
            .iter()
            .filter_map(|c| match c {
                Cond::Guard(a) => Some(a),
                _ => None,
            })
            .collect();
        let mut probes: Vec<String> = conds
            .iter()
            .filter_map(|c| match c {
                Cond::Probe(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        probes.extend(dependency_checks(&deps));
        let caps: Vec<String> = conds
            .iter()
            .filter_map(|c| match c {
                Cond::Capability(c) => Some(c.clone()),
                _ => None,
            })
            .collect();

        let mut argv = argv;
        if terminal {
            let mut t: Vec<Arg> = env.terminal.iter().map(|w| lit(w)).collect();
            t.append(&mut argv);
            argv = t;
        }
        let exec_line = match direct_exec(&argv, menu) {
            Some(line) => line,
            None => wrapper_exec(&render_line(&argv)?, menu),
        };
        // The profile's `ShowIfTrue` is expanded by caja-actions like `Exec`:
        // the checks get the selection as `$@` (the folder in the background
        // menu), the same way the wrapper computes the Nemo values.
        let mut checks: Vec<String> = probes.clone();
        for g in &guards {
            checks.push(format!("{} >/dev/null 2>&1", render_line(g)?));
        }
        let show_if_true = if checks.is_empty() {
            None
        } else {
            let script = format!("{} && printf true", checks.join(" && "));
            Some(if guards.is_empty() {
                format!("sh -c {}", sh_word(&script).replace('%', "%%"))
            } else {
                file_checks = true;
                wrapper_exec(&script, menu)
            })
        };

        let mut out = String::new();
        out.push_str(&format!("[{CAJA_GROUP}]\nType=Action\n"));
        for (k, v) in labels(&entries, menu) {
            out.push_str(&format!("{k}={}\n", escape_value(&v)));
        }
        if let Some(i) = &icon {
            out.push_str(&format!("Icon={}\n", escape_value(i)));
        }
        out.push_str(&format!("Enabled={enabled}\n"));
        let folder = menu == Menu::Folder;
        out.push_str(&format!(
            "TargetContext={}\nTargetLocation={folder}\nTargetToolbar=false\n",
            !folder
        ));
        out.push_str(&format!("Profiles={PROFILE};\n{ORIGIN_KEY}={key}\n"));
        let companion = folder && menu_list.len() > 1;
        if companion {
            out.push_str(&format!("{COMPANION_KEY}=true\n"));
        }
        out.push_str(&format!("\n[X-Action-Profile {PROFILE}]\nName={PROFILE}\n"));
        out.push_str(&format!("Exec={}\n", escape_value(&exec_line)));
        if !folder {
            if let Some(c) = &count {
                out.push_str(&format!("SelectionCount={c}\n"));
            }
            if !mimes.is_empty() {
                out.push_str(&format!("MimeTypes={};\n", mimes.join(";")));
            }
            if !names.is_empty() {
                out.push_str(&format!(
                    "Basenames={};\nMatchcase=false\n",
                    names.join(";")
                ));
            }
            if !caps.is_empty() {
                out.push_str(&format!("Capabilities={};\n", caps.join(";")));
            }
        }
        if desktop {
            out.push_str("Schemes=x-caja-desktop;\n");
        } else if let Some(s) = scheme {
            out.push_str(&format!("Schemes={s};\n"));
        }
        if let Some(show) = &show_if_true {
            out.push_str(&format!("ShowIfTrue={}\n", escape_value(show)));
        }
        let name = if companion { &folder_name } else { &main_name };
        files.push((name.clone(), out));
    }
    if files.is_empty() {
        return Err(Refusal::Condition {
            what: "desktop with a file selection".into(),
        });
    }
    Ok(Translation {
        files,
        file_checks,
        programs: deps
            .into_iter()
            .filter(|d| !d.starts_with('!') && !d.starts_with('/'))
            .collect(),
    })
}

// ═══════════════════════════════════════════════════════════════════════
//  Reading and switching a written action
// ═══════════════════════════════════════════════════════════════════════

/// Whether a caja action file is enabled (`Enabled` missing means enabled,
/// as in caja-actions).
pub fn is_enabled(text: &str) -> bool {
    get(&group_entries(text, CAJA_GROUP), "Enabled")
        .is_none_or(|v| !v.trim().eq_ignore_ascii_case("false"))
}

/// Whether the file is the background companion of another action.
pub fn is_companion(text: &str) -> bool {
    get(&group_entries(text, CAJA_GROUP), COMPANION_KEY)
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
}

/// Whether the file is a caja action at all (`Type=Action`).
pub fn is_action(text: &str) -> bool {
    get(&group_entries(text, CAJA_GROUP), "Type").is_some_and(|v| v.trim() == "Action")
}

/// The spice key a written action came from.
pub fn origin(text: &str) -> Option<String> {
    get(&group_entries(text, CAJA_GROUP), ORIGIN_KEY).map(|v| v.trim().to_string())
}

/// The file text with `Enabled=` set; the other lines stay as they are.
pub fn with_enabled(text: &str, on: bool) -> String {
    let mut out = String::new();
    let mut inside = false;
    let mut done = false;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with('[') {
            if inside && !done {
                out.push_str(&format!("Enabled={on}\n"));
                done = true;
            }
            inside = t.trim_end() == format!("[{CAJA_GROUP}]");
        } else if inside
            && t.split_once('=')
                .is_some_and(|(k, _)| k.trim() == "Enabled")
        {
            if !done {
                out.push_str(&format!("Enabled={on}\n"));
                done = true;
            }
            continue;
        }
        out.push_str(line);
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("Enabled={on}\n"));
    }
    out
}

/// The commands of a written action as the menu item runs them (`Exec`,
/// `ShowIfTrue`) — for the question before enabling.
pub fn commands(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        for k in ["Exec=", "ShowIfTrue="] {
            if let Some(v) = t.strip_prefix(k) {
                let v = unescape_value(v);
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// The label of a written action for a tile: `Name[<lang>]`/`Name` and
/// `Tooltip`, mnemonics and tokens dropped.
pub fn label(text: &str, locale: &str) -> (String, String) {
    let entries = group_entries(text, CAJA_GROUP);
    let pick = |base: &str| {
        crate::installed_scan::locale_keys(base, locale)
            .iter()
            .find_map(|k| get(&entries, k).filter(|v| !v.is_empty()))
            .map(|v| crate::installed_scan::clean_menu_label(v))
            .unwrap_or_default()
    };
    (pick("Name"), pick("Tooltip"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            actions_dir: "/home/u/.local/share/nemo/actions".into(),
            home: "/home/u".into(),
            terminal: vec!["mate-terminal".into(), "-x".into()],
            zenity: None,
        }
    }

    fn exec_of(text: &str) -> String {
        commands(text)[0].clone()
    }

    fn one(nemo: &str) -> String {
        let t = translate("a@b", nemo, &[], &env(), false).expect("translated");
        assert_eq!(t.files.len(), 1);
        t.files[0].1.clone()
    }

    #[test]
    fn plain_file_list_keeps_caja_quoting() {
        let out = one(
            "[Nemo Action]\nName=X\nExec=<a@b/run.sh \"%F\">\nSelection=notnone\nExtensions=any;\n",
        );
        assert_eq!(
            exec_of(&out),
            "/home/u/.local/share/nemo/actions/a@b/run.sh %F"
        );
        assert!(out.contains("SelectionCount=>0\n"));
        assert!(!out.contains("MimeTypes"));
        assert!(out.contains("Enabled=false\n"));
        assert!(out.contains("TargetContext=true\nTargetLocation=false\n"));
    }

    #[test]
    fn token_letters_are_translated_not_copied() {
        // Nemo %f is a name (caja %b), %P the folder (caja %d).
        let out =
            one("[Nemo Action]\nName=X\nExec=<a@b/c.sh %P '%f'>\nSelection=s\nExtensions=any;\n");
        assert_eq!(
            exec_of(&out),
            "/home/u/.local/share/nemo/actions/a@b/c.sh %d %b"
        );
        assert!(out.contains("SelectionCount==1\n"));
    }

    #[test]
    fn mimetypes_key_is_spelled_the_caja_way() {
        let out = one("[Nemo Action]\nName=X\nExec=x %F\nSelection=notnone\nMimetypes=image/*;\n");
        assert!(out.contains("MimeTypes=image/*;\n"));
        assert!(!out.contains("Mimetypes="));
        let out = one("[Nemo Action]\nName=X\nExec=x %F\nSelection=notnone\nExtensions=pdf;JPG;\n");
        assert!(out.contains("Basenames=*.pdf;*.JPG;\nMatchcase=false\n"));
        let out = one("[Nemo Action]\nName=X\nExec=x %F\nSelection=notnone\nExtensions=nodirs\n");
        assert!(out.contains("MimeTypes=all/allfiles;\n"));
    }

    #[test]
    fn first_file_value_in_a_multi_file_command_gets_a_wrapper() {
        // caja would run the command once per file because %d comes first.
        let out = one("[Nemo Action]\nName=X\nExec=<a@b/m.py \"%P\" \"%F\">\nSelection=notnone\nExtensions=any;\n");
        assert_eq!(
            exec_of(&out),
            "sh -c '/home/u/.local/share/nemo/actions/a@b/m.py \"$(dirname -- \"$1\")\" \"$@\"' sh %F"
        );
    }

    #[test]
    fn newline_separator_joins_into_one_argument() {
        let out = one("[Nemo Action]\nName=X\nExec=<a@b/r.sh %F>\nSeparator=\"\\n\"\nSelection=notnone\nMimetypes=application/pdf;\n");
        let e = exec_of(&out);
        assert!(e.starts_with("sh -c "), "{e}");
        assert!(e.ends_with(" sh %F"), "{e}");
        assert!(
            e.contains("printf %%s"),
            "the percent sign is doubled for caja: {e}"
        );
    }

    #[test]
    fn simple_sh_c_code_is_unwrapped() {
        let out = one("[Nemo Action]\nName=X\nExec=/usr/bin/env bash -c '$HOME/.local/share/nemo/actions/a@b/c.sh %F %U'\nSelection=notnone\nExtensions=any\n");
        assert_eq!(
            exec_of(&out),
            "/home/u/.local/share/nemo/actions/a@b/c.sh %F %U"
        );
    }

    #[test]
    fn tokens_inside_sh_code_become_parameters() {
        let out = one("[Nemo Action]\nName=X\nExec=sh -c 'echo -n \"%f\" | xclip -selection clipboard'\nSelection=s\nExtensions=any;\n");
        assert_eq!(
            exec_of(&out),
            "sh -c 'echo -n \"$(basename -- \"$1\")\" | xclip -selection clipboard' sh %F"
        );
        let out = one("[Nemo Action]\nName=X\nExec=bash -c 'cd %P && msgconvert %F'\nQuote=double\nSelection=NotNone\nExtensions=msg;\n");
        assert_eq!(
            exec_of(&out),
            "bash -c 'cd \"$(dirname -- \"$1\")\" && msgconvert \"$@\"' sh %F"
        );
    }

    #[test]
    fn background_menu() {
        let out = one("[Nemo Action]\nName=X\nExec=code %P\nSelection=None\nExtensions=any;\n");
        assert_eq!(exec_of(&out), "code %f");
        assert!(out.contains("TargetContext=false\nTargetLocation=true\n"));
        assert!(!out.contains("SelectionCount"));
    }

    #[test]
    fn selection_any_writes_a_companion() {
        let t = translate(
            "v@x",
            "[Nemo Action]\nName=X\nExec=codium %P\nSelection=Any\nExtensions=dir;\n",
            &[],
            &env(),
            true,
        )
        .unwrap();
        assert_eq!(t.files.len(), 2);
        assert_eq!(t.files[0].0, "rexon-v@x.desktop");
        assert_eq!(
            exec_of(&t.files[0].1),
            "sh -c 'codium \"$(dirname -- \"$1\")\"' sh %F"
        );
        assert!(t.files[0].1.contains("MimeTypes=inode/directory;\n"));
        assert_eq!(t.files[1].0, "rexon-v@x-folder.desktop");
        assert_eq!(exec_of(&t.files[1].1), "codium %f");
        assert!(is_companion(&t.files[1].1) && !is_companion(&t.files[0].1));
        assert_eq!(key_of_file(&t.files[1].0), Some("v@x"));
    }

    #[test]
    fn exec_conditions() {
        let out = one("[Nemo Action]\nName=X\nExec=chmod +x %F\nConditions=exec test ! -x %F\nSelection=s\nExtensions=any;\n");
        assert!(out.contains("Capabilities=!Executable;\n"));
        assert_eq!(exec_of(&out), "chmod +x %F");
        // A file check goes to the profile's ShowIfTrue with the selection as
        // positional parameters; the command stays as it is.
        let t = translate(
            "a@b",
            "[Nemo Action]\nName=X\nExec=<a@b/run.sh \"%F\">\nConditions=exec <a@b/check.sh \"%F\">;\nSelection=notnone\nExtensions=any;\n",
            &[],
            &env(),
            false,
        )
        .unwrap();
        assert!(t.file_checks);
        let text = &t.files[0].1;
        assert_eq!(
            exec_of(text),
            "/home/u/.local/share/nemo/actions/a@b/run.sh %F"
        );
        let show = text
            .lines()
            .find_map(|l| l.strip_prefix("ShowIfTrue="))
            .unwrap();
        assert_eq!(
            show,
            "sh -c '/home/u/.local/share/nemo/actions/a@b/check.sh \"$@\" >/dev/null 2>&1 && printf true' sh %F"
        );
        // It is in the profile group, where caja-actions expands it.
        assert!(text.find("ShowIfTrue=").unwrap() > text.find("[X-Action-Profile").unwrap());
        // In the background menu the folder is the selection: Nemo %P is caja %f.
        let bg = one("[Nemo Action]\nName=X\nExec=zed %P\nConditions=exec <a@b/examine.sh \"%P\">;\nSelection=None\nExtensions=any;\n");
        assert_eq!(exec_of(&bg), "zed %f");
        assert!(bg.contains("ShowIfTrue=sh -c '/home/u/.local/share/nemo/actions/a@b/examine.sh \"$1\" >/dev/null 2>&1 && printf true' sh %f\n"), "{bg}");
    }

    #[test]
    fn show_if_true_prints_true_without_newline() {
        let out = one("[Nemo Action]\nName=X\nExec=x %F\nSelection=s\nExtensions=any;\nDependencies=gs;!foo;/usr/lib/x;\n");
        let line = out.lines().find(|l| l.starts_with("ShowIfTrue=")).unwrap();
        assert_eq!(
            line,
            "ShowIfTrue=sh -c 'command -v gs >/dev/null 2>&1 && ! command -v foo >/dev/null 2>&1 && test -e /usr/lib/x && printf true'"
        );
    }

    #[test]
    fn terminal_is_put_into_the_command() {
        let out = one("[Nemo Action]\nName=X\nExec=<a@b/c.sh %F>\nTerminal=true\nSelection=notnone\nExtensions=c;\n");
        assert_eq!(
            exec_of(&out),
            "mate-terminal -x /home/u/.local/share/nemo/actions/a@b/c.sh %F"
        );
        assert!(!out.contains("ExecutionMode"));
    }

    #[test]
    fn desktop_condition_and_schemes() {
        let out = one("[Nemo Action]\nName=X\nExec=xkill\nSelection=none\nExtensions=any;\nConditions=desktop;\n");
        assert!(out.contains("Schemes=x-caja-desktop;\n"));
        let out =
            one("[Nemo Action]\nName=X\nExec=x %F\nSelection=s\nExtensions=dir;\nUriScheme=sftp\n");
        assert!(out.contains("Schemes=sftp;\n"));
    }

    #[test]
    fn refusals() {
        let r = |t: &str| translate("a@b", t, &[], &env(), false).unwrap_err();
        assert!(matches!(
            r("[Nemo Action]\nName=X\nExec=cinnamon -r\nSelection=none\nExtensions=any;\nConditions=dbus org.Cinnamon;\n"),
            Refusal::Cinnamon { .. }
        ));
        assert!(matches!(
            r("[Nemo Action]\nName=X\nExec=nemo %F -t\nSelection=s\nExtensions=any;\n"),
            Refusal::Nemo { .. }
        ));
        assert!(matches!(
            r("[Nemo Action]\nName=X\nExec=x %D\nSelection=s\nExtensions=any;\n"),
            Refusal::Token { token: 'D' }
        ));
        assert!(matches!(
            r("[Nemo Action]\nName=X\nExec=x %F\nSelection=s\nExtensions=any;\nConditions=removable;\n"),
            Refusal::Condition { .. }
        ));
        assert_eq!(
            r("[Nemo Action]\nName=X\nSelection=s\n"),
            Refusal::NoCommand
        );
        // A comment that mentions nemo is not a call.
        let scripts = vec![(
            "a.py".to_string(),
            "# For some reason nemo sends\nx = 1\n".to_string(),
        )];
        assert!(foreign_refusal(&[], &scripts).is_none());
        let scripts = vec![(
            "a.sh".to_string(),
            "nemo \"$t\" -t --existing-window\n".to_string(),
        )];
        assert!(matches!(
            foreign_refusal(&[], &scripts),
            Some(Refusal::Nemo { .. })
        ));
    }

    #[test]
    fn percent_signs_and_labels() {
        let out = one("[Nemo Action]\nName=Make %N executable\nName[de]=%N ausführbar\nComment=100% sure\nExec=printf %s %F\nSelection=s\nExtensions=any;\n");
        assert!(out.contains("Name=Make %b executable\n"));
        assert!(out.contains("Name[de]=%b ausführbar\n"));
        assert!(out.contains("Tooltip=100%% sure\n"));
        assert_eq!(exec_of(&out), "printf %%s %F");
    }

    #[test]
    fn xenity_becomes_zenity() {
        assert_eq!(
            with_zenity("xenity --info --icon-name=x", Zenity::V4).unwrap(),
            "zenity --info --icon=x"
        );
        assert_eq!(
            with_zenity("xenity --icon-name=x", Zenity::V3).unwrap(),
            "zenity --icon-name=x"
        );
        assert_eq!(with_zenity("not-xenity-here", Zenity::V4), None);
        assert_eq!(Zenity::from_version("4.2.2\n"), Some(Zenity::V4));
        assert_eq!(Zenity::from_version("3.44.6"), Some(Zenity::V3));
        let mut e = env();
        e.zenity = Some(Zenity::V4);
        let t = translate("a@b", "[Nemo Action]\nName=X\nExec=xenity --info\nSelection=s\nExtensions=any;\nDependencies=xenity;\n", &[], &e, false).unwrap();
        assert_eq!(t.programs, ["zenity"]);
        assert_eq!(exec_of(&t.files[0].1), "zenity --info");
    }

    #[test]
    fn enabled_switch_and_reading() {
        let out = one("[Nemo Action]\nName=X\nExec=x %F\nSelection=s\nExtensions=any;\n");
        assert!(!is_enabled(&out));
        let on = with_enabled(&out, true);
        assert!(is_enabled(&on));
        assert_eq!(on.matches("Enabled=").count(), 1);
        assert_eq!(with_enabled(&on, false), out);
        assert!(is_action(&out));
        assert_eq!(origin(&out).as_deref(), Some("a@b"));
        assert_eq!(label(&out, "de_DE.UTF-8").0, "X");
    }
}
