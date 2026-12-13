# Notree

> 以代码仓库为根、以无限画布为表达层的本地文档系统。仓库是树，笔记是图。

Notree 是一个基于 GTK4 + Libadwaita 的桌面应用，用**面（Face）**与**线（Connector）**组织代码仓库的文档：

- **面**承载内容：Markdown 笔记、语法高亮源码、图片、PDF 页、静态网页快照，以及规划中的命令按钮。
- **线**表达关系：从文档某页精确指向某一行源码，或用区域框圈出模块设计。
- 源码保持原位，以仓库相对路径引用；笔记默认保存在仓库的 `docs/` 中，与代码一起提交、评审和演进。附件按类型进入 `docs/assets/{images,pdf,web,misc}/`。

![Notree 工作台](docs/assets/images/notree-skeleton.png)

## 状态

**可运行的工作台。**

- **侧栏双视图**：`文件` 是过滤后的代码文件树；`笔记本` 是笔记本与面的树状大纲，点击面会跳转并聚焦到画布。
- **画布**：自绘无限画布，渲染备注（Markdown 预览）、源码面、图片面、PDF 面、静态网页面、区域框与连线。场景内容进入一个视口大小的 Cairo 记录层，面框与面内文字严格共享同一变换；低于 35% 缩放时只保留标题，避免极端缩放下的残缺渲染。
- **源码面独立样式**：syntect 语法高亮，检查器可显式选择编程语言（或按扩展名自动检测）；行号锁定在单独的高亮栏，固定行高、不换行、只裁切，长行不会再把行号挤错位。
- **多元素面**：图片以纹理加载；PDF 页用系统 `pdftoppm` 光栅化并缓存；静态网页面保存 URL 与预渲染快照，不引入 WebKit 运行时依赖。
- **画布工具栏与剪贴板**：底部工具栏可添加笔记 / 源码 / 图片 / PDF / 网页 / 区域 / 连线，删除选中面。`Ctrl+C / X / V / D` 复制、剪切、粘贴与复制副本，剪贴板只交换 XML 面片段，粘贴时自动分配新 id 并落到视口中心。
- **可编辑**：双击面打开右侧检查器，实时编辑标题、Markdown、源码语言与网页 URL；选中面后右下角手柄可缩放。
- **操作反馈**：撤销、重做、删除、复制、缩放等快捷键与按钮操作都会以 Toast 说明结果；窗口左上角提供撤销 / 重做按钮，与 `Ctrl+Z` / `Ctrl+Shift+Z`（或 `Ctrl+Y`）等价。
- **浏览优先的拖拽**：拖动面正文只平移画布，拖动**标题栏**才移动面；空格或中键拖动可随时平移。
- **未保存提醒**：窗口标题显示圆点、HUD 显示「未保存」、首次修改弹提示；关闭窗口时可选择保存、放弃或取消。
- **Git 管理器**：顶栏显示当前分支与更改数量；管理器列出更改、支持暂存全部并提交（不会自动 push）。
- **可靠存取**：Ctrl+S 以「校验 → 原子写入」方式保存；`notree-core` 负责模型、XML 读写与 round-trip、格式校验、恢复日志与工作区扫描。

尚未接入：自动保存与恢复提示 UI、外部文件监听、命令面、创建笔记本 UI、可交互的 WebKit 页面。

## 多元素回归

![图片、PDF 与静态网页](docs/assets/images/notree-multimedia.png)

自举笔记本的底部“多媒体元素与交互回归”区域同时放置了图片面、PDF 面和静态网页面，用来持续验证加载、缩放与布局。PDF 渲染需要 `pdftoppm`（Arch 的 `poppler` 包）。

## 自举

[`docs/notree-architecture.notree.xml`](docs/notree-architecture.notree.xml) 是本项目的架构设计笔记本，也是格式的第一个真实实例：**24 个面、13 条线、6 个区域**。底部两组源码锚点直接引用 `crates/` 中的真实 Rust 文件，涵盖模型、格式、画布、侧栏、检查器与 Git；最底部还包含图片、PDF 与静态网页面的回归元素。

启动应用默认打开它——用 Notree 阅读 Notree 的架构。

## 构建与运行

系统依赖（Arch Linux）：

```bash
sudo pacman -S --needed base-devel rust gtk4 libadwaita poppler
```

需要 GTK ≥ 4.16、Libadwaita ≥ 1.5；`poppler` 仅 PDF 面需要，其余 Rust 依赖由 Cargo 获取。静态网页面使用预渲染快照，不需要 WebKit。

```bash
cargo run -p notree-app                          # 打开当前目录
cargo run -p notree-app -- /path/to/repo         # 打开指定仓库
cargo test --workspace
```

常用快捷键：`Ctrl+S` 保存，`Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y` 撤销 / 重做，`Ctrl+C / X / V / D` 复制、剪切、粘贴、复制副本，`Delete` 删除选中面，`Esc` 取消选择或连线，`Ctrl+0` 适应画布，`Ctrl+=` / `Ctrl+-` / `Ctrl+滚轮` 缩放；双击面编辑，空格或中键拖动画布。

## 仓库结构

```
notree/
├── crates/
│   ├── notree-core/          # 模型、XML、校验、原子保存、恢复、Git；不依赖 GTK
│   └── notree-app/           # GTK4 + Libadwaita：窗口、侧栏、画布、工具栏、检查器、Git UI
├── docs/
│   ├── notree-architecture.notree.xml
│   └── assets/
│       ├── images/           # 图片面与截图
│       ├── pdf/              # PDF 页面附件
│       ├── web/              # 静态网页快照
│       └── misc/             # 生成附件所用的 SVG 源
├── Cargo.toml
└── README.md
```

## 关键决策

- **技术栈**：Rust + gtk4-rs / libadwaita-rs，应用 ID `io.github.yunqinglt.Notree`。
- **笔记本格式**：一个笔记本一个 `*.notree.xml` 文件。画布用 XML；Markdown 只是 `note` 面的内容。`code` 面可带 `language` 属性显式指定高亮语言。解析用 `roxmltree`，写出器保持稳定输出——手写实例与保存结果逐字节一致（有测试保障）。剪贴板只交换独立 `<face>` 片段，粘贴时重新分配 id。
- **工作区**：一个代码仓库即一个工作区；侧栏是文件系统之树，画布是笔记之图。笔记本按扩展名发现，默认写入 `docs/`，附件按类型归档。
- **画布**：自绘 `GtkSnapshot` 场景，缩放与命中测试完全可控；场景进入一个**视口大小**的 Cairo 记录层并在层内手动应用平移/缩放，因此渲染节点不会随放大而膨胀；逐元素裁剪与低缩放 LOD（< 35% 只画标题）。标题栏是移动抓取区，正文拖动与空格/中键拖动只平移；编辑使用屏幕空间的浮层检查器。
- **源码渲染**：syntect 提供 token 颜色，PangoCairo 逐行排版；行号与代码分栏、固定行高、禁用换行，行号栏与代码行严格对齐。
- **外部工具**：PDF 面按需调用 `pdftoppm` 并在 XDG cache 中缓存页面 PNG；静态网页面只保存 URL 与快照，避免引入 WebKit。
- **存取**：保存走「校验 → 临时文件 → fsync → 原子重命名」；未保存内容可写入 XDG 恢复日志（core 已实现，UI 接入中）。
- **Git**：调用系统 `git`，所有参数不经过 shell；支持状态读取与「暂存全部并提交」，不代用户 push。

## 许可证

尚未确定（倾向 GPL-3.0-or-later）。
