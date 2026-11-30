# 审查报告：Laravel Framework

| 字段 | 值 |
|------|----|
| 路径 | `references/web/laravel` |
| HEAD | `321caf7` |
| 远程 | `git@github.com:laravel/framework.git` |
| 许可证 | MIT |
| 领域 | Web 完整框架 / 模块注册与 IoC（PHP） |
| 日期 | 2026-11-26 |

## 1. 定位

Laravel Framework 是 **组件化完整框架**：`Illuminate\*` 分包（Container、Http、Database、Queue、Auth、Events…），由 `Application` + `ServiceProvider` 组装成可运行应用。

- **解决**：大型业务系统的依赖组织、模块注册、横切（中间件/事件）、队列与授权策略。
- **不解决**：Admin 声明式 UI（交给 Filament）；Agent Runtime。
- **样本价值**：相对 Loco 的「固定 AppContext」，Laravel 展示 **可注册、可延迟、可替换的服务容器**；相对 FastAPI，它是 **应用级 IoC**，不是仅请求级依赖图。

## 2. 模块边界（证据）

`src/Illuminate/` 按能力分包（Auth、Cache、Container、Database、Events、Filesystem、Foundation、Http、Queue、Routing、Validation…）。`Foundation\Application` 继承/组合 Container，作为进程级根容器。

依赖方向：**Contracts 定义接口 → 各包实现 → Provider 向 Application 注册绑定**。业务应用依赖 Contract，不依赖具体驱动。

## 3. 核心调用链

### 3.1 服务注册：`register` →（可选）`boot`

```891:933:references/web/laravel/src/Illuminate/Foundation/Application.php
public function register($provider, $force = false)
{
    // ...
    $provider->register();
    // 支持 provider 上的 $bindings / $singletons 属性批量绑定
    // ...
    if ($this->isBooted()) {
        $this->bootProvider($provider);
    }
    return $provider;
}
```

两阶段生命周期：

1. **register**：只绑容器，避免依赖尚未注册的服务  
2. **boot**：所有 provider 注册完后，再解析依赖并启动（`bootProvider` 调用 `boot()` + booting/booted 回调，1154–1163 行）

`registerConfiguredProviders`（871–881）：框架 Provider → 包发现（PackageManifest）→ 应用 Provider，顺序可控。

### 3.2 容器解析：`bind` / `make` / `resolve`

```359:387:references/web/laravel/src/Illuminate/Container/Container.php
public function bind($abstract, $concrete = null, $shared = false)
{
    // Closure 或类名 → bindings[$abstract]
}
```

```907:954:references/web/laravel/src/Illuminate/Container/Container.php
protected function resolve($abstract, $parameters = [], $raiseEvents = true)
{
    // alias → contextual concrete → singleton 缓存
    // build 时递归解析构造依赖
    // extenders 装饰 → shared 则写入 instances
}
```

另有 **Attributes**（`Container/Attributes/*`）：`Auth`、`Config`、`CurrentUser` 等在反射参数上声明解析策略——接近 FastAPI 参数注入，但是挂在 **容器反射** 上。

### 3.3 HTTP：Kernel → Pipeline → Router

```138:176:references/web/laravel/src/Illuminate/Foundation/Http/Kernel.php
public function handle($request)
{
    try {
        $response = $this->sendRequestThroughRouter($request);
    } catch (Throwable $e) {
        $this->reportException($e);
        $response = $this->renderException($request, $e);
    }
    $this->app['events']->dispatch(new RequestHandled($request, $response));
    return $response;
}

protected function sendRequestThroughRouter($request)
{
    $this->app->instance('request', $request);
    $this->bootstrap();
    return (new Pipeline($this->app))
        ->send($request)
        ->through(/* global middleware */)
        ->then($this->dispatchToRouter());
}
```

模式：**管道式中间件 + 终端路由分发**；异常统一 report/render；请求结束有 `terminate` 与事件。

### 3.4 授权：Gate / Policy

`Illuminate\Auth\Access\Gate`：`define` / `allows` / `authorize`——能力名与回调/Policy 类绑定，和 HTTP 中间件、Blade、Controller 共用同一套授权语义。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| ServiceProvider | 模块入口：register/boot、publish、defer |
| Container bind/singleton/extend | 替换与装饰实现 |
| PackageManifest | 包自动发现 |
| Pipeline middleware | 请求横切 |
| Event / Listener / Bus | 解耦副作用 |
| Gate / Policy | 授权扩展点 |
| Facade | 静态代理到容器（Rust **不必照搬**；学的是「门面背后仍是可替换绑定」） |

`DeferrableProvider` + `provides()`：延迟加载，降低启动成本。

## 5. 测试与工程

- `tests/` 约 **1023** 个 `*Test.php`  
- 分包可独立理解；Contracts 便于 mock  
- 许可证 MIT；PHP ^8.3

## 6. 维度评分（完整 Web 框架领域内）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 19/20 | Provider 两阶段 + Contracts 分包极清晰 |
| 核心实现 | 17/20 | Container/Kernel/Pipeline 成熟；动态语言有运行时成本 |
| 测试质量 | 14/15 | 测试体量大 |
| 安全性 | 13/15 | CSRF/Auth/Gate 一等公民；仍依赖应用正确配置 |
| 扩展能力 | 10/10 | Provider/Container/Event/Gate 是标杆 |
| 工程质量 | 9/10 | 分包与发布体系成熟 |
| 文档质量 | 5/5 | 文档生态强 |
| 可维护性 | 4/5 | 魔法（Facade/魔术方法）增加心智负担 |
| **合计** | **91/100** | |

## 7. 对 Rust 底座的启示（研究结论，非选型）

**值得吸收**

1. **模块 = Provider**：`register`（绑契约）与 `boot`（用契约）分离  
2. **接口（Contract）驱动**，驱动可替换  
3. **Pipeline 中间件** 与终止回调  
4. **Gate/Policy 式授权**与路由解耦  
5. **延迟 Provider** 控制启动面

**与已审样本对照**

| | Loco | FastAPI | Laravel |
|--|------|---------|---------|
| 依赖组织 | 固定 `AppContext` 字段 | 请求级 `Dependant` 图 | 应用级 Container |
| 模块注册 | `Hooks` / `Initializer` | `APIRouter` 组合 | `ServiceProvider` |
| 适合 Rust | 易映射为 struct + trait | 易映射 Extractor/宏 | 需谨慎：完整 IoC 运行时成本高 |

**Rust 建议研究方向（仍非定稿）**：用 **trait 对象 / 泛型 Provider 注册表** 吸收 Laravel 的模块边界，用 **编译期组装** 吸收其「可替换」思想，避免 PHP 式全局 Facade。

**刻意不学**：Facade 静态魔法；过度 Service Locator 反模式。

## 8. 待深入

- [ ] Queue 与 Scheduler 的失败重试契约  
- [ ] Eloquent 与迁移工具链边界  
- [ ] 与 NestJS Module/DI 的对照（同属应用级 DI）
