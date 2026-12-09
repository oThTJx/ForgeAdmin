//! Assistant skills as configuration data (Plan 3B Task 10).

use forge_agent::ToolDefinition;
use forge_compose::ProfileManifest;
use serde::Deserialize;

use crate::profile::Audience;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantSkill {
    pub id: String,
    pub audiences: Vec<Audience>,
    pub instructions: String,
    pub tools: Vec<String>,
    pub examples: Vec<String>,
    pub guardrails: Vec<String>,
    pub eval_cases: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawSkills {
    #[serde(flatten)]
    skills: std::collections::HashMap<String, RawSkill>,
}

#[derive(Debug, Deserialize)]
struct RawSkill {
    #[serde(default)]
    audiences: Vec<String>,
    #[serde(default)]
    instructions: String,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    examples: Vec<String>,
    #[serde(default)]
    guardrails: Vec<String>,
    #[serde(default)]
    eval_cases: Vec<String>,
}

/// Load `[assistant.skills.*]` from a raw TOML value. Unknown tool refs fail closed.
pub fn load_skills_from_value(
    assistant: Option<&toml::Value>,
    tools: &[ToolDefinition],
) -> Result<Vec<AssistantSkill>, String> {
    let Some(assistant) = assistant else {
        return Ok(Vec::new());
    };
    let Some(skills_val) = assistant.get("skills") else {
        return Ok(Vec::new());
    };
    let raw: RawSkills = skills_val
        .clone()
        .try_into()
        .map_err(|e| format!("assistant.skills: {e}"))?;
    let known: std::collections::HashSet<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    let mut out = Vec::new();
    for (id, s) in raw.skills {
        for tool in &s.tools {
            if !known.is_empty() && !known.contains(tool.as_str()) {
                return Err(format!("skill `{id}` references unknown tool `{tool}`"));
            }
        }
        let audiences = s
            .audiences
            .iter()
            .filter_map(|a| match a.as_str() {
                "operator" => Some(Audience::Operator),
                "customer" => Some(Audience::Customer),
                _ => None,
            })
            .collect::<Vec<_>>();
        out.push(AssistantSkill {
            id,
            audiences: if audiences.is_empty() {
                vec![Audience::Operator]
            } else {
                audiences
            },
            instructions: s.instructions,
            tools: s.tools,
            examples: s.examples,
            guardrails: s.guardrails,
            eval_cases: s.eval_cases,
        });
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Load `[assistant.skills.*]` tables. Unknown tool refs against `tools` fail closed.
pub fn load_skills(
    profile: &ProfileManifest,
    tools: &[ToolDefinition],
) -> Result<Vec<AssistantSkill>, String> {
    load_skills_from_value(profile.assistant.as_ref(), tools)
}

/// Merge enabled skill tools + instructions into a working profile view.
pub fn apply_skills(
    profile: &crate::profile::AssistantProfile,
    skills: &[AssistantSkill],
    base_tools: &[ToolDefinition],
) -> (String, Vec<ToolDefinition>) {
    let enabled: Vec<&AssistantSkill> = skills
        .iter()
        .filter(|s| {
            profile.skills.iter().any(|id| id == &s.id) && s.audiences.contains(&profile.audience)
        })
        .collect();

    let mut instructions = profile.instructions.clone();
    let mut tool_names: std::collections::BTreeSet<String> =
        profile.tools.iter().cloned().collect();
    for s in &enabled {
        if !s.instructions.is_empty() {
            instructions.push_str("\n\n");
            instructions.push_str(&s.instructions);
        }
        for g in &s.guardrails {
            instructions.push_str("\nGuardrail: ");
            instructions.push_str(g);
        }
        for t in &s.tools {
            tool_names.insert(t.clone());
        }
    }

    let tools = if tool_names.is_empty() && enabled.is_empty() {
        base_tools.to_vec()
    } else {
        base_tools
            .iter()
            .filter(|t| tool_names.contains(&t.name))
            .cloned()
            .collect()
    };
    (instructions, tools)
}
