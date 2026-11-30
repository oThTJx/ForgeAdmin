# ADR-010：多入口（多端口）抽象

- **状态**：Accepted（修正版）
- **日期**：2026-11-26
- **取代**：先前把「多租户/多商户/多门店」写进 Kernel 类型的草稿

## 背景

业务里常说「多租户、多门户、多门店」——那是**项目场景举例**，不是框架要固化的领域模型。

真正的框架需求是：**同一底座支持多个后台/API 入口（多端口）**，并且入口之间可共享 Kernel / Auth / Data，又可独立裁剪 Resource、路由与默认数据范围。

**错误做法**：在 `Identity` 上堆 `tenant_id` / `merchant_id` / `store_id` 等业务字段。  
**正确做法**：框架只提供「入口 + 可扩展主体属性」；租户/门店等由应用自己定义属性键或模块。

## 决定

### 1. Entry（端口 / 门户）— 框架一等概念

| 概念 | 含义 |
|------|------|
| `EntryId` | 逻辑入口：`admin` / `openapi` / `partner` / …（名字由应用定） |
| Entry Module | 注册该入口的路由、Admin Resource、默认策略 |
| 部署 | 同进程多挂载 **或** 多二进制，均合法 |

Session / Identity 可绑定当前 `entry_id`（本次从哪扇门进来）。

### 2. Principal attributes — 开放扩展，不内置业务树

```
Identity {
  user_id?,
  entry_id?,              // 入口
  attrs: AttrMap,         // 应用自定义：tenant、store、region…
  perm_version,
}
```

- Data Scope 按 **属性键** 过滤（`AttrBound { key, value }`），不按写死的 Tenant⊇Merchant⊇Store。
- 应用若需要组织树，自建 Module / Directory；**不**进入 `forge-core`。

### 3. Admin HTTP 绑定（示例）

- 黄金路径 `golden-path`：Auth + Admin 多入口；`basic-api` **不**依赖 Admin（裁剪证明）。
- HTTP 只装配：`CurrentUser` → `AdminPrincipal` → `AdminRuntime`。

### 4. 大而全仓库怎么放场景

- 可选 **示例 / 配方** 演示「用 attrs 做多层隔离」，标注为样本而非内核契约。
- 默认 Harness 不含任何垂直行业 Org 类型。

## 不做什么

不在 Kernel 定义 Merchant/Store/Tenant 枚举或强制三级树。

## 验收

- [x] `forge-core` 无 Tenant/Merchant/Store 类型  
- [x] Identity = user + entry + attrs  
- [x] Admin RecordScope 支持属性绑定  
- [x] `golden-path` 多入口 + attrs；`basic-api` 无 forge-admin  
- [x] `ResourceDefinition.entries` / `PermissionPolicy.require_entries` 拒绝错入口（`entry_denied`）  

