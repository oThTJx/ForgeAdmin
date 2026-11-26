# Web 线阶段性对照（Round-1 前 4 项）

**状态**：研究笔记，非技术选型。  
**已审**：Loco、FastAPI、Laravel、Django。

## 能力拆解：统一 vs 独立

| 能力 | 样本来源 | 倾向 |
|------|----------|------|
| Boot / 进程角色 | Loco `StartMode` | **Core 统一** |
| 应用级模块注册 | Laravel Provider 两阶段 | **Core 统一**（Rust 用 trait/注册表，慎 IoC 运行时） |
| 请求级依赖与校验 | FastAPI `Dependant` | **Core 统一**（与 OpenAPI 同源） |
| 共享基础设施句柄 | Loco `AppContext` | **Core 统一**（可与 Provider 并存：Provider 填 Context） |
| 中间件管道 | 四者皆有 | **Core 统一** |
| 授权原语 | Laravel Gate / Django Permission | **Core 统一**（Admin/API 共用） |
| Admin 策略对象 | Django `ModelAdmin` | **Admin 模块**（依赖 Core 的 Model 元数据与 Auth） |
| ORM 选型 | Loco SeaORM / Django ORM / Eloquent | **适配器**，Round-1 不锁 |
| HTTP 运行时 | Axum / Starlette / 自研 | **适配器**，Round-1 不锁 |

## 三个「依赖」模型不要混为一谈

1. **应用级 Container/Provider**（Laravel）— 组装系统  
2. **请求级依赖图**（FastAPI）— 组装一次调用  
3. **固定 Context 结构体**（Loco）— 显式共享句柄  

Rust 底座很可能需要 **1 的模块边界 + 2 的 DX + 3 的显式性**，而不是单选。

## 下一研究焦点（仍属研究）

- Admin 线：FastAPIAdmin → Filament → Refine（平台 / 声明式 / Provider）  
- 再回头看 Django Admin 与 Filament Resource 的映射表
