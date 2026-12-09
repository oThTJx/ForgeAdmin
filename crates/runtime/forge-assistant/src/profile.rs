//! Assistant Profile loading (Plan 3B Task 9).

use forge_compose::ProfileManifest;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Operator,
    Customer,
}

impl Audience {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Customer => "customer",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "operator" => Some(Self::Operator),
            "customer" => Some(Self::Customer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscalationPolicy {
    pub max_turns: u32,
    pub handoff_queue: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssistantProfile {
    pub id: String,
    pub audience: Audience,
    pub instructions: String,
    pub locale: String,
    pub timezone: String,
    pub sources: Vec<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub escalation: EscalationPolicy,
}

#[derive(Debug, Deserialize)]
struct RawAssistant {
    #[serde(default)]
    operator: Option<RawProfile>,
    #[serde(default)]
    customer: Option<RawProfile>,
}

#[derive(Debug, Deserialize)]
struct RawProfile {
    #[serde(default = "default_instructions")]
    instructions: String,
    #[serde(default = "default_locale")]
    locale: String,
    #[serde(default = "default_tz")]
    timezone: String,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    skills: Vec<String>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    escalation: Option<RawEscalation>,
}

#[derive(Debug, Deserialize)]
struct RawEscalation {
    #[serde(default = "default_max_turns")]
    max_turns: u32,
    #[serde(default = "default_queue")]
    handoff_queue: String,
}

fn default_instructions() -> String {
    "You are a Forge assistant. Prefer tools over guesses.".into()
}
fn default_locale() -> String {
    "zh-CN".into()
}
fn default_tz() -> String {
    "Asia/Shanghai".into()
}
fn default_max_turns() -> u32 {
    20
}
fn default_queue() -> String {
    "ops".into()
}

/// Load `[assistant.*]` tables from a raw TOML value. Absent → empty list.
pub fn load_profiles_from_value(
    assistant: Option<&toml::Value>,
) -> Result<Vec<AssistantProfile>, String> {
    let Some(raw_ai) = assistant else {
        return Ok(Vec::new());
    };
    let raw: RawAssistant = raw_ai
        .clone()
        .try_into()
        .map_err(|e| format!("assistant profile: {e}"))?;
    let mut out = Vec::new();
    if let Some(op) = raw.operator {
        out.push(into_profile("operator", Audience::Operator, op));
    }
    if let Some(cu) = raw.customer {
        out.push(into_profile("customer", Audience::Customer, cu));
    }
    Ok(out)
}

/// Load `[assistant.*]` tables from a profile. Absent section → empty list (feature off).
pub fn load_profiles(profile: &ProfileManifest) -> Result<Vec<AssistantProfile>, String> {
    load_profiles_from_value(profile.assistant.as_ref())
}

fn into_profile(id: &str, audience: Audience, raw: RawProfile) -> AssistantProfile {
    let esc = raw.escalation.unwrap_or(RawEscalation {
        max_turns: default_max_turns(),
        handoff_queue: default_queue(),
    });
    AssistantProfile {
        id: id.into(),
        audience,
        instructions: raw.instructions,
        locale: raw.locale,
        timezone: raw.timezone,
        sources: raw.sources,
        skills: raw.skills,
        tools: raw.tools,
        escalation: EscalationPolicy {
            max_turns: esc.max_turns,
            handoff_queue: esc.handoff_queue,
        },
    }
}

pub fn load_profiles_from_toml(toml_src: &str) -> Result<Vec<AssistantProfile>, String> {
    let profile: ProfileManifest = toml::from_str(toml_src).map_err(|e| e.to_string())?;
    load_profiles_from_value(profile.assistant.as_ref())
}
