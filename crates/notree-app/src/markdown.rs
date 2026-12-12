//! 画布中的文本排版：备注面用 Markdown 预览，源码面用等宽文本。
//!
//! 这是首版的可控子集渲染器：标题、强调、列表、代码块、引用与链接文本。
//! 表格、内嵌图片与自定义 HTML 留待后续。

use gtk::pango;
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

const BODY_PT: f32 = 11.0;
const CODE_PT: f32 = 9.5;

pub fn note_layout(
    context: &pango::Context,
    markdown: &str,
    width: f64,
    height: f64,
) -> pango::Layout {
    let mut builder = MarkdownBuilder::new();
    builder.parse(markdown);
    builder.finish(context, width, height)
}

pub fn code_layout(context: &pango::Context, text: &str, width: f64, height: f64) -> pango::Layout {
    let layout = base_layout(context, text, CODE_PT, false, true);
    layout.set_width(pango_units(width.max(1.0)));
    layout.set_height(pango_units(height.max(1.0)));
    layout.set_wrap(pango::WrapMode::Char);
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout
}

/// 单行控件标题，超宽时以省略号收尾。
pub fn one_line_layout(
    context: &pango::Context,
    text: &str,
    width: f64,
    size_pt: f32,
    bold: bool,
) -> pango::Layout {
    let layout = base_layout(context, text, size_pt, bold, false);
    layout.set_width(pango_units(width.max(1.0)));
    layout.set_height(pango_units(size_pt as f64 * 1.8 * pango::SCALE as f64));
    layout.set_ellipsize(pango::EllipsizeMode::End);
    layout.set_single_paragraph_mode(true);
    layout
}

/// 普通多行文本；用于空画布提示、HUD 等。
pub fn plain_layout(
    context: &pango::Context,
    text: &str,
    width: f64,
    size_pt: f32,
    bold: bool,
    center: bool,
) -> pango::Layout {
    let layout = base_layout(context, text, size_pt, bold, false);
    layout.set_width(pango_units(width.max(1.0)));
    layout.set_wrap(pango::WrapMode::WordChar);
    if center {
        layout.set_alignment(pango::Alignment::Center);
    }
    layout
}

fn base_layout(
    context: &pango::Context,
    text: &str,
    size_pt: f32,
    bold: bool,
    monospace: bool,
) -> pango::Layout {
    let layout = pango::Layout::new(context);
    layout.set_text(text);

    let mut description = pango::FontDescription::new();
    description.set_family(if monospace { "Monospace" } else { "Sans" });
    description.set_size((size_pt * pango::SCALE as f32) as i32);
    if bold {
        description.set_weight(pango::Weight::Bold);
    }
    layout.set_font_description(Some(&description));
    layout
}

fn pango_units(value: f64) -> i32 {
    (value.max(1.0) * pango::SCALE as f64) as i32
}

#[derive(Clone, Copy)]
struct ListState {
    ordered: bool,
    next: u64,
}

struct MarkdownBuilder {
    text: String,
    attrs: pango::AttrList,
    strong_starts: Vec<usize>,
    emphasis_starts: Vec<usize>,
    heading: Option<(usize, f32)>,
    code_block_start: Option<usize>,
    lists: Vec<ListState>,
}

impl MarkdownBuilder {
    fn new() -> Self {
        Self {
            text: String::new(),
            attrs: pango::AttrList::new(),
            strong_starts: Vec::new(),
            emphasis_starts: Vec::new(),
            heading: None,
            code_block_start: None,
            lists: Vec::new(),
        }
    }

    fn parse(&mut self, markdown: &str) {
        let mut options = Options::empty();
        options.insert(Options::ENABLE_STRIKETHROUGH);

        for event in Parser::new_ext(markdown, options) {
            match event {
                Event::Start(tag) => self.start(tag),
                Event::End(tag) => self.end(tag),
                Event::Text(text) => self.text.push_str(&text),
                Event::Code(text) => {
                    let start = self.text.len();
                    self.text.push_str(&text);
                    self.add_monospace(start, self.text.len());
                }
                Event::SoftBreak => self.text.push(' '),
                Event::HardBreak => self.ensure_line_start(),
                Event::Rule => {
                    self.ensure_blank_line();
                    self.text.push_str("────────");
                    self.ensure_line_start();
                }
                _ => {}
            }
        }
        self.ensure_line_start();
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.lists.is_empty() {
                    self.ensure_blank_line();
                } else {
                    self.ensure_line_start();
                }
            }
            Tag::Heading { level, .. } => {
                self.ensure_blank_line();
                self.heading = Some((self.text.len(), heading_pt(level)));
            }
            Tag::BlockQuote(_) => self.ensure_blank_line(),
            Tag::CodeBlock(_) => {
                self.ensure_blank_line();
                self.code_block_start = Some(self.text.len());
            }
            Tag::List(start) => {
                self.ensure_blank_line();
                self.lists.push(ListState {
                    ordered: start.is_some(),
                    next: start.unwrap_or(1),
                });
            }
            Tag::Item => {
                self.ensure_line_start();
                let depth = self.lists.len().saturating_sub(1);
                for _ in 0..depth {
                    self.text.push_str("  ");
                }
                if let Some(state) = self.lists.last_mut() {
                    if state.ordered {
                        self.text.push_str(&format!("{}. ", state.next));
                        state.next += 1;
                    } else {
                        self.text.push_str("• ");
                    }
                }
            }
            Tag::Strong => self.strong_starts.push(self.text.len()),
            Tag::Emphasis => self.emphasis_starts.push(self.text.len()),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.ensure_line_start(),
            TagEnd::Heading(_) => {
                self.ensure_line_start();
                if let Some((start, size_pt)) = self.heading.take() {
                    let end = self.text.len();
                    self.add_size(start, end, size_pt);
                    self.add_bold(start, end);
                }
            }
            TagEnd::BlockQuote(_) => self.ensure_line_start(),
            TagEnd::CodeBlock => {
                self.ensure_line_start();
                if let Some(start) = self.code_block_start.take() {
                    let end = self.text.len();
                    self.add_monospace(start, end);
                    self.add_size(start, end, CODE_PT);
                }
            }
            TagEnd::List(_) => {
                self.ensure_line_start();
                self.lists.pop();
                if self.lists.is_empty() {
                    self.ensure_blank_line();
                }
            }
            TagEnd::Item => self.ensure_line_start(),
            TagEnd::Strong => {
                if let Some(start) = self.strong_starts.pop() {
                    self.add_bold(start, self.text.len());
                }
            }
            TagEnd::Emphasis => {
                if let Some(start) = self.emphasis_starts.pop() {
                    self.add_italic(start, self.text.len());
                }
            }
            _ => {}
        }
    }

    fn ensure_line_start(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n');
        }
    }

    fn ensure_blank_line(&mut self) {
        if self.text.is_empty() {
            return;
        }
        self.ensure_line_start();
        if !self.text.ends_with("\n\n") {
            self.text.push('\n');
        }
    }

    fn add_bold(&self, start: usize, end: usize) {
        self.insert(pango::AttrInt::new_weight(pango::Weight::Bold), start, end);
    }

    fn add_italic(&self, start: usize, end: usize) {
        self.insert(pango::AttrInt::new_style(pango::Style::Italic), start, end);
    }

    fn add_monospace(&self, start: usize, end: usize) {
        self.insert(pango::AttrString::new_family("Monospace"), start, end);
    }

    fn add_size(&self, start: usize, end: usize, size_pt: f32) {
        self.insert(
            pango::AttrSize::new((size_pt * pango::SCALE as f32) as i32),
            start,
            end,
        );
    }

    fn insert(&self, attr: impl Into<pango::Attribute>, start: usize, end: usize) {
        if end <= start || start > u32::MAX as usize || end > u32::MAX as usize {
            return;
        }
        let mut attr = attr.into();
        attr.set_start_index(start as u32);
        attr.set_end_index(end as u32);
        self.attrs.insert(attr);
    }

    fn finish(self, context: &pango::Context, width: f64, height: f64) -> pango::Layout {
        let text = if self.text.trim().is_empty() {
            "（空备注）".to_string()
        } else {
            self.text
        };

        let layout = base_layout(context, &text, BODY_PT, false, false);
        layout.set_attributes(Some(&self.attrs));
        layout.set_width(pango_units(width));
        layout.set_height(pango_units(height));
        layout.set_wrap(pango::WrapMode::WordChar);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout
    }
}

fn heading_pt(level: HeadingLevel) -> f32 {
    match level {
        HeadingLevel::H1 => 18.0,
        HeadingLevel::H2 => 15.0,
        HeadingLevel::H3 => 13.0,
        _ => 11.5,
    }
}
