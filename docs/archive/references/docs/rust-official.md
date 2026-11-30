# Rust 官方文档（语言与工具链）

**性质**：在线权威参考，不克隆仓库。实现与审查时以这些文档为准，补齐「样本源码」之外的语言/工具链基线。

| 文档 | URL | 用途 |
|------|-----|------|
| The Rust Programming Language（The Book） | https://doc.rust-lang.org/book/ | 语言与所有权、异步、错误处理等主线教材 |
| Rust By Example | https://doc.rust-lang.org/rust-by-example/ | 按主题的可运行示例 |
| std | https://doc.rust-lang.org/std/index.html | 标准库 API |
| The Rust Edition Guide | https://doc.rust-lang.org/edition-guide/index.html | Edition 差异与迁移 |
| The Cargo Book | https://doc.rust-lang.org/cargo/index.html | 依赖、workspace、特性、发布 |
| rustdoc | https://doc.rust-lang.org/rustdoc/index.html | 文档注释与 `cargo doc` |
| rustc | https://doc.rust-lang.org/rustc/index.html | 编译器选项、lint、目标三元组 |
| Error codes index | https://doc.rust-lang.org/error_codes/error-index.html | `E0xxx` 错误码释义 |
| Command Line Applications in Rust | https://rust-cli.github.io/book/index.html | CLI 工程实践（参数、配置、退出码） |
| The Embedded Rust Book | https://doc.rust-lang.org/stable/embedded-book/ | 嵌入式约束下的 Rust（对照无堆/实时场景） |

## 使用纪律

1. 与 `references/{web,admin,agent,…}` 中的**架构样本**分开：官方文档解决「语言怎么写对」，样本解决「系统怎么拆」。
2. 实现不得把外部文档镜像进 crate 源码；需要时在 ADR / 审查笔记中**链到具体章节**。
3. CLI / Embedded 书非核心路径，仅在相关 Capability（命令行工具、资源受限运行时）时引用。
