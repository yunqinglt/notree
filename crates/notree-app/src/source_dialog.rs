//! 从代码树或工具栏选择一个源码文件后，选取行区间并创建源码引用面。

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{Justification, Orientation, pango};
use libadwaita as adw;
use notree_core::LineNumberMode;

type AddHandler = Rc<dyn Fn(PathBuf, u32, u32, LineNumberMode)>;

/// 打开“添加源码引用面”窗口。`file` 必须是已经选定的绝对路径。
pub fn present(parent: &gtk::Window, workspace_root: &Path, file: &Path, on_add: AddHandler) {
    let file = file.to_path_buf();
    let relative = file
        .strip_prefix(workspace_root)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| file.display().to_string());

    let window = gtk::Window::builder()
        .title("添加源码引用面")
        .default_width(980)
        .default_height(720)
        .modal(true)
        .transient_for(parent)
        .build();

    let header = gtk::HeaderBar::new();
    let cancel = gtk::Button::with_label("取消");
    cancel.add_css_class("flat");
    let add = gtk::Button::with_label("添加面");
    add.add_css_class("suggested-action");
    header.pack_start(&cancel);
    header.pack_end(&add);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);

    let content = gtk::Box::new(Orientation::Vertical, 12);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(18);
    content.set_margin_end(18);

    let path_label = gtk::Label::new(Some(&relative));
    path_label.set_xalign(0.0);
    path_label.set_ellipsize(pango::EllipsizeMode::Middle);
    path_label.set_tooltip_text(Some(&file.display().to_string()));
    path_label.add_css_class("title-4");
    content.append(&path_label);

    let source = match std::fs::read_to_string(&file) {
        Ok(source) => source,
        Err(error) => {
            let label = gtk::Label::new(Some(&format!("无法读取文件：{error}")));
            label.set_xalign(0.0);
            label.set_wrap(true);
            label.add_css_class("error");
            content.append(&label);
            add.set_sensitive(false);
            toolbar.set_content(Some(&content));
            window.set_child(Some(&toolbar));
            cancel.connect_clicked({
                let window = window.clone();
                move |_| window.close()
            });
            window.present();
            return;
        }
    };

    let display_source = source.strip_suffix('\n').unwrap_or(&source).to_string();
    let total_lines = display_source.lines().count().max(1) as u32;

    let range_row = gtk::Box::new(Orientation::Horizontal, 10);
    let from_label = gtk::Label::new(Some("From"));
    from_label.add_css_class("dim-label");
    range_row.append(&from_label);

    let from_spin = gtk::SpinButton::with_range(1.0, total_lines as f64, 1.0);
    from_spin.set_numeric(true);
    from_spin.set_value(1.0);
    from_spin.set_width_chars(7);
    range_row.append(&from_spin);

    let to_label = gtk::Label::new(Some("To"));
    to_label.add_css_class("dim-label");
    range_row.append(&to_label);

    let to_spin = gtk::SpinButton::with_range(1.0, total_lines as f64, 1.0);
    to_spin.set_numeric(true);
    to_spin.set_value(total_lines as f64);
    to_spin.set_width_chars(7);
    range_row.append(&to_spin);

    let relative = gtk::Switch::new();
    relative.set_active(false);
    relative.set_valign(gtk::Align::Center);
    let relative_label = gtk::Label::new(Some("相对行号（从区间首行显示 1）"));
    relative_label.add_css_class("dim-label");
    range_row.append(&relative);
    range_row.append(&relative_label);

    let spacer = gtk::Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    range_row.append(&spacer);
    content.append(&range_row);

    let preview = gtk::Box::new(Orientation::Horizontal, 0);
    preview.set_vexpand(true);

    let number_view = gtk::TextView::new();
    number_view.set_editable(false);
    number_view.set_cursor_visible(false);
    number_view.set_monospace(true);
    number_view.set_justification(Justification::Right);
    number_view.set_left_margin(8);
    number_view.set_right_margin(8);
    number_view.set_top_margin(8);
    number_view.set_bottom_margin(8);
    number_view.set_can_focus(false);
    let digits = total_lines.to_string().len() as i32 + 2;
    number_view.set_size_request(digits * 9 + 16, -1);
    let numbers = (1..=total_lines)
        .map(|line| line.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    number_view.buffer().set_text(&numbers);

    let number_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::External)
        .min_content_height(1)
        .child(&number_view)
        .build();
    number_scroller.add_css_class("dim-label");
    preview.append(&number_scroller);

    let code_view = gtk::TextView::new();
    code_view.set_editable(false);
    code_view.set_monospace(true);
    code_view.set_wrap_mode(gtk::WrapMode::None);
    code_view.set_left_margin(10);
    code_view.set_right_margin(12);
    code_view.set_top_margin(8);
    code_view.set_bottom_margin(8);
    code_view.set_accepts_tab(false);
    code_view.buffer().set_text(&display_source);

    let code_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Automatic)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .child(&code_view)
        .build();
    code_scroller.set_hexpand(true);
    code_scroller.set_vexpand(true);
    code_scroller.add_css_class("frame");
    code_scroller.add_css_class("view");
    number_scroller.set_vadjustment(Some(&code_scroller.vadjustment()));
    preview.append(&code_scroller);
    content.append(&preview);

    let help = gtk::Label::new(Some(
        "在预览中拖动选择代码行，或手动填写 From / To；链接锚点始终使用文件绝对行号。",
    ));
    help.set_xalign(0.0);
    help.set_wrap(true);
    help.add_css_class("dim-label");
    content.append(&help);

    toolbar.set_content(Some(&content));
    window.set_child(Some(&toolbar));

    let updating = Rc::new(Cell::new(false));

    // 鼠标选行 → 同步 From / To。
    {
        let updating = updating.clone();
        let from_spin = from_spin.clone();
        let to_spin = to_spin.clone();
        code_view
            .buffer()
            .connect_mark_set(move |buffer, _iter, _mark| {
                if updating.get() {
                    return;
                }
                let Some((start, end)) = buffer.selection_bounds() else {
                    return;
                };
                let mut first = start.line() + 1;
                let mut last = end.line() + 1;
                if end.line_offset() == 0 && last > first {
                    last -= 1;
                }
                first = first.clamp(1, total_lines as i32);
                last = last.clamp(first, total_lines as i32);
                updating.set(true);
                from_spin.set_value(first as f64);
                to_spin.set_value(last as f64);
                updating.set(false);
            });
    }

    // From / To → 在预览中高亮所选行。
    let apply_selection: Rc<dyn Fn()> = {
        let updating = updating.clone();
        let buffer = code_view.buffer();
        let view = code_view.clone();
        let from_spin = from_spin.clone();
        let to_spin = to_spin.clone();
        Rc::new(move || {
            if updating.get() {
                return;
            }
            let mut first = from_spin.value() as i32;
            let mut last = to_spin.value() as i32;
            first = first.clamp(1, total_lines as i32);
            last = last.clamp(1, total_lines as i32);
            if first > last {
                std::mem::swap(&mut first, &mut last);
            }
            let Some(start) = buffer.iter_at_line(first - 1) else {
                return;
            };
            let Some(mut end) = buffer.iter_at_line(last - 1) else {
                return;
            };
            end.forward_to_line_end();
            updating.set(true);
            from_spin.set_value(first as f64);
            to_spin.set_value(last as f64);
            buffer.select_range(&start, &end);
            let mut scroll_to = start;
            view.scroll_to_iter(&mut scroll_to, 0.08, false, 0.0, 0.0);
            updating.set(false);
        })
    };
    {
        let apply_selection = apply_selection.clone();
        from_spin.connect_value_changed(move |_| apply_selection());
    }
    {
        let apply_selection = apply_selection.clone();
        to_spin.connect_value_changed(move |_| apply_selection());
    }

    {
        let window = window.clone();
        cancel.connect_clicked(move |_| window.close());
    }
    {
        let window = window.clone();
        let on_add = on_add.clone();
        let file = file.clone();
        add.connect_clicked(move |_| {
            let from = from_spin.value() as u32;
            let to = to_spin.value() as u32;
            let mode = if relative.is_active() {
                LineNumberMode::Relative
            } else {
                LineNumberMode::Absolute
            };
            on_add(file.clone(), from.min(to), from.max(to), mode);
            window.close();
        });
    }

    window.present();
    apply_selection();
}
