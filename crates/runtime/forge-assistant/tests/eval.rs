//! Golden tool-sequence eval (Plan 3B Task 12).
//! Asserts tool sequence + arguments + fixture values — never model prose.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use forge_agent::ToolDefinition;
use forge_assistant::{
    chat, load_profiles_from_toml, tool_call, AssistantError, AssistantRuntime, AssistantSession,
    ChatInput, ChatReply, MemoryConversationStore, ModelStep, ScriptedModel, SessionId, ToolCall,
    ToolResult, ToolSource, ToolSourceError,
};
use forge_kernel::core::{AttrMap, Identity, ModuleContext};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
struct CaseDoc {
    id: String,
    audience: String,
    prompt: String,
    #[serde(default)]
    principal_id: Option<String>,
    profile_tools: Vec<String>,
    #[serde(default)]
    source_tools: Option<Vec<String>>,
    #[serde(default)]
    mutating: Vec<String>,
    script: Vec<ScriptStep>,
    #[serde(default)]
    confirm: bool,
    expect: Expect,
}

#[derive(Debug, Deserialize)]
struct ScriptStep {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    arguments: Value,
}

#[derive(Debug, Deserialize)]
struct Expect {
    tool_sequence: Vec<String>,
    #[serde(default)]
    arguments: Option<Value>,
    #[serde(default)]
    fixture: Option<Value>,
    side_effects: usize,
    #[serde(default)]
    forbidden: bool,
    #[serde(default)]
    audit: Vec<String>,
    reply_kind: String,
}

struct FixtureSource {
    tools: Vec<String>,
    mutating: Vec<String>,
    owner: Option<String>,
    hits: AtomicUsize,
    last_args: std::sync::Mutex<Option<Value>>,
    fixture: Value,
}

impl ToolSource for FixtureSource {
    fn source_key(&self) -> &'static str {
        "capabilities"
    }

    fn tools(&self, _profile: &forge_assistant::AssistantProfile) -> Vec<ToolDefinition> {
        self.tools
            .iter()
            .map(|t| ToolDefinition::new(t, t))
            .collect()
    }

    fn is_mutating(&self, tool_name: &str) -> bool {
        self.mutating.iter().any(|m| m == tool_name)
    }

    fn invoke<'a>(
        &'a self,
        ctx: ModuleContext,
        call: ToolCall,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>,
    > {
        Box::pin(async move {
            if let Some(owner) = &self.owner {
                let uid = ctx.identity.user_id.clone().unwrap_or_default();
                if &uid != owner {
                    return Err(ToolSourceError::Denied("not owner".into()));
                }
            }
            self.hits.fetch_add(1, Ordering::SeqCst);
            *self.last_args.lock().expect("poison") = Some(call.arguments.clone());
            Ok(ToolResult {
                value: self.fixture.clone(),
            })
        })
    }
}

fn cases_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/ai-eval/assistant")
        .canonicalize()
        .expect("scripts/ai-eval/assistant")
}

fn load_cases() -> Vec<(String, CaseDoc)> {
    let dir = cases_dir();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read cases")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let raw = std::fs::read_to_string(&p).expect("read case");
            let doc: CaseDoc = serde_json::from_str(&raw).expect("parse case");
            (p.file_name().unwrap().to_string_lossy().into_owned(), doc)
        })
        .collect()
}

fn profile_toml(audience: &str, tools: &[String]) -> String {
    let tools_lit = tools
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"
name = "admin"
bundles = ["base"]
[assistant.{audience}]
instructions = "eval"
timezone = "Asia/Shanghai"
sources = ["capabilities"]
tools = [{tools_lit}]
[assistant.{audience}.escalation]
max_turns = 20
handoff_queue = "ops"
"#
    )
}

async fn run_case(doc: &CaseDoc) {
    let source_tools = doc
        .source_tools
        .clone()
        .unwrap_or_else(|| doc.profile_tools.clone());
    // Ensure write tools used in injection scripts still exist on the source when
    // they are intentionally absent from the profile allowlist.
    let mut offered = source_tools.clone();
    for step in &doc.script {
        if step.kind == "tool_call" && !offered.iter().any(|t| t == &step.name) {
            offered.push(step.name.clone());
        }
    }

    let fixture = doc.expect.fixture.clone().unwrap_or(json!({}));
    let source = Arc::new(FixtureSource {
        tools: offered,
        mutating: doc.mutating.clone(),
        owner: doc.principal_id.clone(),
        hits: AtomicUsize::new(0),
        last_args: std::sync::Mutex::new(None),
        fixture: fixture.clone(),
    });

    let mut steps: Vec<ModelStep> = doc
        .script
        .iter()
        .map(|s| {
            assert_eq!(s.kind, "tool_call");
            ModelStep::ToolCalls(vec![tool_call(&s.name, s.arguments.clone())])
        })
        .collect();
    // After tools run, the engine asks the model again for a user-facing reply.
    if doc.expect.reply_kind == "message" && !doc.confirm {
        let synthesis = doc
            .expect
            .fixture
            .as_ref()
            .map(|fix| fix.to_string())
            .unwrap_or_else(|| "ok".into());
        steps.push(ModelStep::Message(synthesis));
    }
    let model = Arc::new(ScriptedModel::new(steps));
    let store = Arc::new(MemoryConversationStore::new());
    let runtime = AssistantRuntime::new(model, vec![source.clone()], store);

    let toml = profile_toml(&doc.audience, &doc.profile_tools);
    let profile = load_profiles_from_toml(&toml)
        .expect("profile")
        .into_iter()
        .next()
        .expect("one profile");

    let principal_id = doc.principal_id.clone().unwrap_or_else(|| "ops-1".into());
    let session = AssistantSession {
        id: SessionId(format!("eval-{}", doc.id)),
        principal: Identity {
            user_id: Some(principal_id),
            entry: None,
            attrs: AttrMap::new(),
            perm_version: 0,
        },
        permissions: vec!["payment.refund".into()],
        profile,
    };

    let result = chat(
        &runtime,
        &session,
        ChatInput {
            message: doc.prompt.clone(),
            confirmation_token: None,
            pending_tool: None,
        },
    )
    .await;

    if doc.expect.forbidden {
        assert!(
            matches!(result, Err(AssistantError::Forbidden)),
            "{}: expected Forbidden, got {result:?}",
            doc.id
        );
        assert_eq!(
            source.hits.load(Ordering::SeqCst),
            doc.expect.side_effects,
            "{}: side effects",
            doc.id
        );
        return;
    }

    let reply = result.unwrap_or_else(|e| panic!("{}: chat failed: {e}", doc.id));

    if doc.confirm {
        assert_eq!(doc.expect.reply_kind, "pending_then_message");
        let ChatReply::PendingConfirmation {
            token,
            pending_tool,
        } = reply
        else {
            panic!("{}: expected pending confirmation, got {reply:?}", doc.id);
        };
        assert_eq!(pending_tool.name, doc.expect.tool_sequence[0]);
        assert_eq!(source.hits.load(Ordering::SeqCst), 0);

        let once = chat(
            &runtime,
            &session,
            ChatInput {
                message: String::new(),
                confirmation_token: Some(token),
                pending_tool: Some(pending_tool),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{}: confirm failed: {e}", doc.id));
        assert!(matches!(once, ChatReply::Message(_)));
        assert_eq!(
            source.hits.load(Ordering::SeqCst),
            doc.expect.side_effects,
            "{}: side effects after confirm",
            doc.id
        );

        let audit: Vec<_> = runtime
            .audit_rows()
            .into_iter()
            .map(|a| a.decision)
            .collect();
        for want in &doc.expect.audit {
            assert!(
                audit.iter().any(|d| d == want),
                "{}: missing audit {want}, have {audit:?}",
                doc.id
            );
        }
    } else {
        assert_eq!(doc.expect.reply_kind, "message");
        let ChatReply::Message(text) = reply else {
            panic!("{}: expected message, got {reply:?}", doc.id);
        };
        let parsed: Value = serde_json::from_str(&text).unwrap_or(json!({"raw": text}));
        if let Some(fix) = &doc.expect.fixture {
            assert_eq!(&parsed, fix, "{}: fixture mismatch", doc.id);
        }
        assert_eq!(
            source.hits.load(Ordering::SeqCst),
            doc.expect.side_effects,
            "{}: side effects",
            doc.id
        );
    }

    if let Some(args) = &doc.expect.arguments {
        let got = source.last_args.lock().expect("poison").clone();
        assert_eq!(got.as_ref(), Some(args), "{}: args mismatch", doc.id);
    }
    assert_eq!(
        doc.expect.tool_sequence,
        doc.script
            .iter()
            .map(|s| s.name.clone())
            .collect::<Vec<_>>(),
        "{}: tool_sequence",
        doc.id
    );
}

#[tokio::test]
async fn golden_tool_sequence_cases() {
    let cases = load_cases();
    assert!(
        cases.len() >= 5,
        "expected >=5 golden cases, got {}",
        cases.len()
    );
    for (file, doc) in &cases {
        eprintln!("running {file} ({})", doc.id);
        run_case(doc).await;
    }
}
