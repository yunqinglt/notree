//! Git 管理器：查看状态，暂存全部更改并提交。

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{Orientation, pango};
use notree_core::git;

pub fn present(
    parent: &gtk::Window,
    root: PathBuf,
    ensure_saved: Rc<dyn Fn() -> bool>,
    on_changed: Rc<dyn Fn()>,
    slot: Rc<RefCell<Option<gtk::Window>>>,
) {
    if let Some(window) = slot.borrow_mut().take() {
        window.destroy();
    }

    let window = gtk::Window::builder()
        .title("Notree · Git")
        .default_width(620)
        .default_height(580)
        .transient_for(parent)
        .modal(true)
        .build();
    *slot.borrow_mut() = Some(window.clone());

    let header = gtk::HeaderBar::new();
    let title = gtk::Label::new(Some("Git"));
    title.add_css_class("heading");
    header.set_title_widget(Some(&title));
    window.set_titlebar(Some(&header));

    let content = gtk::Box::new(Orientation::Vertical, 12);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);

    let summary_row = gtk::Box::new(Orientation::Horizontal, 10);
    let branch_label = gtk::Label::new(Some("读取中…"));
    branch_label.set_xalign(0.0);
    branch_label.add_css_class("heading");
    summary_row.append(&branch_label);

    let status_label = gtk::Label::new(None);
    status_label.set_xalign(0.0);
    status_label.add_css_class("dim-label");
    summary_row.append(&status_label);

    let spacer = gtk::Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    summary_row.append(&spacer);

    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_tooltip_text(Some("刷新 Git 状态"));
    refresh.add_css_class("flat");
    summary_row.append(&refresh);
    content.append(&summary_row);

    let changes_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::Automatic)
        .min_content_height(300)
        .build();
    let changes_list = gtk::ListBox::new();
    changes_list.add_css_class("boxed-list");
    changes_list.set_selection_mode(gtk::SelectionMode::None);
    changes_scroller.set_child(Some(&changes_list));
    content.append(&changes_scroller);

    let commit_label = gtk::Label::new(Some("提交信息"));
    commit_label.set_xalign(0.0);
    commit_label.add_css_class("dim-label");
    content.append(&commit_label);

    let message_entry = gtk::Entry::new();
    message_entry.set_placeholder_text(Some("描述这次更改…"));
    content.append(&message_entry);

    let commit_button = gtk::Button::with_label("暂存并提交全部更改");
    commit_button.add_css_class("suggested-action");
    commit_button.set_sensitive(false);
    content.append(&commit_button);

    let feedback = gtk::Label::new(None);
    feedback.set_xalign(0.0);
    feedback.set_wrap(true);
    feedback.add_css_class("dim-label");
    content.append(&feedback);

    window.set_child(Some(&content));

    let has_changes = Rc::new(Cell::new(false));

    let update_commit_sensitivity = {
        let message_entry = message_entry.clone();
        let commit_button = commit_button.clone();
        let has_changes = has_changes.clone();
        Rc::new(move || {
            commit_button
                .set_sensitive(has_changes.get() && !message_entry.text().trim().is_empty());
        })
    };

    let refresh_status: Rc<dyn Fn()> = {
        let root = root.clone();
        let branch_label = branch_label.clone();
        let status_label = status_label.clone();
        let changes_list = changes_list.clone();
        let feedback = feedback.clone();
        let has_changes = has_changes.clone();
        let update_commit_sensitivity = update_commit_sensitivity.clone();

        Rc::new(move || {
            clear_list(&changes_list);
            match git::status(&root) {
                Ok(status) => {
                    branch_label.set_text(&format!("分支 {}", status.branch));
                    if status.is_clean() {
                        status_label.set_text("工作区干净");
                    } else {
                        status_label.set_text(&format!("{} 个更改", status.entries.len()));
                    }
                    has_changes.set(!status.is_clean());
                    feedback.set_text("");

                    if status.is_clean() {
                        let row = gtk::ListBoxRow::new();
                        let label = gtk::Label::new(Some("没有未提交的更改"));
                        label.set_xalign(0.0);
                        label.set_margin_top(10);
                        label.set_margin_bottom(10);
                        label.set_margin_start(10);
                        label.set_margin_end(10);
                        label.add_css_class("dim-label");
                        row.set_child(Some(&label));
                        changes_list.append(&row);
                    } else {
                        for entry in status.entries {
                            let row = gtk::ListBoxRow::new();
                            row.set_activatable(false);
                            let line = gtk::Box::new(Orientation::Horizontal, 10);
                            line.set_margin_top(8);
                            line.set_margin_bottom(8);
                            line.set_margin_start(10);
                            line.set_margin_end(10);

                            let code = gtk::Label::new(Some(entry.status.trim()));
                            code.set_width_chars(3);
                            code.set_xalign(0.0);
                            code.add_css_class("dim-label");
                            line.append(&code);

                            let path = gtk::Label::new(Some(&entry.path));
                            path.set_xalign(0.0);
                            path.set_ellipsize(pango::EllipsizeMode::Middle);
                            path.set_hexpand(true);
                            path.set_tooltip_text(Some(&entry.path));
                            line.append(&path);

                            row.set_child(Some(&line));
                            changes_list.append(&row);
                        }
                    }
                    update_commit_sensitivity();
                }
                Err(error) => {
                    branch_label.set_text("Git");
                    status_label.set_text("不可用");
                    has_changes.set(false);
                    let row = gtk::ListBoxRow::new();
                    let label = gtk::Label::new(Some(&format!("无法读取 Git 状态：{error}")));
                    label.set_xalign(0.0);
                    label.set_wrap(true);
                    label.set_margin_top(10);
                    label.set_margin_bottom(10);
                    label.set_margin_start(10);
                    label.set_margin_end(10);
                    row.set_child(Some(&label));
                    changes_list.append(&row);
                    feedback.set_text("");
                    update_commit_sensitivity();
                }
            }
        })
    };

    {
        let refresh_status = refresh_status.clone();
        refresh.connect_clicked(move |_| refresh_status());
    }
    {
        let update_commit_sensitivity = update_commit_sensitivity.clone();
        message_entry.connect_changed(move |_| update_commit_sensitivity());
    }

    {
        let root = root.clone();
        let message_entry = message_entry.clone();
        let feedback = feedback.clone();
        let commit_button = commit_button.clone();
        let button_for_commit = commit_button.clone();
        let refresh_status = refresh_status.clone();
        let update_commit_sensitivity = update_commit_sensitivity.clone();

        commit_button.connect_clicked(move |_| {
            let message = message_entry.text().trim().to_string();
            if message.is_empty() {
                feedback.set_text("请填写提交信息");
                return;
            }
            if !ensure_saved() {
                feedback.set_text("当前笔记本尚未保存，取消提交");
                return;
            }

            button_for_commit.set_sensitive(false);
            match git::commit_all(&root, &message) {
                Ok(()) => {
                    message_entry.set_text("");
                    feedback.set_text("已提交");
                    refresh_status();
                    on_changed();
                }
                Err(error) => {
                    feedback.set_text(&format!("提交失败：{error}"));
                }
            }
            update_commit_sensitivity();
        });

        let slot = slot.clone();
        window.connect_destroy(move |_| {
            *slot.borrow_mut() = None;
        });
    }

    refresh_status();
    window.present();
}

fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}
