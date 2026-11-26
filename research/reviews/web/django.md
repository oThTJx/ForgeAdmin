# 审查报告：Django

| 字段 | 值 |
|------|----|
| 路径 | `references/admin/django` |
| HEAD | `baa7a80` |
| 远程 | `git@github.com:django/django.git` |
| 许可证 | BSD-3-Clause |
| 领域 | Web 完整框架 + **原生 Admin**（跨 Web/Admin 两线） |
| 日期 | 2026-11-26 |

## 1. 定位

Django 是 **batteries-included 完整框架**：ORM、Auth、Session、Cache、Forms、Signals、Management Commands，以及 **一等公民 Admin**。

- **解决**：业务模型与管理界面、权限、迁移同属一个框架语义。
- **不解决**：现代 SPA Admin 的前端 Provider（Refine）；声明式 Livewire 式 UI（Filament）。
- **样本价值**：证明 Admin 不必外挂成「另一套 CRUD 生成器」，可以是 **Model 注册 + ModelAdmin 策略对象**；对 Rust 底座要回答「Admin 模块是否应与 ORM/Auth 同语义层」。

> 本报告侧重：**请求中间件链、Auth 权限、Admin 注册机制**。ORM/Migration 细节留待下一轮补刀。

## 2. 模块边界（证据）

| 区域 | 职责 |
|------|------|
| `django.core.handlers` | WSGI/ASGI、中间件链 |
| `django.contrib.auth` | User、Permission、Group、Backend |
| `django.contrib.admin` | `AdminSite`、`ModelAdmin`、filters/actions/inlines |
| `django.db` | ORM / migrations（本轮略） |
| `django.apps` | AppConfig 注册 |

Admin 在 `contrib` 中，但是 **深度依赖** Model `_meta`、Auth permission、URL 与模板——耦合是刻意的「完整框架」选择。

## 3. 核心调用链

### 3.1 HTTP：中间件洋葱 + get_response

```27:104:references/admin/django/django/core/handlers/base.py
def load_middleware(self, is_async=False):
    # reversed(settings.MIDDLEWARE) 外包内
    # 支持 sync/async capable 适配
    # process_view / process_template_response / process_exception 分槽
    self._middleware_chain = handler
```

```138:152:references/admin/django/django/core/handlers/base.py
def get_response(self, request):
    set_urlconf(settings.ROOT_URLCONF)
    response = self._middleware_chain(request)
    # ...
    return response
```

与 Laravel Pipeline、Loco Tower layer **同构**：有序洋葱 + 视图终端。Django 额外把 view/template/exception 钩子分槽，而不是单一 `handle($req, $next)`。

### 3.2 Auth：Backend + Permission 字符串

`ModelBackend`（`contrib/auth/backends.py`）：

- `authenticate`：按 USERNAME_FIELD 取用户 + **抗时序攻击**的密码校验  
- 权限：`app_label.codename` 集合，来自 user_permissions ∪ group；superuser 短路全开  
- `has_perm`：要求 `is_active`

权限模型是 **字符串码 + Group**，不是 Filament 式 Resource policy，也不是菜单树 RBAC（FastAPIAdmin 那类）。Admin 的 `has_*_permission` 建立在这套码之上。

### 3.3 Admin：注册表 + ModelAdmin 策略

**注册**（`AdminSite.register`）：

```95:149:references/admin/django/django/contrib/admin/sites.py
def register(self, model_or_iterable, admin_class=None, **options):
    admin_class = admin_class or ModelAdmin
    # 拒绝 abstract / composite PK / 重复注册
    # options → 动态 subclass
    self._registry[model] = admin_class(model, self)
```

要点：

1. **注册中心** `_registry: Model → ModelAdmin 实例`  
2. 可 `admin_class` 或 kwargs 现场生成子类  
3. `check()` 对定制 ModelAdmin 跑系统检查  

**ModelAdmin**（`options.py` 689+）不是「自动表单」黑盒，而是策略袋：

- 展示：`list_display` / `list_filter` / `search_fields` / `date_hierarchy`  
- 编辑：自定义 form 模板、`inlines`  
- 操作：`actions`  
- 权限：`has_add/change/delete/view_permission`（与 Auth 联动）  
- URL：`get_urls()` 生成 changelist/add/history/delete… 并经 `admin_site.admin_view` 包装（登录与权限）

Inline 实例化时按请求权限裁剪（754–768 行）——**UI 结构随权限变化**。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| `AdminSite.register` / `@admin.register` | 模型挂载 |
| 子类化 `ModelAdmin` | 列表/表单/Action/Filter/Inline |
| Auth Backend | 可替换认证/权限来源 |
| Middleware 列表 | 有序横切 |
| AppConfig / Signals | 应用级装配与事件 |
| System checks | 启动前配置校验 |

Unfold 等项目的价值在于 **不推翻** 这套注册机制，只换皮肤与 Widget——说明核心抽象稳定。

## 5. 测试与工程

- `tests/admin_*` 多套目录（约 14 个 admin 相关测试包）  
- 框架级测试体量巨大；Admin 有专门 checks（`admin/checks.py`）  
- BSD 许可；同步/异步双栈 handler

## 6. 维度评分

> Web 完整框架 + Admin 原生：综合分；Admin 专项在报告结语单列启示。

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 18/20 | App/contrib 清晰；Admin 与 ORM 刻意耦合 |
| 核心实现 | 18/20 | 中间件适配、权限缓存、Admin URL/权限包装扎实 |
| 测试质量 | 14/15 | admin 专项 + checks |
| 安全性 | 14/15 | 时序安全密码、权限码、admin_view 包装 |
| 扩展能力 | 9/10 | ModelAdmin 钩子丰富；前端仍偏服务端模板 |
| 工程质量 | 9/10 | 长期工程纪律 |
| 文档质量 | 5/5 | 文档标杆 |
| 可维护性 | 4/5 | 历史包袱与双栈增加复杂度 |
| **合计** | **91/100** | |

## 7. 对 Rust 底座的启示（研究结论，非选型）

**值得吸收**

1. **Admin = 注册表 + 每模型策略对象**（非仅代码生成一次性 CRUD）  
2. **Permission 码与 Group** 作为框架原语，Admin/API 共用  
3. **System checks**：错误配置在启动失败，而非运行时才爆  
4. **Inline / Action / Filter** 作为一等扩展点（后续对照 Filament Schema）

**应独立成模块的信号**

- 完整 Admin UI 渲染（模板/SPA）与 Core 可分离，但 **Resource 元数据与权限语义** 宜靠近 Auth  
- 与 Refine 对照：Django 是「后端拥有 Admin」；Refine 是「前端 Provider 适配任意后端」——Rust 底座可能需要 **两边的接口**，而不是选边

**与 Web 已审三角对照**

| 能力 | Loco | FastAPI | Laravel | Django |
|------|------|---------|---------|--------|
| 依赖 | AppContext | Dependant | Container | Settings + Apps（偏全局） |
| 模块 | Hooks | Router | Provider | AppConfig |
| Admin | 无 | 无 | 无（Filament） | **原生 ModelAdmin** |
| 权限 | 偏 AuthN | 用户自建 | Gate/Policy | Permission/Group |

**刻意不学**：强制服务端模板 Admin 作为唯一形态；全局 settings 单例过度使用（Rust 更适合显式 Context）。

## 8. 待深入

- [ ] Migration 自动检测与状态表  
- [ ] `admin_view` 与 CSRF/login 完整包装链  
- [ ] ContentType 框架与通用权限的代价  
- [ ] 与 Filament Resource / FastAPIAdmin 模块裁剪对照（下一 Admin 轮）
