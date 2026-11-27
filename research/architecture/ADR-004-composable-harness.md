# ADR-004：大而全仓库 × 可裁剪消费（Harness 组合）

- **状态**：Accepted
- **日期**：2026-11-26
- **意图**：框架仓库可以功能齐全；业务项目只用到的能力，未用能力可从依赖与二进制中拿掉。

## 背景

需要「底座什么都有」，又要「新项目尽量瘦」。动态语言里常用万物插件；Rust 更稳妥的是 **编译期裁剪 + 接口化 Contribution**，而不是一上来做 dylib 热插拔。

## 决定

### 1. 三层模型

| 层 | 内容 | 业务项目是否必须 |
|----|------|------------------|
| **Core** | DI、Module、Lifecycle、Config、Context、错误 | 是（极瘦内核） |
| **Capability** | Web / Data / Admin / Jobs / Agent 等独立 crate | **按需依赖** |
| **Harness（可选）** | 预组装的「全家桶」feature 包 / 模板 | 可选；演示与全功能产品用 |

本仓库可以同时维护全部 Capability；**消费方 Cargo.toml 不写的 crate 不会进编译图**。

### 2. 裁剪的三级手段（由易到难）

1. **依赖级**：业务项目只声明需要的 `forge-*`；不引 `forge-agent` 即无 Agent 代码。  
2. **模块级**：只 `.module(OrdersModule)`，不注册的模块不启动。  
3. **Contribution 级**：模块通过类型化 `contribute<T>()` 提交扩展；Core **不**依赖 Web/Admin 类型。未链接的 Capability 自然无贡献可读。

不把「删功能」做成运行时卸插件（V1）。需要不可信第三方扩展时再考虑进程外/WASM（另 ADR）。

### 3. 接口化，而不是巨石注册器

```
ModuleRegistrar
  ├── services: DI 注册
  └── contributions: TypeId → 擦除值（各 Capability 自有类型）
```

- `forge-web` 定义 `WebContribution`，自己 `take::<WebContribution>()`  
- `forge-admin` 定义 `AdminContribution`  
- `forge-module` **永远不** `use forge_web`

这与「Harness = 可选能力插在稳定接口上」同构：Core 稳，Harness/Capability 可增可删。

### 4. 伞形 crate（后期）

```toml
# 业务项目示例 —— 最简 API
forge = { version = "...", default-features = false, features = ["web", "data"] }

# 全功能产品
forge = { features = ["web", "data", "admin", "jobs", "agent"] }
```

伞形 crate 只做 re-export 与 feature 门闸，**不含**业务逻辑。已落地为 [`crates/forge`](../../crates/forge)（ADR-014）；业务仍可直接依赖子 crate。

### 5. 与 ADR-001 的关系

ADR-001 的依赖禁令是裁剪能成立的前提：Core 不依赖 Capability，故去掉 Admin/Agent 不会强迫改 Kernel。

## 不做什么

- V1 不做「从运行中的进程卸载 crate」。  
- 不做强制全家桶二进制；仓库有全功能 ≠ 默认全部链进每个 app。  
- 不为裁剪引入字符串魔改的 Service Locator。

## 验收

- [x] 仅依赖 Core + DI + Module + Lifecycle 的 workspace 能 `cargo test`，依赖树无 web/admin/agent。  
- [x] `module_lifecycle` 中 `WebContribution` 仅存在于测试（模拟 Capability），`forge-module` 源码不引用。  
- [x] 文档写明：删能力 = 删 Cargo 依赖 + 去掉 module 注册，而非改 Core 源码。

## 后果

- Crate 数量会多于「一个 framework 包」，换来可删减。  
- 业务模板应提供 `minimal` / `api` / `admin` / `agent` 等，避免从全家桶手动拆。  
