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
const DEFAULT_FONT_SIZE: f32 = 9.5;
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
pub struct Settings {
    pub hardware_acceleration: bool,
    pub code_font_family: String,
    pub code_font_size: f32,
    pub color_scheme: ColorScheme,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            hardware_acceleration: DEFAULT_HARDWARE_ACCELERATION,
            code_font_family: DEFAULT_FONT_FAMILY.to_string(),
            code_font_size: DEFAULT_FONT_SIZE,
            color_scheme: ColorScheme::System,
        }
    }
}

thread_local! {
    static CURRENT: RefCell<Settings> = RefCell::new(Settings::default());
}

pub fn initialize() {
    let settings = load();
    if !settings.hardware_acceleration {
        // GSK 在 GTK 初始化时选择渲染器；必须在创建 Application 之前设置。
        // 这里仍运行在单线程启动阶段。
        unsafe {
            std::env::set_var("GSK_RENDERER", "cairo");
        }
    }
    CURRENT.with(|current| *current.borrow_mut() = settings);
}

pub fn current() -> Settings {
    CURRENT.with(|current| current.borrow().clone())
}

pub fn apply_color_scheme() {
    let scheme = current().color_scheme;
    adw::StyleManager::default().set_color_scheme(scheme.to_adw());
}

pub fn code_font_description() -> pango::FontDescription {
    let settings = current();
    let mut description = pango::FontDescription::new();
    description.set_family(&settings.code_font_family);
    description.set_size((settings.code_font_size * pango::SCALE as f32) as i32);
    description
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
    let code_font_family = value
        .get("code_font_family")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|family| !family.is_empty())
        .unwrap_or(DEFAULT_FONT_FAMILY)
        .to_string();
    let code_font_size = value
        .get("code_font_size")
        .and_then(Value::as_f64)
        .map(|size| size as f32)
        .filter(|size| (5.0..=32.0).contains(size))
        .unwrap_or(DEFAULT_FONT_SIZE);
    let color_scheme = value
        .get("color_scheme")
        .and_then(Value::as_str)
        .map(ColorScheme::parse)
        .unwrap_or(ColorScheme::System);

    Settings {
        hardware_acceleration,
        code_font_family,
        code_font_size,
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
        "code_font_family": settings.code_font_family,
        "code_font_size": settings.code_font_size,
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

fn font_label(family: &str, size: f32) -> String {
    if size.fract() == 0.0 {
        format!("{family} {}", size as i32)
    } else {
        format!("{family} {size}")
    }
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
            apply_color_scheme();
            if let Err(error) = update(settings) {
                eprintln!("保存配色设置失败：{error}");
            }
            on_changed();
        });
    }
    appearance.add(&dark_row);

    let font_row = adw::ActionRow::new();
    font_row.set_title("代码字体");
    font_row.set_subtitle("源码面使用的字体；更改后画布立即重排");
    let font_button = gtk::Button::with_label(&font_label(
        &settings.code_font_family,
        settings.code_font_size,
    ));
    font_button.set_valign(gtk::Align::Center);
    font_button.set_tooltip_text(Some("选择代码字体与字号"));
    font_row.add_suffix(&font_button);
    {
        let on_changed = on_changed.clone();
        let window = window.clone();
        font_button.connect_clicked(move |button| {
            let mut initial = pango::FontDescription::new();
            let settings = current();
            initial.set_family(&settings.code_font_family);
            initial.set_size((settings.code_font_size * pango::SCALE as f32) as i32);

            let dialog = Rc::new(gtk::FontDialog::new());
            let dialog_for_callback = dialog.clone();
            let button = button.clone();
            let on_changed = on_changed.clone();
            dialog.choose_font(
                Some(&window),
                Some(&initial),
                None::<&gtk::gio::Cancellable>,
                move |result| {
                    let _dialog = dialog_for_callback;
                    let Ok(description) = result else {
                        return;
                    };
                    let family = description
                        .family()
                        .map(|family| family.to_string())
                        .unwrap_or_else(|| DEFAULT_FONT_FAMILY.to_string());
                    let size = description.size() as f32 / pango::SCALE as f32;
                    if !(5.0..=32.0).contains(&size) {
                        return;
                    }
                    let mut settings = current();
                    settings.code_font_family = family;
                    settings.code_font_size = size;
                    button.set_label(&font_label(
                        &settings.code_font_family,
                        settings.code_font_size,
                    ));
                    if let Err(error) = update(settings) {
                        eprintln!("保存字体设置失败：{error}");
                    }
                    on_changed();
                },
            );
        });
    }
    appearance.add(&font_row);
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
