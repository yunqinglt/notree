# Notree

> 以代码仓库为根、以无限画布为表达层的本地文档系统。仓库是树，笔记是图。

Notree 是一个基于 GTK4 + Libadwaita 的桌面应用，用**面（Face）**与**线（Connector）**组织代码仓库的文档：

- **面**承载内容：Markdown 笔记、源码预览、图片，以及规划中的 PDF 页、静态网页与命令按钮。
- **线**表达关系：从文档某页精确指向某一行源码，或用区域框圈出模块设计。
- 源码保持原位，以仓库相对路径引用；笔记默认保存在仓库的 `docs/` 中，与代码一起提交、评审和演进。

![Notree 工作台](docs/assets/images/notree-skeleton.png)

## 状态

**可运行的工作台骨架。**

- **侧栏双视图**：`文件` 是过滤后的代码文件树；`笔记本` 是笔记本与面的树状大纲，点击面会跳转并聚焦到画布。
- **画布**：自绘无限画布，渲染备注（Markdown 预览）、源码面（实时读取行区间）、图片面、区域框与连线。
- **可编辑**：双击面打开右侧检查器，实时编辑标题与 Markdown 正文；选中面后右下角手柄可缩放；`Ctrl+Z` / `Ctrl+Shift+Z` 撤销与重做。
- **浏览优先的拖拽**：拖动面正文只平移画布，拖动**标题栏**才移动面；空格或中键拖动可随时平移。场景控件与内容随缩放一致变换，正文裁剪在面内。
- **未保存提醒**：窗口标题显示圆点、HUD 显示「未保存」、首次修改弹提示；关闭窗口时可选择保存、放弃或取消。
- **Git 管理器**：顶栏显示当前分支与更改数量；管理器列出更改、支持暂存全部并提交（不会自动 push）。
- **可靠存取**：Ctrl+S 以「校验 → 原子写入」方式保存；`notree-core` 负责模型、XML 读写与 round-trip、格式校验、恢复日志与工作区扫描。

尚未接入：画布内新建/删除面与连线、自动保存与恢复提示 UI、外部文件监听、PDF / 网页 / 命令面、创建笔记本 UI。

## 自举

[`docs/notree-architecture.notree.xml`](docs/notree-architecture.notree.xml) 是本项目的架构设计笔记本，也是格式的第一个真实实例：**20 个面、10 条线、5 个区域**。底部两组源码锚点直接引用 `crates/` 中的真实 Rust 文件，涵盖模型、格式、画布、侧栏、检查器与 Git。

启动应用默认打开它——用 Notree 阅读 Notree 的架构。

## 构建与运行

系统依赖（Arch Linux）：

```bash
sudo pacman -S --needed base-devel rust gtk4 libadwaita
```

需要 GTK ≥ 4.16、Libadwaita ≥ 1.5；其余 Rust 依赖由 Cargo 获取。

```bash
cargo run -p notree-app                          # 打开当前目录
cargo run -p notree-app -- /path/to/repo         # 打开指定仓库
cargo test --workspace
```

常用快捷键：`Ctrl+S` 保存，`Ctrl+Z` / `Ctrl+Shift+Z` 撤销 / 重做，`Ctrl+0` 适应画布，`Ctrl+=` / `Ctrl+-` 缩放；双击面编辑，空格或中键拖动画布。

## 仓库结构

```
notree/
├── crates/
│   ├── notree-core/          # 模型、XML、校验、原子保存、恢复、Git；不依赖 GTK
│   └── notree-app/           # GTK4 + Libadwaita：窗口、侧栏、画布、检查器、Git UI
├── docs/
│   ├── notree-architecture.notree.xml
│   └── assets/images/
├── Cargo.toml
└── README.md
```

## 关键决策

- **技术栈**：Rust + gtk4-rs / libadwaita-rs，应用 ID `io.github.yunqinglt.Notree`。
- **笔记本格式**：一个笔记本一个 `*.notree.xml` 文件。画布用 XML；Markdown 只是 `note` 面的内容。解析用 `roxmltree`，写出器保持稳定输出——手写实例与保存结果逐字节一致（有测试保障）。
- **工作区**：一个代码仓库即一个工作区；侧栏是文件系统之树，画布是笔记之图。笔记本按扩展名发现，默认写入 `docs/`。
- **画布**：自绘 `GtkSnapshot` 场景，缩放与命中测试完全可控；图形、文本与图片统一绘制进同一个 Cairo 记录层，缩放/平移共享完全一致的变换；标题栏是移动抓取区，正文拖动与空格/中键拖动只平移；编辑使用屏幕空间的浮层检查器。
- **存取**：保存走「校验 → 临时文件 → fsync → 原子重命名」；未保存内容可写入 XDG 恢复日志（core 已实现，UI 接入中）。
- **Git**：调用系统 `git`，所有参数不经过 shell；支持状态读取与「暂存全部并提交」，不代用户 push。

## 许可证

尚未确定（倾向 GPL-3.0-or-later）。
