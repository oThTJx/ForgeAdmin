# 审查报告：Refine

| 字段 | 值 |
|------|----|
| 路径 | `references/admin/refine` |
| HEAD | `2352eb5` |
| 远程 | `git@github.com:refinedev/refine.git` |
| 许可证 | MIT |
| 领域 | 无头管理前端 + **Provider 架构**（TypeScript / React） |
| 日期 | 2026-11-26 |

## 1. 定位

Refine 是 **前端 Admin 内核**：不绑定特定后端，通过 Provider 适配 REST/GraphQL/Supabase/…，UI 可选 Ant Design/MUI/Mantine 等。

- **解决**：管理端数据流、认证流、权限按钮、路由、审计钩子的 **可替换接口**。
- **不解决**：后端 RBAC/数据范围实现（交给后端）；服务端渲染 Admin（Django/Filament）。
- **样本价值**：若 Rust 底座提供 API，Admin UI 最干净的对接方式之一就是 **实现这些 Provider 契约**。

## 2. 模块边界（证据）

`packages/core` 为内核；`packages/*` 为 UI、Router、Data 适配器（antd、mui、graphql、nestjs-query…）。

`packages/core/src/contexts/` 按关注点拆类型：

| Context | 文件 |
|---------|------|
| data | `data/types.ts` |
| auth | `auth/types.ts` |
| accessControl | `accessControl/types.ts` |
| auditLog | `auditLog/types.ts` |
| notification / router / resource / live / i18n | 同目录 |

## 3. 核心抽象：Provider 契约

### 3.1 DataProvider（数据）

```440:491:references/admin/refine/packages/core/src/contexts/data/types.ts
export type DataProvider = {
  getList: (params) => Promise<GetListResponse>;
  getOne: (params) => Promise<GetOneResponse>;
  create: (params) => Promise<CreateResponse>;
  update: (params) => Promise<UpdateResponse>;
  deleteOne: (params) => Promise<DeleteOneResponse>;
  getApiUrl: () => string;
  getMany? / createMany? / updateMany? / deleteMany? / custom?;
};
export type DataProviders = { default: DataProvider; [key: string]: DataProvider };
```

CRUD 动词标准化；多 dataProvider 用名称切换（BFF/多源）。

### 3.2 AuthProvider（认证）

```66:79:references/admin/refine/packages/core/src/contexts/auth/types.ts
export type AuthProvider = {
  login / logout / check / onError;
  register? / forgotPassword? / updatePassword? / getPermissions? / getIdentity?;
};
```

`check` 的设计注释（文件头）强调：未认证也应 **resolve** 并返回 `{ authenticated, redirectTo, logout }` 组合——把「是否登出 / 去哪」从钩子里拆开，避免隐式副作用。这是高质量接口设计信号。

### 3.3 AccessControlProvider（授权 UI）

```18:50:references/admin/refine/packages/core/src/contexts/accessControl/types.ts
export type CanParams = { resource?: string; action: string; params?: {...} };
export type CanFunction = (params: CanParams) => Promise<CanReturnType>;
```

前端只问 `can({ resource, action })`；真正规则在后端或适配层。对应 FastAPIAdmin 权限码、Filament Policy、Django perm 的 **前端投影**。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| 实现 Provider 接口 | 换后端 |
| Resource 定义 | 路由/菜单/哪套 dataProvider |
| UI 包可选 | 换组件库 |
| Inferencer | 从 API 推断表单（辅助） |
| Live / Audit providers | 实时与审计可选 |

## 5. 测试与工程

- `core` 内大量 hooks 单测（`useSelect` 等对 mock DataProvider 断言调用）  
- Monorepo + 多适配器；工程复杂度高但边界清楚

## 6. 维度评分（无头 Admin 内核）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 19/20 | Provider 拆分是教科书级 |
| 核心实现 | 16/20 | 内核扎实；价值在契约非业务 |
| 测试质量 | 13/15 | hooks 层测 Provider 交互 |
| 安全性 | 10/15 | 前端 can 不可信；安全在后端（设计正确但分低在「自身不实现」） |
| 扩展能力 | 10/10 | 适配器生态 |
| 工程质量 | 8/10 | monorepo 成熟 |
| 文档质量 | 5/5 | 文档优秀 |
| 可维护性 | 4/5 | 包多，概念清晰 |
| **合计** | **85/100** | |

> 安全分按「该组件职责」理解：Refine 故意不把安全放前端——这是优点。若跨项目横向比「安全实现完整度」，平台型会更高。

## 7. 对 Rust 底座的启示

**值得吸收**

1. **后端 Admin API 应对齐 DataProvider 动词**（list/get/create/update/delete + meta filters）  
2. **Auth/Access 响应形状**要让任意前端（Refine/自研）可适配  
3. **资源名 + action** 作为权限查询键，与菜单解耦  
4. Core（契约）与 UI/适配器分离——Rust 侧同理：`admin-core` 元数据 ≠ 某套前端  

**与 Django / Filament / FastAPIAdmin**

| | 拥有 UI | 拥有后端 | 扩展轴 |
|--|---------|----------|--------|
| Django Admin | 是（服务端） | 是 | ModelAdmin |
| Filament | 是（Livewire） | 是（Laravel） | Resource Schema |
| FastAPIAdmin | 是（Vue） | 是（一体平台） | 模块/插件 |
| Refine | 是（可选 UI） | **否** | Provider |

Rust 底座若想「快速开发」，可能需要：**后端资源+权限（Django/FastAPIAdmin 思想）+ 可选声明式元数据（Filament）+ 前端可换（Refine 契约）**。

## 8. 待深入

- [ ] Resource 定义与路由生成  
- [ ] 一个官方 REST dataProvider 实现细节  
- [ ] AuditLogProvider 事件形状
