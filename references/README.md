# 参考资料目录（研究 / 实现对照）

**用途**：架构样本源码 + 官方文档索引。不代表最终技术选型；实现不得 `path`/`git` 依赖本目录中的项目。

克隆协议（源码样本）：**一律 SSH**（`git@github.com:org/repo.git`）。

## 三线分类（源码样本）

| 目录 | 对应研究线 |
|------|------------|
| `web/` | 通用 Web 框架（Loco、Laravel、…） |
| `dx/` | API 开发体验样本（FastAPI、NestJS、…） |
| `admin/` | 管理后台（FastAPIAdmin、Filament、Refine、Django、…） |
| `agent/` | Agent Runtime（LangGraph、Pydantic AI、OpenAI Agents、…） |
| `infra/` | 配套基础设施（Temporal、Langfuse） |
| 其他 | 对照样本（authz、platform、Rust 生态等），不抢 Round-1 主线 |

## 官方文档（非源码）

| 目录 | 内容 |
|------|------|
| [`docs/rust-official.md`](docs/rust-official.md) | Rust 语言 / 标准库 / Cargo / rustc / rustdoc / Edition / 错误码，以及 CLI、Embedded 官方书 |

语言与工具链问题优先查上述文档；框架边界与调用链仍以各线源码样本 + `research/reviews/` 为准。

## Round-1（12）

见 `../research/ROUND1.md`。审查报告在 `../research/reviews/`。

## 纪律

1. 不以 star 论质量；按 `../research/METHODOLOGY.md` 做调用链级审查  
2. 三线分开评价，不混成大杂烩分数  
3. Round-1 完成前不锁定底座技术栈、不建业务 crate  
4. 官方文档作语言基线；不替代样本审查，也不镜像进实现 crate
