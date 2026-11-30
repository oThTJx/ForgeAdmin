# 审查报告：Filament

| 字段 | 值 |
|------|----|
| 路径 | `references/admin/filament` |
| HEAD | `1eb10d5` |
| 远程 | `git@github.com:filamentphp/filament.git` |
| 许可证 | MIT |
| 领域 | 声明式管理后台组件体系（PHP / Laravel / Livewire） |
| 日期 | 2026-11-26 |

## 1. 定位

Filament 是 **挂在 Laravel 上的声明式 Admin UI 框架**：用 Resource / Schema / Table / Action / Widget 组合页面，而不是手写每个 CRUD 视图。

- **解决**：后台开发体验——表单、表格、关系管理、通知、多 Panel。
- **不解决**：独立于 Laravel 的多后端前端（Refine）；完整「中后台业务平台」模块集（FastAPIAdmin）。
- **样本价值**：Admin 线的 **DX 标杆**——「配置组合 > 每次重做页面」。

## 2. 模块边界（证据）

`packages/` 分包：

| 包 | 职责 |
|----|------|
| `panels` | Panel、Resource、Pages、PanelProvider |
| `forms` / `schemas` | 表单 Schema |
| `tables` | 表格、过滤、列 |
| `infolists` | 只读信息展示 |
| `actions` | 行/批量/页级操作 |
| `notifications` / `widgets` | 通知与仪表盘 |
| `support` | 共享与安装命令 |
| `spatie-*` | 可选生态插件 |

依赖方向：Panel 组装 Resources；Resource 声明 form/table；授权委托 Laravel Policy。

## 3. 核心抽象与调用链

### 3.1 Panel 注册（Laravel Provider）

```8:17:references/admin/filament/packages/panels/src/PanelProvider.php
abstract class PanelProvider extends ServiceProvider
{
    abstract public function panel(Panel $panel): Panel;

    public function register(): void
    {
        Filament::registerPanel(
            fn (): Panel => $this->panel(Panel::make()),
        );
    }
}
```

与 Laravel 研究结论衔接：**Admin 面板本身是一个 ServiceProvider**。

### 3.2 Resource：声明式页面骨架

```22:72:references/admin/filament/packages/panels/src/Resources/Resource.php
abstract class Resource
{
    // BelongsToTenant, HasAuthorization, HasNavigation, HasPages, HasRoutes…
    public static function form(Schema $schema): Schema { return $schema; }
    public static function infolist(Schema $schema): Schema { return $schema; }
    public static function table(Table $table): Table { return $table; }
}
```

开发者覆盖 `form` / `table` / `infolist`，框架生成 List/Create/Edit/View 页。`getEloquentQuery()` 文档明确要求按权限/租户收窄查询（安全注释写在源码里，94–97 行）。

### 3.3 授权：委托 Laravel Policy

`HasAuthorization`（`Resource/Concerns/HasAuthorization.php`）：

- CRUD 动作映射 `viewAny` / `create` / `update` / `view` / `delete`…  
- 批量动作用 `*Any()` 性能路径；可切回逐条授权  
- 自定义 Action 需显式 `authorize` / `visible` / `hidden`  
- 源码注释强调：**安全责任在 Policy，不是 Resource 魔法**

这与 Django `has_*_permission`、FastAPIAdmin 权限码是 **同一问题的第三种表达**：Filament 选择复用宿主框架的 Gate/Policy。

### 3.4 页面与关系

`Resources/Pages/*`：ListRecords / CreateRecord / EditRecord / ViewRecord；Relation Managers 处理关联表——对应 Django Inline，但交互是 Livewire 组件化。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| 覆盖 Resource 静态方法 | 声明 UI |
| Schema 组件组合 | 字段、布局、校验 |
| Action / BulkAction | 业务操作 |
| RelationManager | 关联 CRUD |
| Widget | Dashboard |
| Panel 多实例 | 多后台（如 admin/app） |
| Macroable | 运行时扩展 |
| Spatie 插件包 | 媒体/标签/设置等 |

## 5. 测试与工程

- Monorepo 分包；与 Laravel 测试体系结合  
- 代码生成器丰富（`Commands/FileGenerators/Resources/...`）  
- 强依赖 Livewire + Eloquent——移植到非 PHP 要抽 **概念** 而非代码

## 6. 维度评分（声明式 Admin DX）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 18/20 | 分包清晰；Resource 职责单一 |
| 核心实现 | 17/20 | Schema/Table/Auth 钩子完整；绑定 Laravel |
| 测试质量 | 12/15 | 生态成熟（未逐包统计） |
| 安全性 | 14/15 | Policy 委托 + query scoping 文档化 |
| 扩展能力 | 10/10 | Action/Relation/Panel/插件齐全 |
| 工程质量 | 9/10 | 分包与生成器专业 |
| 文档质量 | 5/5 | 文档与演示强 |
| 可维护性 | 4/5 | PHP/Livewire 特性重，概念可迁移性中等 |
| **合计** | **89/100** | |

## 7. 对 Rust 底座的启示

**值得吸收**

1. **Resource = 模型 + form/table/infolist/action 声明**（对齐 Django ModelAdmin，但更「组件 Schema」）  
2. **授权复用宿主 Policy/Gate**，Admin 不另搞一套互不相通的权限  
3. **多 Panel** 隔离不同后台受众  
4. **生成器产出可改的声明代码**，不是不可逃逸的黑盒低代码  

**Rust 映射开放问题**

- Schema 用类型/builder 还是宏？  
- UI 用 SSR/HTMX、还是分离前端只吃 Resource 元数据 API？  

**刻意不学**：把 Livewire 会话态 UI 当作唯一形态。

## 8. 待深入

- [ ] Form Schema 组件树与校验管线  
- [ ] Table 过滤/排序与 Eloquent 转换  
- [ ] Tenancy 全局作用域与 Resource 覆盖关系
