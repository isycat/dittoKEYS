//! The shared editor look: isycat colours on a near-black ground. The text
//! field stays the editor. Its own letters are clear, and the coloured ones
//! are laid under it on the same monospaced grid.
use super::*;
use compost_components::{
    md3::text::TextAlign,
    md3::text_field::{TextFieldLineLimit, text_field},
    md3::theme::{MaterialColorScheme, MaterialTheme, material_theme},
};

use super::syntax::*;

const TEXT: Type = Type(13., 22., 400);
/// Source Code Pro advances six tenths of its size.
const ADVANCE: f64 = 13. * 0.6;
const NUMBERS: f64 = 34.;
const PAD: f64 = 12.;

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "static", "struct", "trait", "true", "type", "unsafe", "use", "where",
    "while",
];

#[derive(Clone, Debug, PartialEq)]
struct Token {
    line: usize,
    column: usize,
    text: String,
    ink: u32,
    bold: bool,
}
/// Colours Rust well enough to read it by. The guest compiler is the judge
/// of what the source means.
fn colour(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens: Vec<Token> = Vec::new();
    let (mut line, mut column, mut i) = (0, 0, 0);
    let (mut params, mut locals) = (Vec::<String>::new(), Vec::<String>::new());
    let mut previous = String::new();
    // Between `fn name` and its body, a name before a colon is a parameter.
    let mut signature = false;
    while i < chars.len() {
        let start = i;
        let c = chars[i];
        let next = chars.get(i + 1).copied().unwrap_or(' ');
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let (ink, bold) = if c == '\n' {
            i += 1;
            line += 1;
            column = 0;
            continue;
        } else if c.is_whitespace() {
            i += 1;
            column += 1;
            continue;
        } else if c == '/' && next == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1
            }
            (COMMENT, false)
        } else if c == '/' && next == '*' {
            i += 2;
            while i < chars.len() && !(chars[i - 1] == '*' && chars[i] == '/' && i > start + 2) {
                i += 1
            }
            i = (i + 1).min(chars.len());
            (COMMENT, false)
        } else if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                i += if chars[i] == '\\' { 2 } else { 1 }
            }
            i = (i + 1).min(chars.len());
            (STRING, false)
        } else if c == '\'' && (chars.get(i + 2) == Some(&'\'') || next == '\\') {
            i += if next == '\\' { 3 } else { 2 };
            while i < chars.len() && chars[i] != '\'' && chars[i] != '\n' {
                i += 1
            }
            i = (i + 1).min(chars.len());
            (STRING, false)
        } else if c == '#' && matches!(next, '[' | '!') {
            let mut depth = 0;
            while i < chars.len() && chars[i] != '\n' {
                depth += i32::from(chars[i] == '[') - i32::from(chars[i] == ']');
                i += 1;
                if depth == 0 && chars[i - 1] == ']' {
                    break;
                }
            }
            (ANNOTATION, false)
        } else if c.is_ascii_digit() {
            while i < chars.len() && word(chars[i]) {
                i += 1
            }
            (NUMBER, false)
        } else if word(c) {
            while i < chars.len() && word(chars[i]) {
                i += 1
            }
            let name: String = chars[start..i].iter().collect();
            let after = chars[i..]
                .iter()
                .find(|c| !c.is_whitespace())
                .copied()
                .unwrap_or(' ');
            let double = chars.get(i + 1) == Some(&':');
            if KEYWORDS.contains(&name.as_str()) {
                if name == "fn" {
                    signature = true;
                    params.clear();
                    locals.clear();
                }
                (KEYWORD, true)
            } else if previous == "fn" {
                (DECLARATION, false)
            } else if previous == "." {
                (if after == '(' { FUNCTION } else { FIELD_NAME }, false)
            } else if signature && after == ':' && !double {
                params.push(name);
                (PARAMETER, false)
            } else if matches!(previous.as_str(), "let" | "mut") && !signature {
                locals.push(name);
                (LOCAL, false)
            } else if params.contains(&name) {
                (PARAMETER, false)
            } else if locals.contains(&name) {
                (LOCAL, false)
            } else if after == '(' || after == '!' && chars.get(i + 1) != Some(&'=') {
                (FUNCTION, false)
            } else {
                (PLAIN, false)
            }
        } else {
            if matches!(c, '{' | ';') {
                signature = false;
            }
            i += 1;
            (PLAIN, false)
        };
        let text: String = chars[start..i.min(chars.len())].iter().collect();
        previous = text.clone();
        for (n, part) in text.split('\n').enumerate() {
            if n > 0 {
                line += 1;
                column = 0;
            }
            let end = tokens.last_mut().filter(|t| {
                t.line == line
                    && t.ink == ink
                    && t.bold == bold
                    && t.column + t.text.chars().count() == column
            });
            if let Some(token) = end {
                token.text.push_str(part);
            } else if !part.is_empty() {
                tokens.push(Token {
                    line,
                    column,
                    text: part.into(),
                    ink,
                    bold,
                });
            }
            column += part.chars().count();
        }
    }
    tokens
}

pub fn code_editor(
    name: &'static str,
    source: String,
    enabled: bool,
    height: f64,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    let changed = Arc::new(changed);
    box_with_constraints(move |c: compost_ui::Constraint| {
        let room = c.width.max.map_or(0., |w| Dp::from(w).0);
        let lines = source.split('\n').count();
        let longest = source.split('\n').map(|l| l.chars().count()).max();
        // Lines never wrap. The editor grows and its frame scrolls both ways.
        let gutter = PAD + NUMBERS + CARD_PAD;
        let text_width = (longest.unwrap_or(0) as f64 * ADVANCE + 4. * ADVANCE).max(room - gutter);
        let text_height = (lines as f64 * TEXT.1 + 2. * PAD).max(height);
        let scroll = remember(ScrollableController::new);
        let changed = changed.clone();
        let source = source.clone();
        boxed()
            .modifier(
                wide()
                    .height(Dp(height))
                    .background_with_shape(color(GROUND), rounded(RADIUS))
                    .clip_shape(rounded(RADIUS))
                    .scroll(scroll, true, true),
            )
            .children(move || {
                let changed = changed.clone();
                let source = source.clone();
                boxed()
                    .modifier(size(gutter + text_width, text_height))
                    .children(move || {
                        let row_at = |line: usize| PAD + line as f64 * TEXT.1;
                        for line in 0..lines {
                            text((line + 1).to_string())
                                .modifier(
                                    Modifier::new()
                                        .offset(Dp(PAD), Dp(row_at(line)))
                                        .size(Dp(NUMBERS), Dp(TEXT.1)),
                                )
                                .style(TEXT.family(MONO))
                                .align(TextAlign::End)
                                .color(color(MUTED));
                        }
                        for token in colour(&source) {
                            let kind = Type(TEXT.0, TEXT.1, if token.bold { 700 } else { 400 });
                            let x = gutter + token.column as f64 * ADVANCE;
                            text(token.text)
                                .modifier(Modifier::new().offset(Dp(x), Dp(row_at(token.line))))
                                .style(kind.family(MONO))
                                .color(color(token.ink));
                        }
                        let changed = changed.clone();
                        let source = source.clone();
                        // The Compost text field reads a Material theme. The ditto
                        // editor takes this one's place once it is ported.
                        material_theme()
                            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
                            .child(move || {
                                let changed = changed.clone();
                                let source = source.clone();
                                text_field()
                                    .modifier(
                                        Modifier::new()
                                            .offset(Dp(gutter), Dp(0.))
                                            .size(Dp(text_width), Dp(text_height)),
                                    )
                                    .line_limit(TextFieldLineLimit::MultiLine)
                                    .min_width(Dp(0.))
                                    .min_height(Dp(text_height))
                                    .style(TEXT.family(MONO))
                                    .padding(Dp(PAD))
                                    .horizontal_padding(Dp(0.))
                                    .initial_text(source)
                                    .accessibility_label(name)
                                    .enabled(enabled)
                                    .show_scrollbar(false)
                                    .show_indicator(false)
                                    .background_color(Color::TRANSPARENT)
                                    .focus_background_color(Color::TRANSPARENT)
                                    .focus_border_width(Dp(0.))
                                    .text_color(Color::TRANSPARENT)
                                    .cursor_color(color(PARAMETER))
                                    .selection_color(faint(FUNCTION, 0.28))
                                    .on_change(move |value: String| {
                                        // A tab has no fixed width on the coloured grid.
                                        let value = value.replace('\t', "    ");
                                        changed(value.clone());
                                        value
                                    });
                            });
                    });
            });
    })
    .modifier(wide());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn colours_the_real_source_without_losing_a_letter() {
        for source in [
            crate::builder::GAME,
            "/* a\nb */ fn f(x: u8) -> u8 { let y = '\\n'; g(\"å\\\"\", x.z) }",
            "\"open",
            "/* open",
            "'\\",
            "#[a",
        ] {
            let mut grid: Vec<Vec<char>> = source
                .split('\n')
                .map(|l| vec![' '; l.chars().count()])
                .collect();
            for t in colour(source) {
                for (i, c) in t.text.chars().enumerate() {
                    grid[t.line][t.column + i] = c;
                }
            }
            let out = grid
                .iter()
                .map(|l| l.iter().collect::<String>())
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(out, source);
        }
        let ink = |name: &str| {
            colour("pub fn key(state: &Game) { if state.swap { return 1 } }")
                .iter()
                .find(|t| t.text == name)
                .map(|t| t.ink)
        };
        assert_eq!(ink("key"), Some(DECLARATION));
        assert_eq!(ink("state"), Some(PARAMETER));
        assert_eq!(ink("swap"), Some(FIELD_NAME));
        assert_eq!(ink("return"), Some(KEYWORD));
        assert_eq!(ink("1"), Some(NUMBER));
    }
}
