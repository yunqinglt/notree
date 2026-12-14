//! 应用配置：保存在 `$XDG_CONFIG_HOME/notree/settings.json`。
//!
//! 这里刻意不依赖 dconf：配置文件随用户目录迁移、可读可备份，也便于未来扩展。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::{Value, json};

const DEFAULT_FONT_FAMILY: &str = "Monospace";
const DEFAULT_CODE_SIZE: f32 = 9.5;
const DEFAULT_NOTE_SIZE: f32 = 11.0;
const DEFAULT_HARDWARE_ACCELERATION: bool = true;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorScheme {
    System,
    Light,
    Dark,
}

impl ColorScheme {
    fn as_str(self) -> &'static str {
        match self {
            ColorScheme::System => "system",
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "light" => ColorScheme::Light,
            "dark" => ColorScheme::Dark,
            _ => ColorScheme::System,
        }
    }

    fn to_adw(self) -> adw::ColorScheme {
        match self {
            ColorScheme::System => adw::ColorScheme::Default,
            ColorScheme::Light => adw::ColorScheme::ForceLight,
            ColorScheme::Dark => adw::ColorScheme::ForceDark,
        }
    }
}

#[derive(Debug, Clone)]
struct TextFont {
    family: String,
    size: f32,
}

impl TextFont {
    fn monospace(size: f32) -> Self {
        Self {
            family: DEFAULT_FONT_FAMILY.to_string(),
            size,
        }
    }

    fn read(value: &Value, prefix: &str, default_size: f32) -> Self {
        let family = value
            .get(format!("{prefix}_font_family"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|family| !family.is_empty() && !family.chars().any(char::is_control))
            .unwrap_or(DEFAULT_FONT_FAMILY)
            .to_string();
        let size = value
            .get(format!("{prefix}_font_size"))
            .and_then(Value::as_f64)
            .map(|size| size as f32)
            .filter(|size| (5.0..=32.0).contains(size))
            .unwrap_or(default_size);
        Self { family, size }
    }

    fn description(&self) -> pango::FontDescription {
        let mut description = pango::FontDescription::new();
        description.set_family(&self.family);
        description.set_size((self.size * pango::SCALE as f32) as i32);
        description
    }

    fn css(&self) -> String {
        let family = self.family.replace('\\', "\\\\").replace('"', "\\\"");
        format!(
            "font-family: \"{family}\", monospace; font-size: {}pt;",
            self.size
        )
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub hardware_acceleration: bool,
    code_font: TextFont,
    note_font: TextFont,
    pub color_scheme: ColorScheme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hardware_acceleration: DEFAULT_HARDWARE_ACCELERATION,
            code_font: TextFont::monospace(DEFAULT_CODE_SIZE),
            note_font: TextFont::monospace(DEFAULT_NOTE_SIZE),
            color_scheme: ColorScheme::System,
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Settings> = RefCell::new(Settings::default());
    static FONT_CSS: gtk::CssProvider = gtk::CssProvider::new();
}

pub fn initialize() {
    let settings = load();
    if !settings.hardware_acceleration {
        // GSK 在 GTK 初始化时选择渲染器；必须在创建 Application 之前设置。
        // 这里仍运行在单线程启动阶段。
        unsafe {
            std::env::set_var("GSK_RENDERER", "cairo");
        }
    } else if std::env::var_os("GSK_RENDERER").is_none() && nvidia_prime_offload() {
        // prime-run 同时设置了 GLX 与 Vulkan 的 NVIDIA offload 变量。
        // 在无法直接扫描输出的 NVIDIA 计算卡（或被 X11 GLX 离屏路径影响的
        // 混合显卡环境）上，GSK 的 OpenGL 渲染器会创建窗口但无法呈现；
        // Vulkan 的 PRIME 路径可以正常显示。尊重用户显式设置的 GSK_RENDERER。
        unsafe {
            std::env::set_var("GSK_RENDERER", "vulkan");
        }
        eprintln!("检测到 NVIDIA PRIME offload，使用 Vulkan 渲染器");
    }
    CURRENT.with(|current| *current.borrow_mut() = settings);
}

fn nvidia_prime_offload() -> bool {
    let flag = |name: &str| std::env::var(name).ok();
    flag("__NV_PRIME_RENDER_OFFLOAD").as_deref() == Some("1")
        || flag("__GLX_VENDOR_LIBRARY_NAME")
            .is_some_and(|value| value.eq_ignore_ascii_case("nvidia"))
        || flag("__VK_LAYER_NV_optimus").as_deref() == Some("NVIDIA_only")
}

pub fn current() -> Settings {
    CURRENT.with(|current| current.borrow().clone())
}

pub fn apply_color_scheme() {
    let scheme = current().color_scheme;
    adw::StyleManager::default().set_color_scheme(scheme.to_adw());
}

pub fn code_font_description() -> pango::FontDescription {
    CURRENT.with(|settings| settings.borrow().code_font.description())
}

pub fn note_font_description() -> pango::FontDescription {
    CURRENT.with(|settings| settings.borrow().note_font.description())
}

pub fn install_font_styles() {
    FONT_CSS.with(|provider| {
        gtk::style_context_add_provider_for_display(
            &gtk::gdk::Display::default().expect("GTK 初始化后应有显示器"),
            provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    });
    refresh_font_styles();
}

fn refresh_font_styles() {
    let settings = current();
    FONT_CSS.with(|provider| {
        provider.load_from_string(&format!(
            "textview.notree-note {{ {} }} textview.notree-code {{ {} }}",
            settings.note_font.css(),
            settings.code_font.css(),
        ));
    });
}

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|home| home.join(".config"))
        })
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("notree").join("settings.json")
}

fn load() -> Settings {
    let path = config_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Settings::default();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        eprintln!("配置文件 {} 不是合法 JSON，使用默认设置", path.display());
        return Settings::default();
    };

    let hardware_acceleration = value
        .get("hardware_acceleration")
        .and_then(Value::as_bool)
        .unwrap_or(DEFAULT_HARDWARE_ACCELERATION);
    let color_scheme = value
        .get("color_scheme")
        .and_then(Value::as_str)
        .map(ColorScheme::parse)
        .unwrap_or(ColorScheme::System);

    Settings {
        hardware_acceleration,
        code_font: TextFont::read(&value, "code", DEFAULT_CODE_SIZE),
        note_font: TextFont::read(&value, "note", DEFAULT_NOTE_SIZE),
        color_scheme,
    }
}

fn save(settings: &Settings) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("无法创建配置目录 {}：{error}", parent.display()))?;
    }
    let value = json!({
        "hardware_acceleration": settings.hardware_acceleration,
        "code_font_family": settings.code_font.family,
        "code_font_size": settings.code_font.size,
        "note_font_family": settings.note_font.family,
        "note_font_size": settings.note_font.size,
        "color_scheme": settings.color_scheme.as_str(),
    });
    let text =
        serde_json::to_string_pretty(&value).map_err(|error| format!("无法序列化配置：{error}"))?;
    let temporary = path.with_file_name("settings.json.tmp");
    std::fs::write(&temporary, text)
        .map_err(|error| format!("无法写入 {}：{error}", temporary.display()))?;
    std::fs::rename(&temporary, &path)
        .map_err(|error| format!("无法替换 {}：{error}", path.display()))?;
    Ok(())
}

fn update(settings: Settings) -> Result<(), String> {
    CURRENT.with(|current| *current.borrow_mut() = settings.clone());
    save(&settings)
}

#[derive(Clone, Copy)]
enum FontTarget {
    Note,
    Code,
}

fn font_row(target: FontTarget, on_changed: Rc<dyn Fn()>) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    let dialog = gtk::FontDialog::new();
    let initial = match target {
        FontTarget::Note => {
            row.set_title("笔记字体");
            row.set_subtitle("Markdown 预览与编辑器使用的等宽字体和字号");
            dialog.set_filter(Some(&gtk::CustomFilter::new(|item| {
                if let Some(family) = item.downcast_ref::<pango::FontFamily>() {
                    family.is_monospace()
                } else {
                    item.downcast_ref::<pango::FontFace>()
                        .is_some_and(|face| face.family().is_monospace())
                }
            })));
            note_font_description()
        }
        FontTarget::Code => {
            row.set_title("代码字体");
            row.set_subtitle("源码面和宏脚本预览、编辑使用的字体和字号");
            code_font_description()
        }
    };
    let button = gtk::FontDialogButton::new(Some(dialog));
    button.set_valign(gtk::Align::Center);
    button.set_level(gtk::FontLevel::Font);
    button.set_font_desc(&initial);
    button.connect_font_desc_notify(move |button| {
        let Some(description) = button.font_desc() else {
            return;
        };
        let Some(family) = description.family() else {
            return;
        };
        let mut settings = current();
        let font = match target {
            FontTarget::Note => &mut settings.note_font,
            FontTarget::Code => &mut settings.code_font,
        };
        let size = description.size() as f32 / pango::SCALE as f32;
        if !(5.0..=32.0).contains(&size) {
            button.set_font_desc(&font.description());
            return;
        }
        font.family = family.to_string();
        font.size = size;
        if let Err(error) = update(settings) {
            eprintln!("保存字体设置失败：{error}");
        }
        refresh_font_styles();
        on_changed();
    });
    row.add_suffix(&button);
    row.set_activatable_widget(Some(&button));
    row
}

/// 标题栏右侧的“设置”窗口。
pub fn present(parent: &gtk::Window, on_changed: Rc<dyn Fn()>) {
    let settings = current();
    let window = adw::PreferencesWindow::builder()
        .transient_for(parent)
        .modal(true)
        .title("设置")
        .default_width(640)
        .default_height(560)
        .build();

    let page = adw::PreferencesPage::new();
    let appearance = adw::PreferencesGroup::new();
    appearance.set_title("外观");

    let dark_row = adw::ComboRow::new();
    dark_row.set_title("配色");
    dark_row.set_subtitle("跟随系统，或强制使用浅色 / 深色");
    let themes = gtk::StringList::new(&["跟随系统", "浅色", "深色"]);
    dark_row.set_model(Some(&themes));
    dark_row.set_selected(match settings.color_scheme {
        ColorScheme::System => 0,
        ColorScheme::Light => 1,
        ColorScheme::Dark => 2,
    });
    {
        let on_changed = on_changed.clone();
        dark_row.connect_selected_notify(move |row| {
            let mut settings = current();
            settings.color_scheme = match row.selected() {
                1 => ColorScheme::Light,
                2 => ColorScheme::Dark,
                _ => ColorScheme::System,
            };
            if let Err(error) = update(settings) {
                eprintln!("保存配色设置失败：{error}");
            }
            apply_color_scheme();
            on_changed();
        });
    }
    appearance.add(&dark_row);

    appearance.add(&font_row(FontTarget::Note, on_changed.clone()));
    appearance.add(&font_row(FontTarget::Code, on_changed.clone()));
    page.add(&appearance);

    let performance = adw::PreferencesGroup::new();
    performance.set_title("性能");
    let hardware_row = adw::SwitchRow::new();
    hardware_row.set_title("硬件加速");
    hardware_row.set_subtitle("使用 GSK 的 GL/Vulkan 渲染；关闭后以 Cairo 软件渲染。重启后生效。");
    hardware_row.set_active(settings.hardware_acceleration);
    {
        let on_changed = on_changed.clone();
        hardware_row.connect_active_notify(move |row| {
            let mut settings = current();
            settings.hardware_acceleration = row.is_active();
            if let Err(error) = update(settings) {
                eprintln!("保存硬件加速设置失败：{error}");
            }
            on_changed();
        });
    }
    performance.add(&hardware_row);
    page.add(&performance);

    let about = adw::PreferencesGroup::new();
    about.set_title("存储");
    let path_row = adw::ActionRow::new();
    path_row.set_title("配置文件");
    path_row.set_subtitle(config_path().to_string_lossy().into_owned().as_str());
    about.add(&path_row);
    page.add(&about);

    window.add(&page);
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_code_font_does_not_override_note_defaults() {
        let value = json!({"code_font_family": "Fira Code", "code_font_size": 14});
        let code = TextFont::read(&value, "code", DEFAULT_CODE_SIZE);
        let note = TextFont::read(&value, "note", DEFAULT_NOTE_SIZE);
        assert_eq!(code.family, "Fira Code");
        assert_eq!(code.size, 14.0);
        assert_eq!(note.family, "Monospace");
        assert_eq!(note.size, DEFAULT_NOTE_SIZE);
    }
}
