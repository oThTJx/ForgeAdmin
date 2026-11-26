# Round-1 深度研究名单

状态：源码已就位（SSH），审查进行中。克隆一律 `git@github.com:...`。

| # | 项目 | 线 | 本地路径 | 审查状态 | 报告 |
|---|------|----|----------|----------|------|
| 1 | Loco | Web | `references/web/loco` | 已完成 | `reviews/web/loco.md` |
| 2 | FastAPI | Web | `references/dx/fastapi` | 已完成 | `reviews/web/fastapi.md` |
| 3 | Laravel | Web | `references/web/laravel` | 已完成 | `reviews/web/laravel.md` |
| 4 | Django | Web（含 Admin） | `references/admin/django` | 已完成 | `reviews/web/django.md` |
| 5 | FastAPIAdmin | Admin | `references/admin/FastapiAdmin` | 已完成 | `reviews/admin/fastapiadmin.md` |
| 6 | Filament | Admin | `references/admin/filament` | 已完成 | `reviews/admin/filament.md` |
| 7 | Refine | Admin | `references/admin/refine` | 已完成 | `reviews/admin/refine.md` |
| 8 | LangGraph | Agent | `references/agent/langgraph` | 已完成 | `reviews/agent/langgraph.md` |
| 9 | Pydantic AI | Agent | `references/agent/pydantic-ai` | 已完成 | `reviews/agent/pydantic-ai.md` |
| 10 | OpenAI Agents SDK | Agent | `references/agent/openai-agents-python` | 已完成 | `reviews/agent/openai-agents-sdk.md` |
| 11 | Temporal | Infra | `references/infra/temporal` | 已完成 | `reviews/infra/temporal.md` |
| 12 | Langfuse | Infra | `references/infra/langfuse` | 已完成 | `reviews/infra/langfuse.md` |

## Round-1 收官

汇总报告：[`ROUND1_SYNTHESIS.md`](./ROUND1_SYNTHESIS.md)

状态：**12/12 源码审查完成**；架构 ADR 已启动 → [`architecture/`](./architecture/README.md)（仍非业务编码）。

## 建议审查顺序（执行）

1. **Web 体验三角**：Loco → FastAPI → Laravel（工程组织 / DX / Provider）
2. **完整框架 + Admin 原生**：Django（ORM/Auth/Admin 一体）
3. **Admin 四对照**：FastAPIAdmin → Filament → Refine（平台 / 声明式 / Provider）
4. **Agent Runtime 三角**：LangGraph → Pydantic AI → OpenAI Agents SDK
5. **配套基础设施**：Temporal → Langfuse（与 Agent 编排分开评价）

## 本地补充样本（非 Round-1 评分，可作对照）

已存在于 `references/`：NestJS、SQLAdmin、Axum、Cot、Salvo、Rig、rs-graph-llm、adminx 等。仅在 Round-1 结论需要对照时引用，不抢主线。
