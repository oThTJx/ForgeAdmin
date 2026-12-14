# AI 参数：部署默认 + 用途覆盖

日期：2026-12-13  
状态：草案（待审）  
范围：Admin 控制面（模型部署 / 用途路由）的可配置参数，以及网关合并生效

## 1. 问题

Forge Admin 是 **AI 网关控制面**，不是终端对话产品。对标对象是 LiteLLM / Portkey /
云厂商模型控制台一类：给部署设默认，给 RouteKey（用途）设可覆盖策略。

现状缺口：

1. 部署 `default_params` 在 Admin **几乎不可配**（保存时常写空对象）。
2. 用途路由只暴露 `temperature` / `max_output_tokens`，缺少 chat 业务关键项（尤其**思考**）。
3. 后端已有分层字段（部署默认 / 路由 params / 目标 param_overrides），但 chat 适配器对
   `call.params`（路由覆盖）**基本未应用**，控制面配置可能静默不生效。
4. `ParameterOverrides` 过瘦（仅 temperature / max_output_tokens / extra），与
   `CommonParams`（含 reasoning、top_p、seed、stop）不对齐。

## 2. 目标

1. **同一套参数模型**用于：模型部署默认、用途路由覆盖（及目标级覆盖，若 UI 需要）。
2. **Chat 思考为一等业务旋钮**（开/关 + 可选强度），不是厂商私货表单项。
3. **常用项表单 + `extra` JSON 逃生口**（改高级项的人懂 JSON）。
4. **合并真实生效**：`请求 > 用途/目标覆盖 > 部署默认`。
5. 按 Operation 显示相关项；非 chat 不硬塞思考控件。

非目标（本设计不做）：

- 终端聊天页的「用户偏好」UI。
- 为每个厂商单独做一整页私有表单。
- 复活 Filament 式 DSL / 代码生成参数表。

## 3. 参数分层与合并

```text
Protocol / adapter defaults
  < 模型部署 default_params
  < 用途路由 params  ⋃  目标 param_overrides（路由先合并目标）
  < 请求 CommonParams / provider_options
```

解析时（已有）：`ResolvedTarget.param_overrides = route.params.merge(target.param_overrides)`。

适配器应用时（本设计要补齐）：

1. 请求里已有的标量优先；
2. 否则用 `call.params`（路由/目标合并结果）；
3. 否则用 `deployment.default_params`；
4. `extra`：部署默认先垫底，路由/目标 `extra` 同键覆盖；请求 `provider_options` 仍走既有 namespaced 合并，且不得覆盖保留键。

空值语义：**字段缺省 / null = 不覆盖下层**（继承）。UI 用「留空 = 继承」表达，不用魔法数字。

## 4. 参数模型

扩展控制面 `ParameterOverrides`，与请求侧 `CommonParams` 对齐到可配置子集：

| 字段 | 类型 | 说明 |
|------|------|------|
| `temperature` | `f64?` | 采样温度 |
| `top_p` | `f64?` | 核采样（进「更多」） |
| `seed` | `i64?` | 可复现（进「更多」/JSON 亦可） |
| `max_output_tokens` | `u32?` | 最大输出 |
| `stop` | `string[]?` | 停止序列（高级 / JSON 优先也可） |
| `reasoning` | `Value?` | **思考**：见下节规范化形状 |
| `extra` | `object?` | 厂商扩展 / 逃生口 |

`response_schema` 仍属**请求/用途契约**，本阶段不进部署默认表单（避免把 schema 配死在模型上）；若路由需要强制 JSON schema，可后续单开。

### 4.1 思考（reasoning）规范化

控制面存统一形状（写入 `reasoning`），适配器映射到上游：

```json
{ "enabled": true, "effort": "medium" }
```

或关：

```json
{ "enabled": false }
```

可选：`budget_tokens`（整数），有则适配器映射到支持预算的上游。

映射约定（适配器职责）：

| 适配器族 | `enabled=false` | `enabled=true` |
|----------|-----------------|----------------|
| OpenAI chat / responses | 不传 reasoning 类字段 | `effort` → `reasoning_effort`；无 effort 则传上游默认开思考语义（若模型支持） |
| Anthropic messages | 不传 thinking | `budget_tokens` 或由 effort 映射到 budget |
| 通义 / 百炼兼容 | `enable_thinking: false` | `enable_thinking: true`（+ 预算若有） |

字符串形式的 `reasoning`（历史/`effort` 单值）仍可被适配器接受，与现有
`apply_reasoning` 兼容；新 Admin UI 只读写对象形状。

## 5. Admin UI

共用组件：`AiParamEditor`（建议放在 `modules/infra/ai/`）。

### 5.1 模型部署（默认）

区块标题：**默认参数**（随 Operation 切换字段）。

**Chat / 兼容对话类：**

| UI | 绑定 | 必填 |
|----|------|------|
| 温度 | `temperature` | 否 |
| 最大输出 | `max_output_tokens` | 否 |
| 思考 | Switch → `reasoning.enabled`；开时 Select effort | 否 |
| 更多：top_p | `top_p` | 否 |
| 高级 JSON | `extra`（monaco/textarea + JSON parse） | 否 |

**Embedding / rerank / translation / media：**

- 仅展示该 Operation 有意义的标量（若暂无强类型业务项，则 **只保留 JSON `extra`** + 说明）。
- 不展示「思考」。

保存：写入 `deployment.default_params`（不再固定 `{}`）。

### 5.2 用途路由（覆盖）

区块标题：**参数覆盖**；文案明确「留空则继承所选部署默认」。

字段同 5.1（按路由 `operation` 过滤）。

可选增强（本阶段建议做）：

- 当路由仅绑定**一个**启用目标时，只读展示「当前生效预览」（合并后的温度/思考等），避免猜。
- 多目标时不做错误的全局预览；目标级 `param_overrides` UI **本阶段可不做**（后端字段保留）。

预算 / 提示词 / 准入仍在「绑定」区，不属于参数模型。

### 5.3 JSON 逃生口规则

- 必须是 object；非法 JSON 阻止保存。
- 保留键拒绝：`model`、`messages`、`input`、`prompt`、认证相关键（与适配器 `RESERVED_BODY_KEYS` 对齐的前端提示即可；最终仍由适配器 fail closed）。
- 不在 UI 里假装校验所有厂商键——未知键允许进入 `extra`，由适配器在请求时拒绝或透传（维持现有 adapter 策略）。

## 6. 后端改动要点

1. **扩展** `forge_model::ParameterOverrides`（+ serde 兼容：旧数据仅有三字段仍可反序列化）。
2. **`merge`**：对新增字段做 `or`；`extra` 改为浅合并（over 键覆盖 base 键），而非整包替换——若担心行为变化，可文档化为「路由 extra 整包替换部署 extra」并在 UI 提示；**推荐浅合并**更符合「覆盖」。
3. **适配器**：`apply_temperature_top_p_seed` / `resolved_max_output_tokens` / reasoning / extra 读取链补上 `call.params`。
4. **思考映射**：在 `apply_reasoning`（或并列 helper）识别 `{enabled, effort, budget_tokens}`。
5. Admin API 无新路径；仍走现有 models/routes upsert。
6. 前端 `AiParameterOverrides` 类型与表单编解码对齐。

## 7. 测试

- 单元：`ParameterOverrides::merge`（含 reasoning / extra 浅合并）。
- 适配器：路由覆盖温度与思考在 body 中生效；部署默认在无覆盖时生效；请求优先。
- 前端：`AiParamEditor` 编解码；模型保存带 `default_params`；路由保存带 `params.reasoning`。
- 回归：旧路由仅 temperature 的 JSON 仍可读可写。

## 8. 滚动落地顺序

1. 扩展 `ParameterOverrides` + merge + 适配器读取链（否则 UI 配了也不生效）。
2. 共用 `AiParamEditor`；模型部署页接入默认参数。
3. 用途路由页用同一编辑器替换现有两字段。
4. 思考映射单测（OpenAI / Anthropic / 通义路径至少各一条或表驱动）。
5. 文档：`docs/ops/AI-MODEL-GATEWAY.md` 补「参数分层」一小节；`AI-PLATFORM.md` 一句交叉引用。

## 9. 开放问题（实现前可默认如下）

| 问题 | 默认决定 |
|------|----------|
| 目标级 param_overrides UI | 本阶段不做 |
| extra 合并：浅合并 vs 整包 | 浅合并 |
| seed/stop 是否进表单 | seed/stop 仅 JSON；top_p 进「更多」 |
| 多目标生效预览 | 本阶段仅单启用目标时预览 |

---

审阅通过后进入实现计划（writing-plans），再改代码。
