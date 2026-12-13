//! 画布文本排版辅助。

use gtk::prelude::*;
use gtk::{cairo, gdk, graphene, pango};
use notree_core::LineNumberMode;

use super::CodeSlice;
use super::geometry::set_color;
use crate::source;

pub(crate) fn code_gutter_width(
    context: &pango::Context,
    font: &pango::FontDescription,
    slice: &CodeSlice,
    line_numbers: LineNumberMode,
) -> Option<f64> {
    let line_count = slice.text.lines().count().max(1);
    let last_number = match line_numbers {
        LineNumberMode::Absolute => slice.first_line as usize + line_count.saturating_sub(1),
        LineNumberMode::Relative => line_count,
    };
    let digits = last_number.max(1).to_string().len().max(3);
    let layout = mono_layout(context, "0", font);
    let digit_width = layout.pixel_size().0 as f64;
    (digit_width > 0.0).then(|| (digit_width * digits as f64 + 20.0).clamp(46.0, 110.0))
}

pub(crate) fn mono_layout(
    context: &pango::Context,
    text: &str,
    font: &pango::FontDescription,
) -> pango::Layout {
    let layout = pango::Layout::new(context);
    layout.set_text(text);
    layout.set_font_description(Some(font));
    layout.set_single_paragraph_mode(true);
    layout
}

pub(crate) fn styled_line_layout(
    context: &pango::Context,
    line: &source::StyledLine,
    font: &pango::FontDescription,
) -> pango::Layout {
    let mut text = String::new();
    let attrs = pango::AttrList::new();

    for segment in &line.segments {
        let start = text.len();
        text.push_str(&segment.text);
        let end = text.len();
        if end <= start {
            continue;
        }
        let mut attr: pango::Attribute = pango::AttrColor::new_foreground(
            segment.red as u16 * 257,
            segment.green as u16 * 257,
            segment.blue as u16 * 257,
        )
        .into();
        attr.set_start_index(start as u32);
        attr.set_end_index(end as u32);
        attrs.insert(attr);
    }

    let layout = pango::Layout::new(context);
    layout.set_text(&text);
    layout.set_font_description(Some(font));
    layout.set_attributes(Some(&attrs));
    layout.set_single_paragraph_mode(true);
    layout
}

pub(crate) fn show_layout(
    cr: &cairo::Context,
    layout: &pango::Layout,
    x: f64,
    y: f64,
    color: &gdk::RGBA,
) {
    let _ = cr.save();
    cr.translate(x, y);
    set_color(cr, color);
    pangocairo::functions::show_layout(cr, layout);
    let _ = cr.restore();
}

pub(crate) fn append_layout(
    snapshot: &gtk::Snapshot,
    layout: &pango::Layout,
    x: f64,
    y: f64,
    color: &gdk::RGBA,
) {
    snapshot.save();
    snapshot.translate(&graphene::Point::new(x as f32, y as f32));
    snapshot.append_layout(layout, color);
    snapshot.restore();
}
