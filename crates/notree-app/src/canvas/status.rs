use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use notree_core::{Face, FaceKind, paths};

use super::media::WebFetchState;
use super::render::Palette;
use super::{NotreeCanvas, imp};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum FaceStatus {
    #[default]
    Normal,
    Broken,
    Succeeded,
    Failed,
}

impl FaceStatus {
    fn reference(valid: bool) -> Self {
        if valid { Self::Normal } else { Self::Broken }
    }

    pub(super) fn border(self, palette: &Palette, selected: bool) -> &gdk::RGBA {
        match self {
            Self::Broken => &palette.warning,
            Self::Succeeded => &palette.success,
            Self::Failed => &palette.error,
            Self::Normal if selected => &palette.accent,
            Self::Normal => &palette.card_border,
        }
    }

    pub(super) fn label(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Broken => Some("引用失效"),
            Self::Succeeded => Some("上次执行成功"),
            Self::Failed => Some("上次执行失败"),
        }
    }
}

#[derive(Clone)]
pub struct MacroRequest {
    pub title: String,
    pub command: String,
    status: Rc<Cell<FaceStatus>>,
    canvas: glib::WeakRef<NotreeCanvas>,
}

impl MacroRequest {
    pub fn finish(&self, success: bool) {
        self.status.set(if success {
            FaceStatus::Succeeded
        } else {
            FaceStatus::Failed
        });
        if let Some(canvas) = self.canvas.upgrade() {
            canvas.queue_draw();
        }
    }
}

impl imp::NotreeCanvas {
    pub(super) fn macro_request(&self, id: String, title: String, command: String) -> MacroRequest {
        let status = self.face_states.borrow_mut().entry(id).or_default().clone();
        MacroRequest {
            title,
            command,
            status,
            canvas: self.obj().downgrade(),
        }
    }

    pub(super) fn face_status(&self, face: &Face, reference_ok: Option<bool>) -> FaceStatus {
        if matches!(face.kind, FaceKind::Note { .. }) {
            return FaceStatus::Normal;
        }
        if reference_ok.is_none()
            && let FaceKind::Web { url, .. } = &face.kind
            && matches!(
                self.web_pages.borrow().get(url),
                Some(WebFetchState::Failed(_))
            )
        {
            return FaceStatus::Broken;
        }
        let mut states = self.face_states.borrow_mut();
        if let Some(status) = states.get(&face.id) {
            if let Some(valid) = reference_ok {
                status.set(FaceStatus::reference(valid));
            }
            return status.get();
        }
        let valid = if let Some(valid) = reference_ok {
            valid
        } else {
            let path = match &face.kind {
                FaceKind::Code { path, .. }
                | FaceKind::Image { path, .. }
                | FaceKind::Pdf { path, .. }
                | FaceKind::Web {
                    snapshot: Some(path),
                    ..
                } => path,
                _ => return FaceStatus::Normal,
            };
            self.workspace_root
                .borrow()
                .as_ref()
                .and_then(|root| paths::safe_join(root, path).ok())
                .is_some_and(|file| file.is_file())
        };
        let status = FaceStatus::reference(valid);
        states.insert(face.id.clone(), Rc::new(Cell::new(status)));
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_keeps_status_colors_in_both_themes() {
        for dark in [false, true] {
            let palette = Palette::for_theme(dark);
            assert_eq!(
                FaceStatus::Normal.border(&palette, false),
                &palette.card_border
            );
            assert_eq!(FaceStatus::Normal.border(&palette, true), &palette.accent);
            for selected in [false, true] {
                assert_eq!(
                    FaceStatus::Broken.border(&palette, selected),
                    &palette.warning
                );
                assert_eq!(
                    FaceStatus::Succeeded.border(&palette, selected),
                    &palette.success
                );
                assert_eq!(
                    FaceStatus::Failed.border(&palette, selected),
                    &palette.error
                );
            }
        }
    }
}
