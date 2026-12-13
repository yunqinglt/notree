# Notree

> 以代码仓库为根、以无限画布为表达层的本地文档系统。仓库是树，笔记是图。

Notree 是一个基于 GTK4 + Libadwaita 的桌面应用，用**面（Face）**与**线（Connector）**组织代码仓库的文档：

- **面**承载内容：Markdown 笔记、语法高亮源码、图片、PDF 页、直连网页（无浏览器引擎的文本预览）与宏命令按钮。
- **线**表达关系：从文档某页精确指向某一行源码、指向区域标题，或用区域框吸收节点并整体移动。
- 源码保持原位，以仓库相对路径引用；笔记默认保存在仓库的 `docs/` 中，与代码一起提交、评审和演进。附件按类型进入 `docs/assets/{images,pdf,web,misc}/`。

![Notree 工作台](docs/assets/images/notree-skeleton.png)

## 状态

**可运行的工作台。**

- **侧栏双视图**：`文件` 是过滤后的代码文件树，**双击源码文件直接弹出“添加源码引用面”窗口**；`笔记本` 是笔记本与面的树状大纲，点击面会跳转并聚焦到画布。
- **画布**：自绘无限画布，渲染备注（Markdown 预览）、源码面、图片面、PDF 面、网页面、宏面、区域框与连线。逐面进入屏幕空间 Cairo 层，面框与面内文字严格共享同一变换；低于 35% 缩放时只保留标题，避免极端缩放下的残缺渲染。
- **框选与查找**：`Shift+左键拖动`框选多个面，`Ctrl+C` 复制整个选区；`Ctrl+V` 会把粘贴组以当前鼠标位置为中心放下。`Ctrl+F` 从标题栏下方垂下搜索框，输入标题时列出预选面，点击或回车跳转。
- **层级区域**：双击区域或按 `Enter` 打开检查器，可设置区域标题、勾选吸收的面。吸收动作会立即对成员做一次网格平铺（不是持续自动排版），之后仍可自由拖动；拖动区域空白处会连同全部成员整体移动。区域标题可作为连线端点，也可在源码行引用选择器中作为目标。
- **硬件加速**：图片、PDF 页与网页快照回退以 `GdkTexture` 节点绘制，由 GSK 的 GL/Vulkan 渲染器完成缩放与合成；CPU 只在首次加载时解码，平移缩放不再逐帧重采样位图。
- **源码面独立样式**：syntect 语法高亮，检查器可显式选择编程语言（或按扩展名自动检测）；行号锁定在单独的高亮栏，固定行高、不换行、只裁切，长行不会再把行号挤错位。源码引用面支持从 / 到行区间、鼠标选行与**相对行号**（从区间首行显示 1..N）。
- **源码面工具**：标题栏复制按钮复制拖选的行或整段源码；在代码正文拖动可选中行，`Ctrl+C` 复制；双击行号会打开资源选择器，为这一行建立到面或区域的高亮引用。
- **源码行引用**：带 `line` 锚点的连线会高亮源码行；悬停提示“此行参考了…”，`Ctrl+左键`跳到引用材料面或区域。其他面标题栏最右侧的 `↗` 按钮显示“链接到文件…: …行”提示，点击跳回对应源码行。
- **连线编辑**：箭头 / 直线 / 虚线箭头 / 虚线四种样式；标签可编辑。点击连线选中，双击打开检查器或按 `Enter`。
- **宏按钮**：工具栏新增宏面；检查器里的“启用命令执行”开关未打开时命令框不可编辑，但仍显示多行脚本与 `#` 注释预览。点击宏按钮先展示完整命令并要求确认，确认后在仓库根目录执行并显示退出码与输出。
- **多元素面**：图片以硬件纹理加载；PDF 页用系统 `pdftoppm` 光栅化并缓存；网页面使用**浏览器 UA**直接抓取 HTML 与 CSS，轻量解析颜色、背景、字体、字号和对齐，不引入 Chromium 或 WebKit；可选快照仅作为离线回退。抓取启用系统代理、HTTP/2 与短暂连接失败重试；失败时显示 DNS、代理、TLS 或连接层的完整错误链，而不是只有一句 `error sending request`。
- **画布工具栏与剪贴板**：底部亚克力半透明工具栏可添加笔记 / 源码 / 图片 / PDF / 直连网页 / 宏 / 区域 / 连线，删除选中项。`Ctrl+C / X / V / D` 复制、剪切、粘贴与复制副本，剪贴板交换 XML 面片段；多面选区会保存相对坐标，粘贴时重新分配 id 并落到鼠标位置。
- **可编辑**：双击面、区域、连线或按 `Enter` 打开右侧检查器，实时编辑标题、Markdown、源码语言、网页 URL、宏命令、区域成员与连线样式；选中面后右下角手柄可缩放。
- **操作反馈**：撤销、重做、删除、复制、缩放等快捷键与按钮操作都会以 Toast 说明结果；窗口左上角提供撤销 / 重做按钮，与 `Ctrl+Z` / `Ctrl+Shift+Z`（或 `Ctrl+Y`）等价。历史栈为空时对应按钮自动禁用，执行后会随缓冲区状态即时更新。
- **标题栏动作**：打开笔记本、新建笔记本直接以按钮展开在标题栏，不藏进菜单；当前笔记本有未保存更改时先询问“保存并继续 / 放弃更改 / 取消”。
- **设置**：标题栏右侧设置窗口可切换硬件加速（重启生效）、代码字体与系统/浅色/深色配色。配置写入 `$XDG_CONFIG_HOME/notree/settings.json`，不依赖 dconf，便于迁移与备份。
- **浏览优先的拖拽**：拖动普通面正文只平移画布，拖动**标题栏**才移动面；源码面正文拖动用于选行。空格或中键拖动可随时平移。拖动区域空白处整体移动区域与吸收节点。
- **未保存提醒**：窗口标题显示圆点、HUD 显示「未保存」、首次修改弹提示；关闭窗口时可选择保存、放弃或取消。
- **Git 管理器**：顶栏显示当前分支与更改数量；管理器列出更改、支持暂存全部并提交（不会自动 push）。
- **可靠存取**：Ctrl+S 以「校验 → 原子写入」方式保存；`notree-core` 负责模型、XML 读写与 round-trip、格式校验、恢复日志与工作区扫描。

尚未接入：自动保存与恢复提示 UI、外部文件监听、可交互的 WebKit 页面。

## 区域、宏与设置

区域检查器可以设置标题并勾选吸收的节点；吸收后立即做一次网格平铺，拖动区域则整体移动成员。成员关系与区域标题引用都保存在 XML 中。下图的“多媒体元素与交互回归”区域吸收了 6 个节点：

![区域吸收与整体移动](docs/assets/images/notree-hierarchy.png)

宏面只有在检查器打开“启用命令执行”后才能编辑命令；运行前会展示完整命令并要求确认。标题栏右侧的设置可以改硬件加速、代码字体与深浅配色，配置保存在 XDG 配置目录：

![设置窗口](docs/assets/images/notree-settings.png)

## 框选与查找

`Shift+左键拖动`可以在画布上框选多个面，选中项显示蓝色边框；`Ctrl+C` 复制选区，`Ctrl+V` 将整个粘贴组以鼠标位置为中心放下并保留相对坐标。`Ctrl+F` 打开标题栏下方的搜索框，输入标题时列出预选面，点击或回车即可聚焦跳转。

![标题查找与预选](docs/assets/images/notree-find.png)

## 多元素回归

![PDF 与直连网页](docs/assets/images/notree-multimedia.png)

自举笔记本的底部“多媒体元素与交互回归”区域放置了图片面、PDF 面、网页面与宏面，用来持续验证加载、缩放与布局。网页面现在会用轻量 HTML/CSS 解析渲染颜色、背景、字体与对齐，仍不引入 Chromium/WebKit。PDF 渲染需要 `pdftoppm`（Arch 的 `poppler` 包）；网页面需要网络，抓取失败时可回退到本地快照。

## 源码行引用

双击代码树中的文件，或用工具栏“源码”选择文件，会打开行区间选择窗口。可以手动填写 From / To，也可以直接在预览中拖动选中；相对行号开关让源码面从区间首行显示 1..N。

![添加源码引用面](docs/assets/images/notree-source-dialog.png)

带 `line` 锚点的连线会把源码行高亮；`Ctrl+左键`跳到引用材料。材料面的标题栏最右侧会出现 `↗` 跳转按钮，悬停提示文件与行号，点击回到对应源码行。

![源码行引用与跳转按钮](docs/assets/images/notree-references.png)

## 自举

[`docs/notree-architecture.notree.xml`](docs/notree-architecture.notree.xml) 是本项目的架构设计笔记本，也是格式的第一个真实实例：**26 个面、16 条线、6 个区域**，其中“多媒体元素与交互回归”区域吸收了 6 个节点。底部两组源码锚点直接引用 `crates/` 中的真实 Rust 文件，涵盖模型、格式、画布、侧栏、检查器与 Git；最底部还包含图片、PDF、直连网页面、宏面、相对行号源码摘录，以及会引用区域标题的虚线连线和行锚点引用。

启动应用默认打开它——用 Notree 阅读 Notree 的架构。

## 构建与运行

系统依赖（Arch Linux）：

```bash
sudo pacman -S --needed base-devel rust gtk4 libadwaita poppler
```

需要 GTK ≥ 4.16、Libadwaita ≥ 1.5；`poppler` 仅 PDF 面需要，其余 Rust 依赖由 Cargo 获取。网页抓取使用 Rust HTTP 客户端与浏览器 UA，不需要 WebKit；无网络时只有带快照回退的网页面能显示内容。

```bash
cargo run -p notree-app                          # 打开当前目录
cargo run -p notree-app -- /path/to/repo         # 打开指定仓库
cargo test --workspace
```

常用快捷键：`Ctrl+S` 保存，`Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` 撤销 / 重做，`Ctrl+F` 查找面标题，`Ctrl+C / X / V / D` 复制、剪切、粘贴、复制副本，`Shift+左键拖动`框选，`Delete` 删除选中面/区域/连线，`Esc` 取消选择或连线，`Ctrl+0` 适应画布，`Ctrl+=` / `Ctrl+-` / `Ctrl+滚轮` 缩放；双击或 `Enter` 编辑选中项，空格或中键拖动画布。源码面中拖动可选中行并按 `Ctrl+C` 复制；双击行号建立资源引用。

行引用：双击代码树文件选择行区间；也可先点源码行、再点工具栏“连线”，最后点另一个面来创建行锚点。源码行上的 `Ctrl+左键` 跳到引用材料；材料面右上角的 `↗` 跳回源码行。

## 隔离主题测试

机器的 GTK / 桌面主题、字体和配色可能影响截图与布局。使用脚本在临时的 XDG 目录、内存 GSettings 和内置 Adwaita 主题中启动：

```bash
scripts/run-default-theme.sh light            # Adwaita Light
scripts/run-default-theme.sh dark             # Adwaita Dark
scripts/run-default-theme.sh light /path/repo # 指定工作区
```

脚本会设置 `GSETTINGS_BACKEND=memory`、隔离 `XDG_CONFIG_HOME` / `XDG_DATA_HOME` / `XDG_CACHE_HOME` / `XDG_STATE_HOME`，并**显式清除继承的 `GTK_THEME` / `GTK2_RC_FILES`**（避免绕过 Libadwaita 或命中旧版 GTK2/GTK3 主题），再通过 `ADW_DEBUG_COLOR_SCHEME=prefer-light|prefer-dark` 与隔离的 `gtk-4.0/settings.ini` 固定使用 Libadwaita 内置 Adwaita 样式和 Adwaita 图标主题。

![隔离的 Adwaita Light 主题](docs/assets/images/notree-default-light.png)

工具栏图标全部采用 Adwaita 自带的 symbolic 图标，因此在没有任何额外图标主题的隔离环境中也能完整显示。工具栏使用半透明渐变与 CSS `backdrop-filter` 亚克力效果；在不支持背景模糊的合成器上会回退为半透明玻璃色。

## 仓库结构

```
notree/
├── crates/
│   ├── notree-core/          # 模型、XML、校验、原子保存、恢复、Git；不依赖 GTK
│   └── notree-app/           # GTK4 + Libadwaita：窗口、侧栏、检查器、Git UI
│       └── src/
│           ├── canvas/       # mod / geometry / relationships / render / text
│           ├── find.rs       # Ctrl+F 查找条
│           └── settings.rs   # XDG 配置与设置窗口
├── docs/
│   ├── notree-architecture.notree.xml
│   └── assets/
│       ├── images/           # 图片面与截图
│       ├── pdf/              # PDF 页面附件
│       ├── web/              # 可选的网页快照回退素材
│       └── misc/             # 生成附件所用的 SVG 源
├── scripts/
│   └── run-default-theme.sh  # 隔离机器主题，只用 Adwaita Light/Dark
├── Cargo.toml
└── README.md
```

## 关键决策

- **技术栈**：Rust + gtk4-rs / libadwaita-rs，应用 ID `io.github.yunqinglt.Notree`。
- **笔记本格式**：一个笔记本一个 `*.notree.xml` 文件。画布用 XML；Markdown 只是 `note` 面的内容。`code` 面可带 `language` 属性显式指定高亮语言；`macro` 面的命令保存在 CDATA 中；区域通过 `<member face="…"/>` 保存吸收关系；连线支持 `arrow` / `line` / `dashed-arrow` / `dashed-line`，端点可以是面或区域标题。解析用 `roxmltree`，写出器保持稳定输出——手写实例与保存结果逐字节一致（有测试保障）。剪贴板交换 `<face>` 或保留相对坐标的 `<faces>` 片段，粘贴时重新分配 id。
- **工作区**：一个代码仓库即一个工作区；侧栏是文件系统之树，画布是笔记之图。笔记本按扩展名发现，默认写入 `docs/`，附件按类型归档。
- **画布**：自绘 `GtkSnapshot` 场景，缩放与命中测试完全可控；每个面进入一个**屏幕空间** Cairo 层，在层内手动应用平移/缩放，因此渲染节点不会随放大而膨胀；逐元素裁剪与低缩放 LOD（< 35% 只画标题）。位图媒体以 GSK 纹理节点叠加在对应面的层序中，交给 GPU 缩放合成。面、区域、连线共用一个选择模型；标题栏是移动抓取区，源码正文拖动用于选行，其他正文与空格/中键拖动只平移；编辑使用屏幕空间的浮层检查器。区域成员存储在模型里，拖动区域时成员同步移动，吸收时只做一次平铺。
- **源码渲染**：syntect 提供 token 颜色，PangoCairo 逐行排版；行号与代码分栏、固定行高、禁用换行，行号栏与代码行严格对齐。行锚点与行高亮由连线数据驱动，锚点始终使用绝对行号，显示可使用相对行号。代码字体从配置读取，更改后画布立即重排。
- **外部工具**：PDF 面按需调用 `pdftoppm` 并在 XDG cache 中缓存页面 PNG；网页面在后台线程抓取 HTML 与最多两份外部样式表，解析出带颜色、背景、字体、字号与对齐的块级内容；快照字段保留为离线回退。reqwest 启用系统代理、HTTP/2、压缩与最多三次连接重试，错误消息保留 source 链。不引入 Chromium 或 WebKit。
- **画布模块拆分**：`canvas/mod.rs` 负责控件、选择、拖拽与源码面；`geometry.rs`、`relationships.rs`、`render.rs`、`text.rs` 分别承载几何、引用关系、渲染和 Pango/Cairo 文本辅助，避免单文件继续膨胀。
- **查找**：`find.rs` 维护标题过滤、预选按钮与键盘跳转；它是画布上方的浮层，不改变画布布局。
- **宏执行**：宏命令只通过 `/bin/sh -c` 在仓库根目录执行；点击宏按钮先展示完整命令并要求确认，输出与退出码在结果窗口中展示。宏面的命令输入框在开关关闭时不可编辑。
- **配置**：`$XDG_CONFIG_HOME/notree/settings.json` 保存硬件加速、代码字体与配色；硬件加速开关通过 `GSK_RENDERER=cairo` 在下次启动时关闭 GSK 硬件渲染。
- **存取**：保存走「校验 → 临时文件 → fsync → 原子重命名」；未保存内容可写入 XDG 恢复日志（core 已实现，UI 接入中）。
- **Git**：调用系统 `git`，所有参数不经过 shell；支持状态读取与「暂存全部并提交」，不代用户 push。

## 许可证

尚未确定（倾向 GPL-3.0-or-later）。
