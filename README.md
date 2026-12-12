# Notree

> 以代码仓库为根、以无限画布为表达层的本地文档系统。仓库是树，笔记是图。

Notree 是一个基于 GTK4 + Libadwaita 的桌面应用，用**面（Face）**与**线（Connector）**组织代码仓库的文档：

- **面**承载内容：Markdown 笔记、源码预览、图片，以及规划中的 PDF 页、静态网页与命令按钮。
- **线**表达关系：从文档某页精确指向某一行源码，或用区域框圈出模块设计。
- 源码保持原位，以仓库相对路径引用；笔记默认保存在仓库的 `docs/` 中，与代码一起提交、评审和演进。

## 状态

架构阶段，尚无可运行构建。

架构设计本身存放在一张 Notree 画布中，作为格式的第一个真实实例（自举）：

- [`docs/notree-architecture.notree.xml`](docs/notree-architecture.notree.xml)

M1 完成后，可直接用 Notree 打开它阅读、继续编辑。

## 关键决策

- **技术栈**：Rust + gtk4-rs / libadwaita-rs，原生 GNOME。
- **笔记本格式**：一个笔记本一个 `*.notree.xml` 文件。画布用 XML 持久化；Markdown 只是面的内容，不是容器。
- **工作区**：一个代码仓库即一个工作区；侧栏呈现仓库文件树；笔记本默认写入 `docs/`。
- **附件**：按类型分目录存放于 `docs/assets/{images,pdf,web,misc}/`。
- **首版（M1）**：仓库树；画布增删面与线；保存、重新打开、崩溃恢复。

## 规划中的仓库结构

```
notree/
├── crates/
│   ├── notree-core/    # 模型、XML、校验、命令、恢复；不依赖 GTK
│   └── notree-app/     # GTK4 + Libadwaita 应用
├── docs/
│   ├── notree-architecture.notree.xml
│   └── assets/
└── README.md
```

## 开发

将在 M0/M1 落地时补充构建说明。预期的系统依赖：Rust stable、GTK4、Libadwaita、GtkSourceView 5。

## 许可证

尚未确定（倾向 GPL-3.0-or-later）。
