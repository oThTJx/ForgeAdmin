# AI 参数部署默认 + 用途覆盖 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 让模型部署默认参数与用途路由覆盖在 Admin 可配、在网关真实生效，并把 chat「思考」做成一等业务旋钮。

**Architecture:** 扩展 `ParameterOverrides`（对齐 CommonParams 可配置子集 + `reasoning` 对象），merge 支持浅合并 `extra`；适配器读取链改为 `请求 > call.params > deployment.default_params`；Admin 共用 `AiParamEditor` 接入模型页与用途页。

**Tech Stack:** Rust (`forge-model`, `forge-model-providers`), React/Ant Design (`forge-admin-web`), Vitest

**Spec:** `docs/superpowers/specs/2026-12-13-ai-param-defaults-overrides-design.md`

## Global Constraints

- 控制面语义：部署默认 → 用途覆盖 → 请求；留空/null = 继承
- 思考存统一 `{ enabled, effort?, budget_tokens? }`，适配器映射厂商
- 常用表单 + `extra` JSON；目标级 param_overrides UI 本阶段不做
- 不提交 git commit，除非用户明确要求
- 词汇：Module / Bundle / Profile / Seam / Contribution

## File map

| File | Responsibility |
|------|----------------|
| `crates/runtime/forge-model/src/snapshot.rs` | `ParameterOverrides` 字段 + `merge` + `EMPTY_*` |
| `crates/runtime/forge-model/tests/parameter_overrides.rs` | merge / serde 单测 |
| `crates/adapters/forge-model-providers/src/common.rs` | 标量/extra/reasoning 读取链 + thinking 映射 |
| `crates/adapters/forge-model-providers/tests/*.rs` | 覆盖生效与思考映射 |
| `apps/forge-admin/web/src/modules/infra/ai/types.ts` | `AiParameterOverrides` |
| `apps/forge-admin/web/src/modules/infra/ai/params.ts` | 编解码 / 校验 helpers |
| `apps/forge-admin/web/src/modules/infra/ai/AiParamEditor.tsx` | 共用参数编辑器 |
| `apps/forge-admin/web/src/modules/infra/ai/models/page.tsx` | 部署 `default_params` |
| `apps/forge-admin/web/src/modules/infra/ai/routes/page.tsx` | 路由 `params` |
| `apps/forge-admin/web/tests/pages/ai-params.test.tsx` | 前端 helper + 编辑器 |
| `docs/ops/AI-MODEL-GATEWAY.md` | 参数分层一小节 |

---

### Task 1: 扩展 ParameterOverrides + merge

**Files:**
- Modify: `crates/runtime/forge-model/src/snapshot.rs`
- Create: `crates/runtime/forge-model/tests/parameter_overrides.rs`

**Interfaces:**
- Produces: `ParameterOverrides { temperature, top_p, seed, max_output_tokens, stop, reasoning, extra }`；`merge(&self, over) -> Self`（标量 `or`；`stop` 非空覆盖；`extra` 浅合并）

- [ ] **Step 1: 写失败测试**

```rust
// crates/runtime/forge-model/tests/parameter_overrides.rs
use forge_model::ParameterOverrides;
use serde_json::json;

#[test]
fn merge_prefers_override_scalars_and_shallow_merges_extra() {
    let base = ParameterOverrides {
        temperature: Some(0.2),
        top_p: Some(0.9),
        max_output_tokens: Some(1024),
        reasoning: Some(json!({"enabled": false})),
        extra: Some(json!({"a": 1, "b": 2})),
        ..Default::default()
    };
    let over = ParameterOverrides {
        temperature: Some(0.7),
        reasoning: Some(json!({"enabled": true, "effort": "high"})),
        extra: Some(json!({"b": 3, "c": 4})),
        ..Default::default()
    };
    let m = base.merge(&over);
    assert_eq!(m.temperature, Some(0.7));
    assert_eq!(m.top_p, Some(0.9));
    assert_eq!(m.max_output_tokens, Some(1024));
    assert_eq!(m.reasoning, Some(json!({"enabled": true, "effort": "high"})));
    assert_eq!(m.extra, Some(json!({"a": 1, "b": 3, "c": 4})));
}

#[test]
fn old_three_field_json_still_deserializes() {
    let v: ParameterOverrides = serde_json::from_value(json!({
        "temperature": 0.5,
        "max_output_tokens": 256,
        "extra": {"k": "v"}
    }))
    .unwrap();
    assert_eq!(v.temperature, Some(0.5));
    assert!(v.top_p.is_none());
    assert!(v.reasoning.is_none());
}
```

- [ ] **Step 2: 跑测确认失败**

Run: `cargo test -p forge-model --test parameter_overrides`
Expected: FAIL（缺字段 / merge 行为不对）

- [ ] **Step 3: 实现结构体与 merge**

在 `snapshot.rs` 扩展字段；`EMPTY_PARAMETER_OVERRIDES` 同步；`merge`：

```rust
extra: match (&self.extra, &over.extra) {
    (Some(Value::Object(base)), Some(Value::Object(top))) => {
        let mut out = base.clone();
        for (k, v) in top { out.insert(k.clone(), v.clone()); }
        Some(Value::Object(out))
    }
    (_, Some(top)) => Some(top.clone()),
    (base, None) => base.clone(),
}
```

`stop`: 若 `over.stop` 非空则用 over，否则用 self。

- [ ] **Step 4: 跑测通过**

Run: `cargo test -p forge-model --test parameter_overrides`
Expected: PASS

---

### Task 2: 适配器读取链 + 思考映射

**Files:**
- Modify: `crates/adapters/forge-model-providers/src/common.rs`
- Modify: `crates/adapters/forge-model-providers/src/anthropic_messages.rs`（走共用 reasoning helper）
- Modify/Create tests under `crates/adapters/forge-model-providers/tests/`

**Interfaces:**
- Consumes: 扩展后的 `ParameterOverrides`、`AdapterCall.params`
- Produces: `resolved_temperature/top_p/seed/max_output`；`apply_reasoning` 识别 `{enabled,effort,budget_tokens}`；`apply_default_extra` 合并 `call.params.extra` 与部署 extra

- [ ] **Step 1: 写失败测试（openai_chat body 含路由覆盖温度与思考）**

在现有 `openai_chat` harness 风格测试中断言：当 `chat.params.temperature` 为空、`call.params.temperature = 0.3`、部署默认 `0.1` 时，body temperature 为 `0.3`；`call.params.reasoning = {enabled:true, effort:"low"}` 时 body 含 `reasoning_effort: "low"`；`enabled:false` 时不插入思考字段。

- [ ] **Step 2: 跑测确认失败**

Run: `cargo test -p forge-model-providers --test openai_chat`
Expected: 新断言 FAIL

- [ ] **Step 3: 改 `apply_temperature_top_p_seed` / `resolved_max_output_tokens` / extra / reasoning**

读取顺序：`chat.params.X.or(call.params.X).or(deployment.default_params.X)`。

`apply_reasoning`：若对象含 `enabled == false` → return；`enabled == true` → 按 adapter 命名空间写入（openai: `reasoning_effort`；通义路径可在 extra 或专用分支写 `enable_thinking`）。保留既有 string/object 透传兼容。

`apply_param_extra`：先部署 extra，再 `call.params.extra` 浅覆盖。

- [ ] **Step 4: Anthropic 改为调用共用 helper（budget_tokens → thinking）**

- [ ] **Step 5: 跑测通过**

Run: `cargo test -p forge-model-providers --test openai_chat --test anthropic_messages`
Expected: PASS

---

### Task 3: 前端类型 + params helpers

**Files:**
- Modify: `apps/forge-admin/web/src/modules/infra/ai/types.ts`
- Create: `apps/forge-admin/web/src/modules/infra/ai/params.ts`
- Create: `apps/forge-admin/web/tests/pages/ai-params.test.tsx`（或 `tests/ai-params.test.ts`）

**Interfaces:**
- Produces:
  - `AiParameterOverrides` 含 `top_p`, `seed`, `stop`, `reasoning`
  - `encodeParamForm(values) -> AiParameterOverrides | undefined`
  - `decodeParamForm(params) -> form values`
  - `parseExtraJson(text) -> { ok: true, value } | { ok: false }`
  - `RESERVED_PARAM_EXTRA_KEYS`

- [ ] **Step 1: 写失败测试（encode/decode thinking + extra）**

- [ ] **Step 2: 实现 `params.ts` + 更新 types**

- [ ] **Step 3: vitest 通过**

Run: `pnpm --filter forge-admin-web exec vitest run tests/pages/ai-params.test.tsx`
Expected: PASS

---

### Task 4: AiParamEditor + 模型页接入

**Files:**
- Create: `apps/forge-admin/web/src/modules/infra/ai/AiParamEditor.tsx`
- Modify: `apps/forge-admin/web/src/modules/infra/ai/models/page.tsx`
- Modify: i18n `zh/ai.ts` + `en/ai.ts`
- Modify: `apps/forge-admin/web/tests/pages/ai-models.test.tsx`

**Interfaces:**
- Consumes: `operation`, form namespace 或受控 values；`mode: "defaults" | "overrides"`
- Produces: 写入父 Form 字段：`temperature`, `max_output_tokens`, `top_p`, `thinking_enabled`, `thinking_effort`, `extra_json`

- [ ] **Step 1: 实现 AiParamEditor（chat 显示思考；非 chat 隐藏思考；JSON textarea）**

- [ ] **Step 2: 模型页 `toDeployment` 写入 `default_params: encodeParamForm(...)`；编辑回填 `decodeParamForm`**

- [ ] **Step 3: 测试保存 payload 含 default_params.reasoning / temperature**

- [ ] **Step 4: vitest ai-models 通过**

---

### Task 5: 用途路由页接入同一编辑器

**Files:**
- Modify: `apps/forge-admin/web/src/modules/infra/ai/routes/page.tsx`
- Modify: `apps/forge-admin/web/tests/pages/ai-routes.test.tsx`

- [ ] **Step 1: 用 AiParamEditor 替换仅 temperature/max_output 的区块；`paramsFromForm` 改为 `encodeParamForm`**

- [ ] **Step 2: 更新测试：保存含 `params.reasoning`；旧 temperature 测试仍过**

- [ ] **Step 3: vitest ai-routes 通过**

---

### Task 6: 运维文档交叉引用

**Files:**
- Modify: `docs/ops/AI-MODEL-GATEWAY.md`
- Modify: `docs/AI-PLATFORM.md`（一句链接）

- [ ] **Step 1: 增加「参数分层」小节（合并顺序、思考形状、extra 规则）**

- [ ] **Step 2: AI-PLATFORM 指向该小节与 design spec**

---

## Spec coverage check

| Spec 项 | Task |
|---------|------|
| 扩展 ParameterOverrides | T1 |
| merge / extra 浅合并 | T1 |
| 适配器读取链 | T2 |
| 思考映射 | T2 |
| Admin 类型 + 编解码 | T3 |
| 模型默认参数 UI | T4 |
| 用途覆盖 UI | T5 |
| 文档 | T6 |
| 目标级 UI | 明确不做 |
| response_schema 部署表单 | 明确不做 |

## Execution

本会话采用 **Inline Execution**，按 Task 1→6 顺序落地；不自动 commit。
