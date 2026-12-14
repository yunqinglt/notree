# Notree

> 仓库是树，笔记是图。

Notree 是用 Rust、GTK4 和 Libadwaita 构建的本地桌面笔记应用。在无限画布上，你可以把 Markdown、源码片段、图片、PDF 和网页预览放在一起，用区域分组，用连线把说明指向具体的源码行。

笔记本默认保存在仓库的 `docs/` 目录，文件名以 `.notree.xml` 结尾。源码留在原位，笔记通过相对路径引用它，随代码一起提交和评审。

## 快速开始

Arch Linux（x86_64）可从 [Releases](https://github.com/yunqinglt/notree/releases) 下载安装包，用 `sudo pacman -U ./notree-0.1.0-1-x86_64.pkg.tar.zst` 安装；也可以在仓库根目录运行 `makepkg -si` 构建发布版。安装后从应用菜单选择工作区，或运行 `notree /path/to/repo`。

从源码运行需要 Rust（2024 edition）、GTK ≥ 4.16 和 Libadwaita ≥ 1.5。预览 PDF 还需要 Poppler 的 `pdftoppm`。

```bash
cargo run -p notree-app                    # 打开当前仓库
cargo run -p notree-app -- /path/to/repo   # 打开其他仓库
cargo test --workspace                     # 运行测试
```

在本仓库启动时会自动打开 [Notree 架构设计笔记本](docs/notree-architecture.notree.xml)。按 `Ctrl+F` 搜索「使用指南」「构建与测试」或「画布模块导览」，查看图文教程、配置说明和源码示例。

## 许可证

Notree 采用 [GNU 通用公共许可证第 3 版](LICENSE)（`GPL-3.0-only`）。
