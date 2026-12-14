use gtk::prelude::*;
use gtk::subclass::prelude::*;
use notree_core::{Face, FaceKind, Point, xml};

use super::geometry::unique_id;
use super::{NotreeCanvas, SceneSelection};

impl NotreeCanvas {
    fn faces_for_copy(&self) -> Vec<Face> {
        let notebook = self.imp().notebook.borrow().clone();
        let Some(notebook) = notebook else {
            return Vec::new();
        };
        let marquee = self.imp().marquee_selected.borrow().clone();
        if !marquee.is_empty() {
            return notebook
                .faces
                .iter()
                .filter(|face| marquee.iter().any(|id| id == &face.id))
                .cloned()
                .collect();
        }
        self.selected_face().into_iter().collect()
    }

    pub fn selected_face_count(&self) -> usize {
        self.faces_for_copy().len()
    }

    pub fn selected_face_fragment(&self) -> Option<String> {
        let faces = self.faces_for_copy();
        match faces.len() {
            0 => None,
            1 => xml::face_fragment(&faces[0]).ok(),
            _ => xml::faces_fragment(&faces).ok(),
        }
    }

    pub fn copy_selected(&self) -> bool {
        let Some(fragment) = self.selected_face_fragment() else {
            return false;
        };
        self.display().clipboard().set_text(&fragment);
        true
    }

    /// 复制源码面的整段代码，或当前拖选的行；供标题栏复制按钮使用。
    pub fn copy_code_face(&self, face_id: &str) -> bool {
        let selection = self
            .imp()
            .code_selection
            .borrow()
            .clone()
            .filter(|selection| selection.face_id == face_id)
            .map(|selection| (selection.start_line, selection.end_line));
        let Some(notebook) = self.imp().notebook.borrow().clone() else {
            return false;
        };
        let Some(face) = notebook.face(face_id).cloned() else {
            return false;
        };
        let FaceKind::Code {
            path, start, end, ..
        } = &face.kind
        else {
            return false;
        };
        let Ok(slice) = self.imp().code_slice(path, *start, *end) else {
            return false;
        };
        let lines: Vec<&str> = slice.text.lines().collect();
        let first_absolute = slice.first_line;
        let last_absolute = slice.first_line + lines.len().saturating_sub(1) as u32;
        let (from, to) = selection
            .map(|(a, b)| (a.min(b), a.max(b)))
            .unwrap_or((first_absolute, last_absolute));
        let from = from.max(first_absolute);
        let to = to.min(last_absolute);
        if from > to {
            return false;
        }
        let start_index = (from - first_absolute) as usize;
        let end_index = (to - first_absolute) as usize;
        if start_index >= lines.len() || end_index >= lines.len() {
            return false;
        }
        let mut text = lines[start_index..=end_index].join("\n");
        text.push('\n');
        self.display().clipboard().set_text(&text);
        let count = end_index - start_index + 1;
        self.notify_status(&format!("已复制 {count} 行源码"));
        true
    }

    /// 优先复制源码拖选，否则复制当前选中的面 XML。
    pub fn copy_code_selection(&self) -> Option<usize> {
        let selection = self.imp().code_selection.borrow().clone()?;
        let from = selection.start_line.min(selection.end_line);
        let to = selection.start_line.max(selection.end_line);
        let notebook = self.imp().notebook.borrow().clone()?;
        let face = notebook.face(&selection.face_id)?;
        let FaceKind::Code {
            path, start, end, ..
        } = &face.kind
        else {
            return None;
        };
        let slice = self.imp().code_slice(path, *start, *end).ok()?;
        let lines: Vec<&str> = slice.text.lines().collect();
        let first = slice.first_line;
        let last = slice.first_line + lines.len().saturating_sub(1) as u32;
        let from = from.max(first);
        let to = to.min(last);
        if from > to {
            return None;
        }
        let start_index = (from - first) as usize;
        let end_index = (to - first) as usize;
        if start_index >= lines.len() || end_index >= lines.len() {
            return None;
        }
        let mut text = lines[start_index..=end_index].join("\n");
        text.push('\n');
        self.display().clipboard().set_text(&text);
        Some(end_index - start_index + 1)
    }

    pub fn duplicate_selected(&self) -> Option<String> {
        let faces = self.faces_for_copy();
        if faces.is_empty() {
            return None;
        }

        self.push_undo_checkpoint();
        let mut new_ids = Vec::new();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            for mut face in faces {
                let id = unique_id(notebook, "f");
                face.id = id.clone();
                face.rect.x += 24.0;
                face.rect.y += 24.0;
                notebook.faces.push(face);
                new_ids.push(id);
            }
        }

        self.imp().highlight_cache.borrow_mut().clear();
        if new_ids.len() == 1 {
            self.set_selected(Some(SceneSelection::Face(new_ids[0].clone())));
        } else {
            *self.imp().selected.borrow_mut() = None;
            *self.imp().marquee_selected.borrow_mut() = new_ids.clone();
            *self.imp().marquee_rect.borrow_mut() = None;
            self.imp().notify_selection();
        }
        self.imp().mark_dirty();
        self.queue_draw();
        new_ids.into_iter().next()
    }

    /// 解析 XML 片段并以鼠标位置为中心粘贴，返回粘贴的面数。
    pub fn paste_fragment(&self, fragment: &str) -> Result<usize, String> {
        let faces = xml::parse_face_fragment(fragment).map_err(|error| error.to_string())?;
        let notebook_probe = self.imp().notebook.borrow().clone();
        if notebook_probe.is_none() {
            return Err("还没有打开的笔记本".to_string());
        }
        let (pointer_x, pointer_y) = self.imp().pointer.get();
        let width = self.width() as f64;
        let height = self.height() as f64;
        let anchor = if self.imp().pointer_valid.get()
            && width > 1.0
            && height > 1.0
            && pointer_x >= 0.0
            && pointer_x <= width
            && pointer_y >= 0.0
            && pointer_y <= height
        {
            self.to_scene(pointer_x, pointer_y)
        } else {
            self.viewport_center()
        };
        let min_x = faces
            .iter()
            .map(|face| face.rect.x)
            .fold(f64::INFINITY, f64::min);
        let min_y = faces
            .iter()
            .map(|face| face.rect.y)
            .fold(f64::INFINITY, f64::min);
        let max_x = faces
            .iter()
            .map(|face| face.rect.right())
            .fold(f64::NEG_INFINITY, f64::max);
        let max_y = faces
            .iter()
            .map(|face| face.rect.bottom())
            .fold(f64::NEG_INFINITY, f64::max);
        let group_center = Point::new((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
        let dx = anchor.x - group_center.x;
        let dy = anchor.y - group_center.y;

        self.push_undo_checkpoint();
        let mut new_ids = Vec::new();
        let pasted = faces.len();
        if let Some(notebook) = self.imp().notebook.borrow_mut().as_mut() {
            for mut face in faces {
                let id = unique_id(notebook, "f");
                face.id = id.clone();
                face.rect.x += dx;
                face.rect.y += dy;
                notebook.faces.push(face);
                new_ids.push(id);
            }
        }

        if !new_ids.is_empty() {
            self.imp().highlight_cache.borrow_mut().clear();
            if new_ids.len() == 1 {
                self.set_selected(Some(SceneSelection::Face(new_ids[0].clone())));
            } else {
                *self.imp().selected.borrow_mut() = None;
                *self.imp().marquee_selected.borrow_mut() = new_ids;
                *self.imp().marquee_rect.borrow_mut() = None;
                self.imp().notify_selection();
            }
            self.imp().mark_dirty();
            self.queue_draw();
            self.notify_status(&format!("已粘贴 {pasted} 个面到鼠标位置"));
        }
        Ok(pasted)
    }
}
