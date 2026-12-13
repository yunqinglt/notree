//! 源码面的语法高亮。返回逐行的彩色文字段，由画布用 Pango/Cairo 排版。

use std::path::Path;
use std::sync::OnceLock;

use syntect::easy::HighlightLines;
use syntect::highlighting::{Color, Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

#[derive(Debug, Clone)]
pub struct StyledSegment {
    pub text: String,
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

#[derive(Debug, Clone, Default)]
pub struct StyledLine {
    pub segments: Vec<StyledSegment>,
}

fn syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAXES.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn themes() -> &'static ThemeSet {
    static THEMES: OnceLock<ThemeSet> = OnceLock::new();
    THEMES.get_or_init(ThemeSet::load_defaults)
}

fn theme(dark: bool) -> &'static Theme {
    let set = themes();
    let preferred = if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    set.themes
        .get(preferred)
        .or_else(|| set.themes.values().next())
        .expect("syntect ships with default themes")
}

fn fallback_color(theme: &Theme, dark: bool) -> Color {
    theme.settings.foreground.unwrap_or(if dark {
        Color {
            r: 214,
            g: 218,
            b: 224,
            a: 255,
        }
    } else {
        Color {
            r: 51,
            g: 51,
            b: 51,
            a: 255,
        }
    })
}

/// 可供检查器选择的语法名称，按字母序排列。
pub fn syntax_names() -> Vec<String> {
    let mut names: Vec<String> = syntaxes()
        .syntaxes()
        .iter()
        .map(|syntax| syntax.name.clone())
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
}

/// 高亮一段代码。显式 `language` 优先；否则按 `path` 的扩展名自动检测。
pub fn highlight(code: &str, path: &str, language: Option<&str>, dark: bool) -> Vec<StyledLine> {
    let syntax_set = syntaxes();
    let theme = theme(dark);
    let fallback = fallback_color(theme, dark);
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    let explicit = language
        .map(str::trim)
        .filter(|language| !language.is_empty())
        .and_then(|language| {
            syntax_set
                .find_syntax_by_name(language)
                .or_else(|| syntax_set.find_syntax_by_token(language))
        });
    let syntax = explicit
        .or_else(|| syntax_set.find_syntax_by_extension(extension))
        .unwrap_or_else(|| syntax_set.find_syntax_plain_text());

    let mut highlighter = HighlightLines::new(syntax, theme);
    let mut lines = Vec::new();

    for line in LinesWithEndings::from(code) {
        match highlighter.highlight_line(line, syntax_set) {
            Ok(ranges) => {
                let mut segments = Vec::new();
                for (style, text) in ranges {
                    let text = text.trim_end_matches(['\r', '\n']);
                    if text.is_empty() {
                        continue;
                    }
                    segments.push(StyledSegment {
                        text: text.to_string(),
                        red: style.foreground.r,
                        green: style.foreground.g,
                        blue: style.foreground.b,
                    });
                }
                lines.push(StyledLine { segments });
            }
            Err(_) => {
                let text = line.trim_end_matches(['\r', '\n']).to_string();
                lines.push(StyledLine {
                    segments: if text.is_empty() {
                        Vec::new()
                    } else {
                        vec![StyledSegment {
                            text,
                            red: fallback.r,
                            green: fallback.g,
                            blue: fallback.b,
                        }]
                    },
                });
            }
        }
    }

    lines
}
