use std::collections::HashMap;
use std::f64::consts::PI;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{cairo, pango};
use notree_core::{Face, FaceKind, LineNumberMode, Notebook, Point, Rect, paths};

use super::geometry::{
    CODE_TOP_PADDING, DETAIL_ZOOM, FACE_PADDING, TITLE_HEIGHT, face_body_rect, set_color,
    title_button_rect, with_alpha,
};
use super::relationships::{
    LineRefInfo, SourceLinkInfo, line_refs_for_face, source_links_for_face,
};
use super::render::Palette;
use super::text::{code_gutter_width, mono_layout, show_layout, styled_line_layout};
use super::{CodeSlice, NotreeCanvas, imp};
use crate::{markdown, source};

impl NotreeCanvas {
    pub fn source_face_height(&self, rows: u32) -> f64 {
        let content = rows as f64 * self.imp().source_row_height();
        (TITLE_HEIGHT + 2.0 * (FACE_PADDING + CODE_TOP_PADDING) + content).clamp(180.0, 1200.0)
    }
}

impl imp::NotreeCanvas {
    pub(super) fn code_selection_range_for(&self, face_id: &str) -> Option<(u32, u32)> {
        let selection = self.code_selection.borrow();
        let selection = selection.as_ref()?;
        (selection.face_id == face_id).then_some((selection.start_line, selection.end_line))
    }

    pub(super) fn source_row_height(&self) -> f64 {
        let context = self.obj().create_pango_context();
        let font = markdown::code_font_description();
        let metrics = context.metrics(Some(&font), None);
        ((metrics.ascent() + metrics.descent()) as f64 / pango::SCALE as f64 + 3.0).max(10.0)
    }

    pub(super) fn source_line_at(
        &self,
        notebook: &Notebook,
        point: Point,
    ) -> Option<(String, u32)> {
        let face = notebook
            .faces
            .iter()
            .rev()
            .find(|face| face.rect.contains(point))?;
        self.code_line_in_face(face, point, true)
            .map(|line| (face.id.clone(), line))
    }

    pub(super) fn code_line_in_face(
        &self,
        face: &Face,
        point: Point,
        include_gutter: bool,
    ) -> Option<u32> {
        if self.zoom.get() < DETAIL_ZOOM {
            return None;
        }
        let FaceKind::Code {
            path,
            start,
            end,
            line_numbers,
            ..
        } = &face.kind
        else {
            return None;
        };
        let body = face_body_rect(face);
        if !body.contains(point) {
            return None;
        }
        let row_height = self.source_row_height();
        let slice = self.code_slice(path, *start, *end).ok()?;
        if row_height <= 0.0 {
            return None;
        }
        let offset = point.y - body.y - CODE_TOP_PADDING;
        if offset < 0.0 {
            return None;
        }
        let row = (offset / row_height).floor() as usize;
        if row >= slice.text.lines().count() {
            return None;
        }
        if !include_gutter {
            let context = self.obj().create_pango_context();
            let font = markdown::code_font_description();
            let gutter = code_gutter_width(&context, &font, &slice, *line_numbers)?;
            if point.x < body.x + gutter + 10.0 {
                return None;
            }
        }
        Some(slice.first_line + row as u32)
    }

    pub(super) fn code_gutter_line_at(&self, point: Point) -> Option<(String, u32)> {
        if self.zoom.get() < DETAIL_ZOOM {
            return None;
        }
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        let face = notebook
            .faces
            .iter()
            .rev()
            .find(|face| face.rect.contains(point))?;
        let FaceKind::Code {
            path,
            start,
            end,
            line_numbers,
            ..
        } = &face.kind
        else {
            return None;
        };
        let body = face_body_rect(face);
        if !body.contains(point) {
            return None;
        }
        let context = self.obj().create_pango_context();
        let font = markdown::code_font_description();
        let slice = self.code_slice(path, *start, *end).ok()?;
        let gutter = code_gutter_width(&context, &font, &slice, *line_numbers)?;
        if point.x > body.x + gutter {
            return None;
        }
        let row_height = self.source_row_height();
        let offset = point.y - body.y - CODE_TOP_PADDING;
        if offset < 0.0 {
            return None;
        }
        let row = (offset / row_height).floor() as usize;
        if row >= slice.text.lines().count() {
            return None;
        }
        Some((face.id.clone(), slice.first_line + row as u32))
    }

    /// 拖选时把指针限制到最近的有效行，允许拖到源码面之外继续扩展。
    pub(super) fn code_line_clamped(&self, face: &Face, point: Point) -> Option<u32> {
        let FaceKind::Code {
            path, start, end, ..
        } = &face.kind
        else {
            return None;
        };
        let slice = self.code_slice(path, *start, *end).ok()?;
        let line_count = slice.text.lines().count();
        if line_count == 0 {
            return None;
        }
        let body = face_body_rect(face);
        let row_height = self.source_row_height();
        let row = (((point.y - body.y - CODE_TOP_PADDING) / row_height).floor() as i64)
            .clamp(0, line_count as i64 - 1) as u32;
        Some(slice.first_line + row)
    }

    pub(super) fn line_ref_at(&self, point: Point) -> Option<LineRefInfo> {
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        let (face_id, line) = self.source_line_at(notebook, point)?;
        line_refs_for_face(notebook, &face_id).remove(&line)
    }

    pub(super) fn source_link_button_at(&self, point: Point) -> Option<SourceLinkInfo> {
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        for face in notebook.faces.iter().rev() {
            let links = source_links_for_face(notebook, &face.id);
            if links.is_empty() {
                continue;
            }
            if title_button_rect(face).contains(point) {
                return links.into_iter().next();
            }
        }
        None
    }

    pub(super) fn code_copy_button_at(&self, point: Point) -> Option<String> {
        let notebook = self.notebook.borrow();
        let notebook = notebook.as_ref()?;
        notebook.faces.iter().rev().find_map(|face| {
            (matches!(face.kind, FaceKind::Code { .. }) && title_button_rect(face).contains(point))
                .then(|| face.id.clone())
        })
    }

    pub(super) fn code_slice(
        &self,
        path: &str,
        start: Option<u32>,
        end: Option<u32>,
    ) -> std::result::Result<CodeSlice, String> {
        let key = format!("{path}:{start:?}:{end:?}");
        if let Some(cached) = self.code_cache.borrow().get(&key) {
            return Ok(cached.clone());
        }

        let root = self
            .workspace_root
            .borrow()
            .clone()
            .ok_or_else(|| "没有工作区根目录".to_string())?;
        let full = paths::safe_join(&root, path).map_err(|error| error.to_string())?;
        let source =
            std::fs::read_to_string(&full).map_err(|error| format!("无法读取 {path}：{error}"))?;

        let first = start.unwrap_or(1).max(1);
        let last = end.unwrap_or(u32::MAX);
        let mut text = String::new();
        let mut last_line = first - 1;
        for (index, line) in source.lines().enumerate() {
            let number = index as u64 + 1;
            if number < first as u64 {
                continue;
            }
            if number > last as u64 {
                break;
            }
            text.push_str(line);
            text.push('\n');
            last_line = number as u32;
        }
        if text.is_empty() {
            text.push_str("（行区间为空）\n");
        }

        let slice = CodeSlice {
            first_line: first,
            last_line,
            text,
        };
        self.code_cache.borrow_mut().insert(key, slice.clone());
        Ok(slice)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_source(
        &self,
        cr: &cairo::Context,
        context: &pango::Context,
        path: &str,
        start: Option<u32>,
        end: Option<u32>,
        language: Option<&str>,
        line_numbers: LineNumberMode,
        area: Rect,
        line_refs: &HashMap<u32, LineRefInfo>,
        focused_line: Option<u32>,
        selection: Option<(u32, u32)>,
        palette: &Palette,
    ) -> bool {
        let slice = match self.code_slice(path, start, end) {
            Ok(slice) => slice,
            Err(message) => {
                let layout =
                    markdown::plain_layout(context, &message, area.width, 10.0, false, false);
                show_layout(cr, &layout, area.x, area.y, &palette.error);
                return false;
            }
        };

        let highlight_key = format!(
            "{path}\u{1f}{start:?}\u{1f}{end:?}\u{1f}{language:?}\u{1f}{}",
            palette.dark
        );
        let lines = if let Some(cached) = self.highlight_cache.borrow().get(&highlight_key) {
            cached.clone()
        } else {
            let lines = Rc::new(source::highlight(&slice.text, path, language, palette.dark));
            self.highlight_cache
                .borrow_mut()
                .insert(highlight_key, lines.clone());
            lines
        };

        // 源码面使用独立样式：固定行高的代码区 + 行号在单独一栏，
        // 不换行、只裁切，避免长行把行号挤错位。
        let font = markdown::code_font_description();
        let metrics = context.metrics(Some(&font), None);
        let row_height =
            ((metrics.ascent() + metrics.descent()) as f64 / pango::SCALE as f64 + 3.0).max(10.0);
        let gutter_width = code_gutter_width(context, &font, &slice, line_numbers).unwrap_or(46.0);
        let code_x = area.x + gutter_width + 10.0;
        let selection = selection
            .map(|(start, end)| (start.min(end), start.max(end)))
            .filter(|(start, end)| {
                let first = slice.first_line;
                let last = slice.first_line + lines.len().saturating_sub(1) as u32;
                *end >= first && *start <= last
            });

        let _ = cr.save();
        cr.rectangle(area.x, area.y, area.width, area.height);
        cr.clip();

        set_color(cr, &palette.code_bg);
        cr.rectangle(area.x, area.y, area.width, area.height);
        let _ = cr.fill();

        set_color(cr, &palette.code_gutter);
        cr.rectangle(area.x, area.y, gutter_width, area.height);
        let _ = cr.fill();

        set_color(cr, &palette.code_border);
        cr.set_line_width(1.0);
        cr.move_to(area.x + gutter_width + 0.5, area.y);
        cr.line_to(area.x + gutter_width + 0.5, area.bottom());
        let _ = cr.stroke();

        let rows = ((area.height - CODE_TOP_PADDING) / row_height)
            .floor()
            .max(0.0) as usize;
        for (index, line) in lines.iter().take(rows).enumerate() {
            let y = area.y + CODE_TOP_PADDING + index as f64 * row_height;
            let absolute_line = slice.first_line + index as u32;
            let is_ref = line_refs.contains_key(&absolute_line);
            let is_selected = selection
                .is_some_and(|(start, end)| absolute_line >= start && absolute_line <= end);
            if is_selected {
                set_color(cr, &with_alpha(&palette.accent, 0.32));
                cr.rectangle(area.x, y, area.width, row_height);
                let _ = cr.fill();
            }
            if is_ref || focused_line == Some(absolute_line) {
                let alpha = if focused_line == Some(absolute_line) {
                    0.24
                } else {
                    0.13
                };
                set_color(cr, &with_alpha(&palette.accent, alpha));
                cr.rectangle(area.x, y, area.width, row_height);
                let _ = cr.fill();

                set_color(cr, &with_alpha(&palette.accent, 0.75));
                cr.rectangle(area.x + gutter_width, y, 2.0, row_height);
                let _ = cr.fill();

                if is_ref {
                    cr.arc(area.x + 9.0, y + row_height / 2.0, 2.4, 0.0, PI * 2.0);
                    let _ = cr.fill();
                }
            }

            let number = match line_numbers {
                LineNumberMode::Absolute => absolute_line,
                LineNumberMode::Relative => index as u32 + 1,
            };
            let number_layout = mono_layout(context, &number.to_string(), &font);
            let number_width = number_layout.pixel_size().0 as f64;
            show_layout(
                cr,
                &number_layout,
                area.x + gutter_width - 8.0 - number_width,
                y,
                &palette.code_gutter_text,
            );

            if line.segments.is_empty() {
                continue;
            }
            let line_layout = styled_line_layout(context, line, &font);
            show_layout(cr, &line_layout, code_x, y, &palette.code);
        }

        set_color(cr, &palette.code_border);
        cr.set_line_width(1.0);
        cr.rectangle(
            area.x + 0.5,
            area.y + 0.5,
            area.width - 1.0,
            area.height - 1.0,
        );
        let _ = cr.stroke();

        let _ = cr.restore();
        slice.last_line >= end.unwrap_or(slice.first_line)
            && line_refs
                .keys()
                .all(|line| (slice.first_line..=slice.last_line).contains(line))
    }
}
