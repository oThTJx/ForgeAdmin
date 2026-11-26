# Admin 线阶段性对照（Round-1：5–7 + Django Admin）

**状态**：研究笔记，非技术选型。

## 四样本定位

| 样本 | 一句话 | 分数 |
|------|--------|------|
| Django Admin | 后端原生：注册表 + ModelAdmin 策略 | 91（Web 报告内） |
| FastAPIAdmin | 一体平台：权限码 + 数据范围 + 模块/插件 | 78 |
| Filament | 声明式 Resource/Schema，授权复用 Policy | 89 |
| Refine | 无头前端：Data/Auth/Access Provider | 85 |

## 统一 vs 独立（Admin 相关）

| 能力 | 倾向 | 依据 |
|------|------|------|
| 权限码 / Policy / can(resource,action) | **Core 统一**（API 与 Admin 共用） | 四者都需要同一语义 |
| 数据范围（行级） | **Core 或 Auth 模块** | FastAPIAdmin `Permission`；Filament query scope |
| Resource/ModelAdmin 元数据 | **Admin 模块** | Django/Filament |
| Form/Table Schema 运行时 | **Admin 模块**（可多前端消费） | Filament |
| 具体 UI（Vue/Livewire/React） | **独立适配器** | Refine 证明可换 |
| 代码生成 / 运维 / 工作流大盘 | **可选应用模块** | FastAPIAdmin 平台能力 |

## 关键设计命题（留给 Round-1 汇总）

1. Rust Admin 是「嵌入式库」还是「平台」？样本显示：**元数据+权限走库，业务模块走平台可选包**。  
2. 前端默认栈是否锁定？研究建议：**先定 Provider 级 API 契约，UI 后选**。  
3. 声明式 Schema 放后端还是前端？Filament 在后端；Refine 在前端——Rust 可输出 JSON Schema/元数据供两者。

## 下一研究

Agent 线：LangGraph → Pydantic AI → OpenAI Agents SDK。
