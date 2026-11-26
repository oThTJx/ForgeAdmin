# 审查报告：FastAPI

| 字段 | 值 |
|------|----|
| 路径 | `references/dx/fastapi` |
| HEAD | `05e6df7` |
| 远程 | `git@github.com:tiangolo/fastapi.git` |
| 许可证 | MIT |
| 领域 | Web API 框架 / 开发体验样本（Python） |
| 日期 | 2026-11-26 |

## 1. 定位

FastAPI 是 **类型驱动 API 框架**：在 Starlette 之上用签名分析 + Pydantic 生成参数校验、依赖图与 OpenAPI。

- **解决**：低样板的参数声明、依赖注入、文档与运行时校验一致性。
- **不解决**：ORM、Admin、Job、完整应用脚手架（这些留给「完整框架」样本）。
- **样本价值**：Web 线的 **DX 金标准**；Rust 侧要回答的是「宏/Trait/Extractor 能否逼近同等体验」，而不是移植 Python 装饰器。

## 2. 模块边界（证据）

`fastapi/` 包核心文件：

| 文件 | 职责 |
|------|------|
| `applications.py` | `FastAPI` 应用 |
| `routing.py` | `APIRouter`、请求 handler 装配 |
| `dependencies/models.py` | `Dependant` 树节点 |
| `dependencies/utils.py` | `get_dependant` / `solve_dependencies` |
| `params.py` / `param_functions.py` | `Path`/`Query`/`Body`/`Depends` |
| `openapi/` | Schema 与文档 UI |
| `security/` | OAuth2 / API Key 等 |
| `exception_handlers.py` | 校验/HTTP 异常 |

边界干净：**框架不拥有 ORM/Admin**；扩展靠依赖与中间件。

## 3. 核心调用链：请求 → 依赖求解 → Handler

### 3.1 编译期（路由注册）：签名 → `Dependant` 树

`get_dependant` 遍历函数参数：遇到 `Depends` 则递归构建子依赖；否则归入 path/query/header/cookie/body 字段。

```305:383:references/dx/fastapi/fastapi/dependencies/utils.py
def get_dependant(...) -> Dependant:
    dependant = Dependant(call=call, name=name, path=path, ...)
    endpoint_signature = get_typed_signature(call)
    for param_name, param in signature_params.items():
        param_details = analyze_param(...)
        if param_details.depends is not None:
            sub_dependant = get_dependant(...)  # 递归
            dependant.dependencies.append(sub_dependant)
            continue
        # Request/Response/BackgroundTasks/SecurityScopes 等非字段参数
        # 或 path/query/body ModelField
```

`Dependant` 数据结构（依赖图 + 参数桶）：

```35:56:references/dx/fastapi/fastapi/dependencies/models.py
@dataclass(slots=True)
class Dependant:
    path_params: list[ModelField] = ...
    query_params: list[ModelField] = ...
    # header/cookie/body ...
    dependencies: list["Dependant"] = ...
    call: Callable[..., Any] | None = None
    use_cache: bool = True
    scope: Literal["function", "request"] | None = None
    # ...
```

另有 **scope 约束**：`request` 作用域依赖不能依赖 `function` 作用域子依赖（`DependencyScopeError`，utils.py 339–352）——生命周期被类型化进图里。

### 3.2 运行期：`solve_dependencies`

`routing.py` 的 `get_request_handler` 调用 `solve_dependencies`（约 528、847、2391 行）。求解器：

1. 深度优先解析子依赖  
2. 支持 `dependency_overrides`（测试替换）  
3. `use_cache` + cache key（含 OAuth scopes）避免重复执行  
4. 生成器依赖接入 `AsyncExitStack`（请求/函数两级 stack）

```671:750:references/dx/fastapi/fastapi/dependencies/utils.py
async def solve_dependencies(...) -> SolvedDependency:
    for sub_dependant in dependant.dependencies:
        # overrides → 重建 sub_dependant
        solved_result = await solve_dependencies(...)  # 递归
        # cache / gen callable / 普通 call
```

### 3.3 与 OpenAPI 同源

同一套 `Dependant` / `ModelField` 供运行时校验与 `openapi/` 文档生成——**单一事实来源**，这是 DX 的关键，不是「另写一份 Swagger」。

## 4. 扩展机制

| 机制 | 作用 |
|------|------|
| `Depends` / `Security` | 组合复用认证、DB session、服务 |
| `dependency_overrides` | 测试与局部替换 |
| `APIRouter.include_router` | 模块化路由树 |
| 中间件 / 异常处理器 | 横切与错误形状 |
| 生命周期 `scope` | 依赖存活范围 |

**没有** Laravel Service Provider / Nest Module 那种应用级 IoC 容器；「容器」就是 **每请求求解的依赖图**。

## 5. 测试与工程

- `tests/` 下约 **550** 个 `test_*.py`  
- CI：`test.yml`、`publish.yml`、docs、依赖守卫等多工作流  
- 与 Starlette / Pydantic 版本兼容层在 `_compat/`

## 6. 维度评分（Web API DX 领域内）

| 维度 | 分 | 证据一句 |
|------|----|----------|
| 架构设计 | 19/20 | Dependant 图 + OpenAPI 同源，边界克制 |
| 核心实现 | 18/20 | solve_dependencies 含 cache/override/scope/exit stack |
| 测试质量 | 14/15 | 测试体量大、覆盖参数与安全场景 |
| 安全性 | 12/15 | security 模块完整；应用级授权仍靠用户代码 |
| 扩展能力 | 9/10 | Depends 组合极强；无 Provider 注册总线 |
| 工程质量 | 9/10 | CI 与发布流程成熟 |
| 文档质量 | 5/5 | 文档与示例是标杆 |
| 可维护性 | 4/5 | `routing.py` 体量大，但是中心化可预期 |
| **合计** | **90/100** | |

## 7. 对 Rust 底座的启示（研究结论，非选型）

**值得吸收的思想**

1. **签名/类型 → 参数与依赖图**（Rust：Extractor + 过程宏 / 类型状态）  
2. **运行时校验与 OpenAPI 同源**  
3. **依赖可覆盖（测试友好）**  
4. **依赖生命周期 scope**（勿让长生命周期依赖挂短生命周期资源）  
5. **框架保持瘦**：不做 Admin/ORM，留给其他样本线

**Rust 映射时的开放问题（留给 Round-1 汇总）**

- Axum Extractor 是否足够，还是需要额外 `Depends`-like 宏层？  
- 如何在无 Python `inspect` 的情况下生成 OpenAPI 且少样板？  
- 请求级 vs 应用级依赖：Loco `AppContext` vs FastAPI `Dependant` 如何分工？

**刻意不学**

- 把整个应用做成「隐式全局 app 单例」  
- 用动态语言反射换取无法静态保证的魔法（Rust 应偏向编译期错误）

## 8. 待深入

- [ ] `get_request_handler` 错误响应形状与校验错误序列化  
- [ ] WebSocket / Streaming / SSE 路径与 HTTP 依赖求解差异  
- [ ] 与 NestJS（Module/Guard）对照：模块边界 vs 函数依赖图
