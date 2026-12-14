use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{graphene, pango};
use notree_core::{FaceKind, Notebook, Rect};

use super::geometry::{
    DETAIL_ZOOM, FACE_RADIUS, expand_rect, face_body_rect, intersect_rect, rects_intersect,
    rounded_rect, set_color, stroke_width,
};
use super::media::FaceMedia;
use super::relationships::{line_refs_for_face, source_links_for_face};
use super::render::*;
use super::text::show_layout;
use super::{SceneSelection, imp};
use crate::markdown;

impl imp::NotreeCanvas {
    pub(super) fn snapshot_scene(&self, snapshot: &gtk::Snapshot) {
        let width = self.obj().width() as f64;
        let height = self.obj().height() as f64;
        if width < 1.0 || height < 1.0 {
            return;
        }

        let palette = Palette::current();
        snapshot.append_color(
            &palette.background,
            &graphene::Rect::new(0.0, 0.0, width as f32, height as f32),
        );

        let context = self.obj().create_pango_context();

        let empty = self.notebook.borrow().is_none();
        if !empty && self.needs_fit.get() {
            self.fit_to_bounds(width, height);
        }
        let zoom = self.zoom.get().clamp(0.05, 4.0);
        let pan_x = self.pan_x.get();
        let pan_y = self.pan_y.get();
        draw_grid(snapshot, width, height, zoom, pan_x, pan_y, &palette);

        if empty {
            draw_empty(snapshot, &context, width, height, &palette);
            return;
        }

        let visible = Rect::new(-pan_x / zoom, -pan_y / zoom, width / zoom, height / zoom);

        let notebook_binding = self.notebook.borrow();
        let Some(notebook) = notebook_binding.as_ref() else {
            return;
        };

        self.draw_scene(
            snapshot, notebook, &context, &palette, zoom, visible, pan_x, pan_y, width, height,
        );

        let status = format!(
            "{}{} 个面 · {:.0}% · 拖动标题栏 · Shift 框选 · 双击/Enter 编辑 · Ctrl+F 查找 · 空格平移 · Ctrl+S 保存",
            if self.dirty.get() {
                "未保存 · "
            } else {
                ""
            },
            notebook.faces.len(),
            zoom * 100.0
        );
        draw_hud(snapshot, &context, width, height, &status, &palette);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_scene(
        &self,
        snapshot: &gtk::Snapshot,
        notebook: &Notebook,
        context: &pango::Context,
        palette: &Palette,
        zoom: f64,
        visible: Rect,
        pan_x: f64,
        pan_y: f64,
        width: f64,
        height: f64,
    ) {
        let detailed = zoom >= DETAIL_ZOOM;
        // 放宽裁剪边界，避免部分可见的元素在边界处突然消失。
        let cull = expand_rect(visible, 400.0);

        // 背景网络与连线共用一个视口大小的 Cairo 层。
        let cr = snapshot.append_cairo(&graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
        let _ = cr.save();
        cr.translate(pan_x, pan_y);
        cr.scale(zoom, zoom);
        let selected = self.selected.borrow();
        draw_frames(
            &cr,
            notebook,
            context,
            palette,
            cull,
            zoom,
            selected.as_ref(),
        );
        draw_connectors(
            &cr,
            notebook,
            context,
            palette,
            cull,
            zoom,
            selected.as_ref(),
        );
        drop(selected);
        let _ = cr.restore();

        self.draw_faces(
            snapshot, notebook, context, palette, cull, detailed, zoom, pan_x, pan_y, width, height,
        );

        if let Some(rect) = *self.marquee_rect.borrow() {
            draw_marquee(snapshot, rect, pan_x, pan_y, zoom, width, height, palette);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_faces(
        &self,
        snapshot: &gtk::Snapshot,
        notebook: &Notebook,
        context: &pango::Context,
        palette: &Palette,
        visible: Rect,
        detailed: bool,
        zoom: f64,
        pan_x: f64,
        pan_y: f64,
        viewport_width: f64,
        viewport_height: f64,
    ) {
        let selected = self.selected.borrow();
        let marquee_selected = self.marquee_selected.borrow();
        let viewport = Rect::new(0.0, 0.0, viewport_width, viewport_height);
        for face in &notebook.faces {
            if !rects_intersect(face.rect, visible) {
                continue;
            }
            let is_primary = matches!(
                selected.as_ref(),
                Some(SceneSelection::Face(id)) if id == &face.id
            );
            let is_selected = is_primary || marquee_selected.iter().any(|id| id == &face.id);
            let face_screen = Rect::new(
                face.rect.x * zoom + pan_x,
                face.rect.y * zoom + pan_y,
                face.rect.width * zoom,
                face.rect.height * zoom,
            );
            let Some(node_bounds) = intersect_rect(face_screen, viewport) else {
                continue;
            };
            let media = if detailed {
                self.face_media(face)
            } else {
                FaceMedia::None
            };

            let node_margin = 2.0;
            let node_rect = graphene::Rect::new(
                (node_bounds.x - node_margin) as f32,
                (node_bounds.y - node_margin) as f32,
                (node_bounds.width + node_margin * 2.0) as f32,
                (node_bounds.height + node_margin * 2.0) as f32,
            );
            let cr_owned = snapshot.append_cairo(&node_rect);
            let cr = &cr_owned;
            let _ = cr.save();
            cr.translate(pan_x, pan_y);
            cr.scale(zoom, zoom);

            rounded_rect(cr, face.rect, FACE_RADIUS);
            set_color(cr, &palette.card);
            let _ = cr.fill();

            let body = face_body_rect(face);
            let mut reference_ok = media.reference_ok();
            let show_body = detailed && body.width > 1.0 && body.height > 1.0;
            if show_body {
                let _ = cr.save();
                cr.rectangle(body.x, body.y, body.width, body.height);
                cr.clip();
                match &face.kind {
                    FaceKind::Note { markdown } => {
                        let layout =
                            markdown::note_layout(context, markdown, body.width, body.height);
                        show_layout(cr, &layout, body.x, body.y, &palette.text);
                    }
                    FaceKind::Code {
                        path,
                        start,
                        end,
                        language,
                        line_numbers,
                        ..
                    } => {
                        reference_ok = Some(
                            self.draw_source(
                                cr,
                                context,
                                path,
                                *start,
                                *end,
                                language.as_deref(),
                                *line_numbers,
                                body,
                                &line_refs_for_face(notebook, &face.id),
                                self.focused_line
                                    .borrow()
                                    .as_ref()
                                    .filter(|(focused_face, _)| focused_face == &face.id)
                                    .map(|(_, line)| *line),
                                self.code_selection_range_for(&face.id),
                                palette,
                            ),
                        );
                    }
                    FaceKind::Image { .. } | FaceKind::Pdf { .. } | FaceKind::Web { .. } => {
                        self.draw_media_cairo(cr, context, &media, body, palette);
                    }
                    FaceKind::Macro { enabled, command } => {
                        draw_macro_button(cr, context, *enabled, command, body, palette);
                    }
                }
                let _ = cr.restore();
            }

            let status = self.face_status(face, reference_ok);
            let has_jump = !source_links_for_face(notebook, &face.id).is_empty();
            draw_title_bar(cr, context, face, has_jump, status, palette);
            let weight = stroke_width(is_selected, zoom)
                .min(face.rect.width)
                .min(face.rect.height);
            let border = expand_rect(face.rect, -weight / 2.0);
            rounded_rect(cr, border, FACE_RADIUS);
            cr.set_line_width(weight);
            set_color(cr, status.border(palette, is_selected));
            let _ = cr.stroke();
            let _ = cr.restore();

            if show_body {
                self.append_media(snapshot, &media, body, pan_x, pan_y, zoom);
            }
            if is_primary {
                let handle = snapshot.append_cairo(&node_rect);
                handle.translate(pan_x, pan_y);
                handle.scale(zoom, zoom);
                draw_resize_handle(&handle, face.rect, zoom, palette);
            }
        }
    }
}
