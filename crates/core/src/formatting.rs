//! How a message's text looks: `*bold*`, `_italic_`, `~struck out~`,
//! `` `code` ``, blocks of code between ` ``` ` marks, `>` quotes, and lists,
//! as in WhatsApp and Slack.
//!
//! A text is sent as it was typed, marks and all, and each device works out
//! how it looks each time it's shown. So an older app shows the marks, and
//! what was written before this looks right too.
//!
//! Marks that could be something else stay as they are: "2*3*4",
//! "snake_case", "¯\_(ツ)_/¯", "^_^", "*.txt", and any in a link or someone's
//! name.

use std::ops::Range;

use crate::mentions::{unspaced, TextRun};

/// A text with more parts or pieces than this is shown as it was typed.
/// Nobody writes that many, and an app has to lay each of them out.
const MAX_BLOCKS: usize = 300;
const MAX_PIECES: usize = 2000;
/// Most marks waiting for their other half.
const MAX_OPEN: usize = 16;
/// The furthest a list goes in.
const MAX_INDENT: usize = 3;

/// What a part of a message's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlockKind {
    #[default]
    Text,
    /// Someone's words: "> …".
    Quote,
    /// An item of a list: "- …" or "2. …".
    Item,
    /// Lines of code, in letters of one width.
    Code,
}

/// A part of a message's text. The apps draw them one below the other.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextBlock {
    pub kind: BlockKind,
    /// What stands before an item: "•" or "2.". Otherwise empty.
    pub marker: String,
    /// How far in an item is: 0, and more for a list in a list.
    pub indent: u8,
    /// An empty line came before it.
    pub gap: bool,
    pub runs: Vec<TextRun>,
}

/// How a piece looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

/// A piece of the text, by its place in it.
#[derive(Debug)]
struct Piece {
    at: Range<usize>,
    style: Style,
}

#[derive(Debug, Default)]
struct Block<'a> {
    kind: BlockKind,
    /// As it was typed: "-", "*" or "2.".
    marker: &'a str,
    indent: u8,
    gap: bool,
    pieces: Vec<Piece>,
}

/// A message's text in parts, for drawing. `special` is what means something
/// in it (mentions, links, our keywords), in order, each with a run that
/// lacks only its text. Empty when there's nothing to draw but the text.
pub(crate) fn blocks(text: &str, special: &[(Range<usize>, TextRun)]) -> Vec<TextBlock> {
    let whole: Vec<Range<usize>> = special
        .iter()
        .filter(|(_, run)| run.mention.is_some() || run.link.is_some())
        .map(|(at, _)| at.clone())
        .collect();
    let mut parts = parse(text, &whole);
    if parts.len() > MAX_BLOCKS || parts.iter().map(|b| b.pieces.len()).sum::<usize>() > MAX_PIECES {
        let all = Piece { at: 0..text.len(), style: Style::default() };
        parts = vec![Block { pieces: vec![all], ..Block::default() }];
    }
    let out: Vec<TextBlock> = parts
        .into_iter()
        .map(|block| {
            let marker = if matches!(block.marker, "-" | "*") { "•" } else { block.marker };
            TextBlock {
                kind: block.kind,
                marker: marker.into(),
                indent: block.indent,
                gap: block.gap,
                runs: drawn(text, &block.pieces, special),
            }
        })
        .collect();
    let plain = TextRun::default();
    match &out[..] {
        [only] if only.kind == BlockKind::Text && only.runs.iter().all(|r| looks_like(r, &plain)) => Vec::new(),
        _ => out,
    }
}

/// Whether two runs differ in nothing but their text.
fn looks_like(a: &TextRun, b: &TextRun) -> bool {
    (a.bold, a.italic, a.strike, a.code, a.for_us) == (b.bold, b.italic, b.strike, b.code, b.for_us)
        && a.mention == b.mention
        && a.link == b.link
}

/// The runs of a part: its pieces, cut where something special starts or
/// ends.
fn drawn(text: &str, pieces: &[Piece], special: &[(Range<usize>, TextRun)]) -> Vec<TextRun> {
    let mut runs: Vec<TextRun> = Vec::new();
    let mut add = |at: Range<usize>, run: &TextRun, Style { bold, italic, strike, code }: Style| {
        let Some(text) = text.get(at).filter(|t| !t.is_empty()) else { return };
        let run = TextRun { text: text.into(), bold, italic, strike, code, ..run.clone() };
        match runs.last_mut() {
            Some(last) if run.mention.is_none() && run.link.is_none() && looks_like(last, &run) => {
                last.text.push_str(text)
            }
            _ => runs.push(run),
        }
    };
    let plain = TextRun::default();
    for piece in pieces {
        let mut at = piece.at.start;
        let first = special.partition_point(|(place, _)| place.end <= at);
        for (place, run) in special[first..].iter().take_while(|(place, _)| place.start < piece.at.end) {
            let (start, end) = (place.start.max(at), place.end.min(piece.at.end));
            add(at..start, &plain, piece.style);
            add(start..end, run, piece.style);
            at = end;
        }
        add(at..piece.at.end, &plain, piece.style);
    }
    runs
}

/// The text without its marks, where it's shown in short: a chat in the
/// list, a notification, the message a reply answers.
pub(crate) fn plain(text: &str) -> String {
    if !text.contains(['*', '_', '~', '`', '>']) {
        return text.to_string();
    }
    let links: Vec<Range<usize>> = crate::links::find(text).into_iter().map(|l| l.start..l.end).collect();
    let mut out = String::with_capacity(text.len());
    for block in parse(text, &links) {
        if !out.is_empty() {
            out.push_str(if block.gap { "\n\n" } else { "\n" });
        }
        if block.kind == BlockKind::Item {
            out.push_str(block.marker);
            out.push(' ');
        }
        block.pieces.into_iter().for_each(|p| out.push_str(&text[p.at]));
    }
    out
}

/// Where a text is code. A name in it is part of the code, not a mention.
pub(crate) fn code(text: &str) -> Vec<Range<usize>> {
    if !text.contains('`') {
        return Vec::new();
    }
    parse(text, &[]).into_iter().flat_map(|b| b.pieces).filter(|p| p.style.code).map(|p| p.at).collect()
}

// ---- parts ----

/// What a line starts with.
enum Line<'a> {
    Empty,
    /// Where what's quoted starts.
    Quote(usize),
    /// An item of a list: its mark, how far in it is, and where what it says
    /// starts.
    Item(&'a str, u8, usize),
    Plain,
}

fn line_starts_with(line: &str, in_quote: bool) -> Line<'_> {
    if line.trim().is_empty() {
        return Line::Empty;
    }
    if let Some(rest) = line.strip_prefix('>') {
        // ">_<" isn't a quote. Once in one, less will do.
        if in_quote || (rest.starts_with(' ') && !rest.trim().is_empty()) {
            return Line::Quote(line.len() - rest.trim_start().len());
        }
    }
    let from_mark = line.trim_start_matches([' ', '\t']);
    let before = line.len() - from_mark.len();
    let indent = line[..before].chars().map(|c| if c == '\t' { 2 } else { 1 }).sum::<usize>() / 2;
    let digits = from_mark.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if let Some(bullet) = from_mark.chars().next().filter(|c| matches!(c, '-' | '*' | '•')) {
        bullet.len_utf8()
    } else if (1..=3).contains(&digits) && from_mark[digits..].starts_with('.') {
        digits + 1
    } else {
        return Line::Plain;
    };
    let (marker, after) = from_mark.split_at(marker);
    let says = after.trim_start();
    if says.is_empty() || !after.starts_with(' ') {
        return Line::Plain;
    }
    Line::Item(marker, indent.min(MAX_INDENT) as u8, line.len() - says.len())
}

/// Takes a text apart. Marks in the places of `whole` (in order) are part of
/// what's there.
fn parse<'a>(text: &'a str, whole: &[Range<usize>]) -> Vec<Block<'a>> {
    let mut blocks: Vec<Block<'a>> = Vec::new();
    let mut gap = false;
    // Where the line before ended, if the next can go on in its part.
    let mut goes_on: Option<usize> = None;
    let mut at = 0;
    while at < text.len() {
        if let Some((code, next)) = code_block(text, at) {
            let style = Style { code: true, ..Style::default() };
            blocks.push(Block {
                kind: BlockKind::Code,
                gap,
                pieces: vec![Piece { at: code, style }],
                ..Block::default()
            });
            (at, gap, goes_on) = (next, false, None);
            continue;
        }
        let end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        let last = blocks.last().filter(|_| goes_on.is_some()).map(|b| b.kind);
        let line = line_starts_with(&text[at..end], last == Some(BlockKind::Quote) && !gap);
        let (kind, marker, indent, starts) = match line {
            Line::Empty => {
                gap = true;
                at = end + 1;
                continue;
            }
            Line::Quote(starts) => (BlockKind::Quote, "", 0, starts),
            Line::Item(marker, indent, starts) => (BlockKind::Item, marker, indent, starts),
            Line::Plain => (BlockKind::Text, "", 0, 0),
        };
        // Lines of text stay together, with the empty ones between them.
        // Lines of a quote do too, and an empty one ends it.
        let same = last == Some(kind) && (kind == BlockKind::Text || (kind == BlockKind::Quote && !gap));
        match (blocks.last_mut(), goes_on) {
            (Some(block), Some(ended)) if same => {
                // Of a quote only the line break, not the mark after it.
                let between = if kind == BlockKind::Quote { ended..ended + 1 } else { ended..at };
                block.pieces.push(Piece { at: between, style: Style::default() });
            }
            _ => blocks.push(Block { kind, marker, indent, gap, ..Block::default() }),
        }
        if let Some(block) = blocks.last_mut() {
            pieces(text, at + starts..end, whole, &mut block.pieces);
        }
        gap = false;
        goes_on = Some(end);
        at = end + 1;
    }
    // Above the first there's nothing to stand clear of. A quote may end in
    // lines with only its mark.
    if let Some(first) = blocks.first_mut() {
        first.gap = false;
    }
    for block in blocks.iter_mut().filter(|b| b.kind == BlockKind::Quote) {
        while block.pieces.last().is_some_and(|p| &text[p.at.clone()] == "\n") {
            block.pieces.pop();
        }
    }
    blocks
}

/// The code between ` ``` ` marks, if a line starts with them at `at`, and
/// where the text goes on.
fn code_block(text: &str, at: usize) -> Option<(Range<usize>, usize)> {
    let inside = text[at..].strip_prefix("```")?;
    let inside = &inside[..inside.find("```")?];
    let (start, end) = (at + 3, at + 3 + inside.len());
    let mut code = start..end;
    if let Some((first, _)) = inside.split_once('\n') {
        // "```rust": what it's written in.
        if first.trim().chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '#' | '.' | '_')) {
            code.start += first.len() + 1;
        }
    }
    let shown = text[code.clone()].trim_end();
    code.end = code.start + shown.len();
    let next = end + 3;
    let after = text[next..].trim_start_matches(' ');
    let next = text.len() - after.strip_prefix('\n').unwrap_or(after).len();
    (!shown.is_empty()).then_some((code, next))
}

// ---- pieces ----

/// A mark: what it is, and its place.
type Mark = (char, Range<usize>);

/// Takes a line apart where its marks say.
fn pieces(text: &str, line: Range<usize>, whole: &[Range<usize>], out: &mut Vec<Piece>) {
    // Marks that count, with whether they start or end something.
    let mut marks: Vec<(Mark, bool)> = Vec::new();
    let mut open: Vec<Mark> = Vec::new();
    let mut whole = whole[whole.partition_point(|w| w.end <= line.start)..].iter().peekable();
    let mut at = line.start;
    while at < line.end {
        while whole.next_if(|w| w.end <= at).is_some() {}
        if let Some(w) = whole.peek().filter(|w| w.start <= at) {
            at = w.end;
            continue;
        }
        let rest = &text[at..line.end];
        let Some(c) = rest.chars().next() else { break };
        if !matches!(c, '*' | '_' | '~' | '`') {
            at += c.len_utf8();
            continue;
        }
        let length = rest.bytes().take_while(|b| *b == c as u8).count();
        let mark = at..at + length;
        at = mark.end;
        if c == '`' {
            // Nothing in code is a mark, up to as many of these again.
            if let Some(end) = same_again(text, mark.end..line.end, length) {
                at = end.end;
                marks.extend([((c, mark), true), ((c, end), false)]);
            }
            continue;
        }
        // Two are taken for one, as Markdown has it, but not for "__init__".
        if length > 2 || (c == '_' && length > 1) {
            continue;
        }
        let before = text[line.start..mark.start].chars().next_back();
        let after = text[mark.end..line.end].chars().next();
        // "*_*" and the like are faces.
        if before == Some('\\') || (before == after && before.is_some_and(|b| !b.is_alphanumeric())) {
            continue;
        }
        if can_end(before, after) {
            let started = open.iter().rposition(|(m, o)| *m == c && o.len() == length);
            if let Some(i) = started.filter(|&i| says_something(&text[open[i].1.end..mark.start])) {
                let start = open[i].clone();
                // Those that started since then didn't end in time.
                open.truncate(i);
                marks.extend([(start, true), ((c, mark), false)]);
                continue;
            }
        }
        if can_start(before, after) {
            if open.len() == MAX_OPEN {
                open.remove(0);
            }
            open.push((c, mark));
        }
    }
    marks.sort_by_key(|((_, at), _)| at.start);

    // How many of each we're in.
    let mut within = [0u32; 4];
    let mut from = line.start;
    let mut add = |at: Range<usize>, within: &[u32; 4]| {
        if !at.is_empty() {
            let [bold, italic, strike, code] = within.map(|n| n > 0);
            out.push(Piece { at, style: Style { bold, italic, strike, code } });
        }
    };
    for ((c, at), starts) in marks {
        add(from..at.start, &within);
        let n = &mut within[match c {
            '*' => 0,
            '_' => 1,
            '~' => 2,
            _ => 3,
        }];
        *n = if starts { *n + 1 } else { n.saturating_sub(1) };
        from = at.end;
    }
    add(from..line.end, &within);
}

/// Whether something can start with a mark between these two: at a space, a
/// bracket or a quotation mark, an emoji, or in a script without spaces. Not
/// in a word, and not in "/*", "^_" or "*.txt".
fn can_start(before: Option<char>, after: Option<char>) -> bool {
    let free = match before {
        None => true,
        Some(c) if c.is_ascii() => {
            c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\'' | '*' | '_' | '~' | '|')
        }
        Some(c) => !c.is_alphanumeric() || unspaced(c),
    };
    free && after
        .is_some_and(|c| !c.is_whitespace() && !matches!(c, ')' | ']' | '}' | '.' | ',' | ';' | ':' | '!' | '?'))
}

/// Whether something can end with a mark between these two.
fn can_end(before: Option<char>, after: Option<char>) -> bool {
    let free = match after {
        None => true,
        Some(c) if c.is_ascii() => !c.is_ascii_alphanumeric() && !matches!(c, '(' | '[' | '{' | '<' | '=' | '^' | '\\'),
        Some(c) => !c.is_alphanumeric() || unspaced(c),
    };
    free && before.is_some_and(|c| !c.is_whitespace() && !matches!(c, '(' | '[' | '{'))
}

/// The next backticks in `within` that are as many as `length`, with
/// something before them.
fn same_again(text: &str, within: Range<usize>, length: usize) -> Option<Range<usize>> {
    let mut at = within.start;
    while let Some(next) = text[at..within.end].find('`') {
        let start = at + next;
        let count = text[start..within.end].bytes().take_while(|b| *b == b'`').count();
        if count == length {
            return (!text[within.start..start].trim().is_empty()).then_some(start..start + count);
        }
        at = start + count;
    }
    None
}

/// Whether there's more to this than punctuation.
fn says_something(text: &str) -> bool {
    text.chars().any(|c| c.is_alphanumeric() || !c.is_ascii())
}

// ---- while typing ----

/// What the buttons over a text field put around what's selected in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMark {
    Bold,
    Italic,
    Strike,
    Code,
}

/// A change to a text being written: `text` takes the place of what's from
/// `start` to `end`, and then what's from `select_start` to `select_end` is
/// selected. In UTF-16 units, which is what text fields count in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextChange {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub select_start: u32,
    pub select_end: u32,
}

/// Makes what's selected in a text bold (or italic, …), or takes that back if
/// it is already. Around whole words, where marks count, and each line on its
/// own, behind its "- " or "> ". Lines of code become a block. `None`:
/// nothing is selected.
pub fn mark_selection(text: &str, start: u32, end: u32, mark: TextMark) -> Option<TextChange> {
    let (start, end) = (byte_at(text, start), byte_at(text, end));
    let (start, end) = whole_words(text, trimmed(text, start..end)?);
    if mark == TextMark::Code && text[start..end].contains('\n') {
        return Some(code_lines(text, start, end));
    }
    let mark = match mark {
        TextMark::Bold => "*",
        TextMark::Italic => "_",
        TextMark::Strike => "~",
        TextMark::Code if text[start..end].trim_matches('`').contains('`') => "``",
        TextMark::Code => "`",
    };
    let mut lines: Vec<Range<usize>> = Vec::new();
    let mut at = start;
    for line in text[start..end].split('\n') {
        // From behind what makes it an item or a quote, if that's selected.
        let starts = text[..at].is_empty() || text[..at].ends_with('\n');
        let behind = match line_starts_with(line, false) {
            Line::Quote(behind) | Line::Item(_, _, behind) if starts => behind,
            _ => 0,
        };
        lines.extend(trimmed(text, at + behind..at + line.len()));
        at += line.len() + 1;
    }
    // Where each line's words are, and how long the marks around them are:
    // the selection can be inside the marks, or have them in it.
    let marked: Vec<(Range<usize>, usize)> = lines
        .iter()
        .map(|line| {
            let words = &text[line.clone()];
            for marks in [mark.repeat(2), mark.to_string()] {
                let n = marks.len();
                if text[..line.start].ends_with(&marks) && text[line.end..].starts_with(&marks) {
                    return (line.clone(), n);
                }
                if words.len() > 2 * n && words.starts_with(&marks) && words.ends_with(&marks) {
                    return (line.start + n..line.end - n, n);
                }
            }
            (line.clone(), 0)
        })
        .collect();
    let take_back = marked.iter().all(|(_, n)| *n > 0);
    let (first, last) = (marked.first()?, marked.last()?);
    let (from, to) = (first.0.start - first.1, last.0.end + last.1);
    let mut out = String::new();
    let mut at = from;
    let mut inside = 0..0;
    for (words, n) in &marked {
        out.push_str(&text[at..words.start - n]);
        let mark = if take_back { "" } else { mark };
        out.push_str(mark);
        inside = out.len()..out.len() + words.len();
        out.push_str(&text[words.clone()]);
        out.push_str(mark);
        at = words.end + n;
    }
    // Of one line only the words stay selected, for another mark. Of more,
    // all of them.
    let select = if marked.len() == 1 { inside } else { 0..out.len() };
    Some(change(text, from..to, out, select))
}

/// Lines of code between ` ``` ` marks, or no longer.
fn code_lines(text: &str, start: usize, end: usize) -> TextChange {
    let start = text[..start].rfind('\n').map_or(0, |n| n + 1);
    let end = text[end..].find('\n').map_or(text.len(), |n| end + n);
    let code = &text[start..end];
    let (open, close) = ("```\n", "\n```");
    if text[..start].ends_with(open) && text[end..].starts_with(close) {
        let all = 0..code.len();
        return change(text, start - open.len()..end + close.len(), code.to_string(), all);
    }
    let inside = open.len()..open.len() + code.len();
    change(text, start..end, format!("{open}{code}{close}"), inside)
}

fn change(text: &str, place: Range<usize>, new: String, select: Range<usize>) -> TextChange {
    let units = |t: &str| t.encode_utf16().count() as u32;
    let start = units(&text[..place.start]);
    TextChange {
        start,
        end: start + units(&text[place]),
        select_start: start + units(&new[..select.start]),
        select_end: start + units(&new[..select.end]),
        text: new,
    }
}

/// A place given in UTF-16 units, in bytes.
fn byte_at(text: &str, units: u32) -> usize {
    let mut before = 0;
    let found = text.char_indices().find(|(_, c)| {
        let here = before >= units;
        before += c.len_utf16() as u32;
        here
    });
    found.map_or(text.len(), |(at, _)| at)
}

/// Without the spaces at its ends. `None`: there's nothing else.
fn trimmed(text: &str, at: Range<usize>) -> Option<Range<usize>> {
    let selected = text.get(at.clone())?;
    let start = at.start + selected.len() - selected.trim_start().len();
    let length = selected.trim().len();
    (length > 0).then_some(start..start + length)
}

/// Goes on to the ends of words that are only partly in it.
fn whole_words(text: &str, at: Range<usize>) -> (usize, usize) {
    let in_word = |c: char| c.is_alphanumeric() && !unspaced(c);
    let (mut start, mut end) = (at.start, at.end);
    if text[start..].starts_with(in_word) {
        start = text[..start].trim_end_matches(in_word).len();
    }
    if text[..end].ends_with(in_word) {
        end = text.len() - text[end..].trim_start_matches(in_word).len();
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a text is drawn, written out: `<b>`, `<i>`, `<s>` and `<c>` around
    /// what's styled, `<l>` around links and `<m>` around mentions, each part
    /// on a line of its own with what stands before it.
    fn seen(text: &str) -> String {
        let mut special: Vec<(Range<usize>, TextRun)> = crate::links::find(text)
            .into_iter()
            .map(|l| (l.start..l.end, TextRun { link: Some(l.address), ..Default::default() }))
            .collect();
        special.extend(text.match_indices("@maya_k").map(|(at, name)| {
            (at..at + name.len(), TextRun { mention: Some(name[1..].into()), ..Default::default() })
        }));
        special.sort_by_key(|(at, _)| at.start);
        let blocks = blocks(text, &special);
        if blocks.is_empty() {
            return text.to_string();
        }
        let mut out: Vec<String> = Vec::new();
        for block in blocks {
            let before = match block.kind {
                BlockKind::Text => String::new(),
                BlockKind::Quote => "| ".into(),
                BlockKind::Item => format!("{}{} ", "  ".repeat(block.indent.into()), block.marker),
                BlockKind::Code => "# ".into(),
            };
            let mut line = if block.gap { "\n".to_string() + &before } else { before };
            for run in &block.runs {
                let on = [
                    (run.bold, 'b'),
                    (run.italic, 'i'),
                    (run.strike, 's'),
                    (run.code, 'c'),
                    (run.link.is_some(), 'l'),
                    (run.mention.is_some(), 'm'),
                ];
                let on: Vec<char> = on.into_iter().filter(|(on, _)| *on).map(|(_, name)| name).collect();
                on.iter().for_each(|name| line.push_str(&format!("<{name}>")));
                line.push_str(&run.text);
                on.iter().rev().for_each(|name| line.push_str(&format!("</{name}>")));
            }
            out.push(line);
        }
        out.join("\n")
    }

    #[test]
    fn marks_style_what_is_between_them() {
        for (text, expected) in [
            ("that's *very* good", "that's <b>very</b> good"),
            ("_maybe_ ~not~ `x = 1`", "<i>maybe</i> <s>not</s> <c>x = 1</c>"),
            ("*all of it*", "<b>all of it</b>"),
            // One in another, in either order.
            ("*a _b_ c*", "<b>a </b><b><i>b</i></b><b> c</b>"),
            ("*_~all three~_*", "<b><i><s>all three</s></i></b>"),
            // Two for one, as in Markdown.
            ("**bold** and ~~gone~~", "<b>bold</b> and <s>gone</s>"),
            ("**bold with *more* in it**", "<b>bold with more in it</b>"),
            ("send */start*", "send <b>/start</b>"),
            // Punctuation around them.
            ("(*yes*), \"_no_\"! *John*'s, *a*-*b*", "(<b>yes</b>), \"<i>no</i>\"! <b>John</b>'s, <b>a</b>-*b*"),
            ("🎉*Party*🎉", "🎉<b>Party</b>🎉"),
            // Scripts written without spaces.
            ("これは*とても*いい", "これは<b>とても</b>いい"),
            ("यह *बहुत* अच्छा है", "यह <b>बहुत</b> अच्छा है"),
        ] {
            assert_eq!(seen(text), expected, "{text}");
        }
    }

    #[test]
    fn marks_that_mean_something_else_stay() {
        for text in [
            "2*3*4 = 24, 5 * 3 * 2, 3*4*",
            "snake_case_name and __init__ and _private",
            "*not closed, * nor this *",
            "* ",
            "a*b*c ** *** ****",
            "~5 minutes, ~10 people, ~/dev and ~/x",
            "def f(*args, **kwargs): return g(*args, **kwargs)",
            "x = 1; /* a comment */",
            "/*this*/ or that",
            "rm *.txt *.md **/*.rs",
            "\\*as it is\\*",
            // Faces.
            "¯\\_(ツ)_/¯ again ¯\\_(ツ)_/¯",
            "^_^ hello ^_^",
            "*_* hello *_*",
            "(*_*) hello (*_*)",
            "-_- hello -_-",
            ">_< hello >_<",
            "T_T no T_T, o_O, ._. , ;_; and ~_~ then ~_~",
            // Nothing between them.
            "`` and ` ` and **",
        ] {
            assert_eq!(seen(text), text);
        }
        // Those that cross: the one that ends first counts.
        assert_eq!(seen("*a _b* c_"), "<b>a _b</b> c_");
        // On another line it's another one.
        assert_eq!(seen("*a\nb*"), "*a\nb*");
    }

    #[test]
    fn code_is_left_as_it_is() {
        assert_eq!(seen("use `a*b*c` and `_x_`"), "use <c>a*b*c</c> and <c>_x_</c>");
        assert_eq!(seen("`` a ` in it ``"), "<c> a ` in it </c>");
        assert_eq!(seen("*bold `co*de` on*"), "<b>bold </b><b><c>co*de</c></b><b> on</b>");
        assert_eq!(seen("one ` alone"), "one ` alone");
        assert_eq!(seen("```\nlet a = *b;\n\n  *c = 1;\n```"), "# <c>let a = *b;\n\n  *c = 1;</c>");
        assert_eq!(seen("Try:\n```rust\nfn x() {}\n```\nthen *run*"), "Try:\n# <c>fn x() {}</c>\nthen <b>run</b>");
        // What it's written in is one word.
        assert_eq!(seen("```two words\nmore```"), "# <c>two words\nmore</c>");
        assert_eq!(seen("```short``` and on"), "# <c>short</c>\nand on");
        assert_eq!(seen("see ```this``` here"), "see <c>this</c> here");
        assert_eq!(seen("```not closed\nat all"), "```not closed\nat all");
        assert_eq!(seen("``````"), "``````");

        assert_eq!(code("say `@maya` to @maya\n```\n@maya\n```"), [5..10, 25..30]);
        assert!(code("nothing here").is_empty());
    }

    #[test]
    fn links_and_names_stay_whole() {
        assert_eq!(
            seen("*see https://example.com/a_b_c*, _@maya_k_"),
            "<b>see </b><b><l>https://example.com/a_b_c</l></b>, <i><m>@maya_k</m></i>"
        );
        assert_eq!(seen("https://example.com/*a*_b_"), "<l>https://example.com/*a*_b_</l>");
        assert_eq!(seen("ask @maya_k and _x_"), "ask <m>@maya_k</m> and <i>x</i>");
        assert_eq!(seen("`curl https://example.com/a`"), "<c>curl </c><c><l>https://example.com/a</l></c>");
    }

    #[test]
    fn quotes_and_lists_are_parts_of_their_own() {
        assert_eq!(
            seen("> are you *in*?\n> really\nyes\n\n> and now"),
            "| are you <b>in</b>?\nreally\nyes\n\n| and now"
        );
        assert_eq!(seen("> one\n>\n> two\n>"), "| one\n\ntwo");
        assert_eq!(seen("> one\n\n> two"), "| one\n\n| two");
        assert_eq!(
            seen("Bring:\n- milk\n* _oat_ milk\n  • or soy\n\n1. go\n2. come back\nDone"),
            "Bring:\n• milk\n• <i>oat</i> milk\n  • or soy\n\n1. go\n2. come back\nDone"
        );
        assert_eq!(seen("            - deep"), "      • deep");
        for text in ["-5 degrees", "3.5 is more", "2024. A year", "- ", "-\n-", "a\n\n\nb", ">", "> ", "1.", "a > b"] {
            assert_eq!(seen(text), text);
        }
    }

    #[test]
    fn in_short_the_marks_go() {
        for (text, expected) in [
            ("nothing to do", "nothing to do"),
            ("*Now*: `make` _it_ ~so~", "Now: make it so"),
            ("> you said\nyes", "you said\nyes"),
            ("- a\n- *b*\n\n3. c", "- a\n- b\n\n3. c"),
            ("look:\n```sh\nls *.md\n```", "look:\nls *.md"),
            ("https://example.com/_a_ *b*", "https://example.com/_a_ b"),
            ("snake_case * 2", "snake_case * 2"),
        ] {
            assert_eq!(plain(text), expected);
        }
    }

    /// Whatever is typed, nothing breaks, and no letters go missing or move.
    #[test]
    fn nothing_is_lost() {
        let bits = [
            "*",
            "_",
            "~",
            "`",
            "```",
            "\n",
            " ",
            "- ",
            "> ",
            "1. ",
            "a",
            "Bc",
            "é",
            "字",
            "👍🏽",
            ".",
            "(",
            ")",
            "\\",
            "\t",
            "@maya_k",
            "example.com/a_b*",
            "\r\n",
            "•",
        ];
        let letters = |t: &str| t.chars().filter(|c| c.is_alphanumeric() || *c == '👍').collect::<String>();
        let mut state = 7u64;
        let mut next = |most: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % most
        };
        for _ in 0..20_000 {
            let text: String = (0..next(24)).map(|_| bits[next(bits.len())]).collect();
            let special: Vec<_> = crate::links::find(&text)
                .into_iter()
                .map(|l| (l.start..l.end, TextRun { link: Some(l.address), ..Default::default() }))
                .collect();
            let blocks = blocks(&text, &special);
            if blocks.is_empty() {
                continue;
            }
            // Numbers before items count, and a language is dropped.
            let mut drawn = String::new();
            for block in &blocks {
                drawn.push_str(&block.marker);
                block.runs.iter().for_each(|r| drawn.push_str(&r.text));
                assert!(block.kind == BlockKind::Quote || !block.runs.is_empty(), "{text:?}");
                assert!(block.runs.iter().all(|r| !r.text.is_empty()));
            }
            if !text.contains("```") {
                assert_eq!(letters(&drawn), letters(&text), "{text:?}");
                assert_eq!(letters(&plain(&text)), letters(&text), "{text:?}");
            }
        }
    }

    /// What's selected is between [ and ], before and after.
    #[test]
    fn a_button_marks_what_is_selected() {
        use TextMark::*;
        let press = |shown: &str, mark: TextMark| {
            let (start, end) = (shown.find('[').unwrap(), shown.find(']').unwrap() - 1);
            let text = shown.replace(['[', ']'], "");
            let units = |to: usize| text[..to].encode_utf16().count() as u32;
            let change = mark_selection(&text, units(start), units(end), mark)?;
            let mut units: Vec<u16> = text.encode_utf16().collect();
            units.splice(change.start as usize..change.end as usize, change.text.encode_utf16());
            units.insert(change.select_end as usize, u16::from(b']'));
            units.insert(change.select_start as usize, u16::from(b'['));
            Some(String::from_utf16(&units).unwrap())
        };
        for (before, mark, after) in [
            ("make [this] bold", Bold, "make *[this]* bold"),
            ("make *[this]* bold", Bold, "make [this] bold"),
            ("make [*this*] bold", Bold, "make [this] bold"),
            ("make **[this]** bold", Bold, "make [this] bold"),
            ("make *[this]* bold", Italic, "make *_[this]_* bold"),
            ("[all of it]", Strike, "~[all of it]~"),
            ("run [cargo test]", Code, "run `[cargo test]`"),
            ("a [`] b", Code, "a `[`]` b"),
            ("say [a`b] now", Code, "say ``[a`b]`` now"),
            // Whole words, without the spaces around them.
            ("un[believ]able", Bold, "*[unbelievable]*"),
            ("one[ two ]three", Italic, "one _[two]_ three"),
            ("👍🏽 é[té] 👍🏽", Bold, "👍🏽 *[été]* 👍🏽"),
            ("これは[とても]いい", Bold, "これは*[とても]*いい"),
            // Each line on its own, behind its mark.
            ("[one\ntwo]", Bold, "[*one*\n*two*]"),
            ("[*one*\n*two*]", Bold, "[one\ntwo]"),
            ("[*one*\ntwo]", Bold, "[*one*\n*two*]"),
            ("[- milk\n- bread\n\n> so]", Italic, "- [_milk_\n- _bread_\n\n> _so_]"),
            ("- [milk]", Bold, "- *[milk]*"),
            ("x\n[let a = 1;\n  let b = 2;]\ny", Code, "x\n```\n[let a = 1;\n  let b = 2;]\n```\ny"),
            ("x\n```\n[let a = 1;\n  let b = 2;]\n```\ny", Code, "x\n[let a = 1;\n  let b = 2;]\ny"),
        ] {
            assert_eq!(press(before, mark).as_deref(), Some(after), "{before}");
        }
        assert_eq!(press("a[ ]b", Bold), None);
        assert_eq!(press("a[]b", Bold), None);
        assert_eq!(mark_selection("", 0, 0, Bold), None);
        // Past the end, or the wrong way round.
        assert_eq!(mark_selection("ab", 5, 9, Bold), None);
        assert_eq!(mark_selection("ab cd", 4, 1, Bold), None);
    }

    /// Whatever is selected, the words come out styled, and pressing again
    /// brings the text back.
    #[test]
    fn a_button_works_wherever_there_are_words() {
        let bits = ["a", "bc", " ", "\n", "é", "👍🏽", "字", "- ", "> ", ".", "(", ")", "1. "];
        let mut state = 11u64;
        let mut next = |most: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as usize % most
        };
        for _ in 0..20_000 {
            let text: String = (0..next(12)).map(|_| bits[next(bits.len())]).collect();
            let length = text.encode_utf16().count();
            let (a, b) = (next(length + 1) as u32, next(length + 2) as u32);
            for mark in [TextMark::Bold, TextMark::Italic, TextMark::Strike, TextMark::Code] {
                let Some(change) = mark_selection(&text, a, b, mark) else { continue };
                let apply = |text: &str, change: &TextChange| {
                    let mut units: Vec<u16> = text.encode_utf16().collect();
                    units.splice(change.start as usize..change.end as usize, change.text.encode_utf16());
                    String::from_utf16(&units).unwrap()
                };
                let marked = apply(&text, &change);
                let back = mark_selection(&marked, change.select_start, change.select_end, mark).unwrap();
                assert_eq!(apply(&marked, &back), text, "{text:?} {a} {b} {mark:?} {marked:?}");
            }
        }
    }

    #[test]
    fn too_much_of_it_is_shown_as_typed() {
        let many = "*a* b ".repeat(3000);
        assert_eq!(seen(&many), many);
        let list = "- a\n".repeat(MAX_BLOCKS + 1);
        assert_eq!(seen(&list), list);
        // And it doesn't take long.
        let start = std::time::Instant::now();
        for text in ["*a ", "_*~a ", "` `` ", "*a* ", "> ", "```", "``` \n", "- a\n", "(*_"] {
            blocks(&text.repeat(65536 / text.len()), &[]);
        }
        assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
    }
}
