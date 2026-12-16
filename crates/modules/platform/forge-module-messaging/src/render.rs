//! Mustache-lite `{{name}}` rendering for messaging templates.

use forge_module_messaging_api::{ApiError, MessageTemplate, RenderedMessage};
use std::collections::BTreeMap;

const MAX_OUTPUT_BYTES: usize = 64 * 1024;

/// Render one template. Subject/text stay plain (subject strips CR/LF/controls);
/// `html_body` HTML-escapes substituted values only.
pub fn render_template(
    template: &MessageTemplate,
    vars: &BTreeMap<String, String>,
) -> Result<RenderedMessage, ApiError> {
    for name in &template.variables {
        if !vars.contains_key(name) {
            return Err(ApiError::Invalid(format!(
                "missing template variable '{name}'"
            )));
        }
    }
    for key in vars.keys() {
        if !template.variables.iter().any(|v| v == key) {
            return Err(ApiError::Invalid(format!(
                "unknown template variable '{key}'"
            )));
        }
    }

    let subject = match &template.subject {
        Some(raw) => Some(strip_subject_controls(&substitute(raw, vars, false)?)),
        None => None,
    };
    let text = substitute(&template.text_body, vars, false)?;
    let html = match &template.html_body {
        Some(raw) => Some(substitute(raw, vars, true)?),
        None => None,
    };

    let total = subject.as_ref().map(|s| s.len()).unwrap_or(0)
        + text.len()
        + html.as_ref().map(|s| s.len()).unwrap_or(0);
    if total > MAX_OUTPUT_BYTES {
        return Err(ApiError::Invalid(format!(
            "rendered template exceeds {MAX_OUTPUT_BYTES} bytes"
        )));
    }

    Ok(RenderedMessage {
        subject,
        text,
        html,
        sms_mapping: template.sms_mapping.clone(),
    })
}

fn strip_subject_controls(raw: &str) -> String {
    raw.chars()
        .filter(|c| *c != '\r' && *c != '\n' && !c.is_control())
        .collect()
}

fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn substitute(
    template: &str,
    vars: &BTreeMap<String, String>,
    escape_html: bool,
) -> Result<String, ApiError> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        // Copy literal text as whole UTF-8 slices; never per byte.
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(ApiError::Invalid("unclosed template placeholder".into()));
        };
        let name = after[..end].trim();
        if name.is_empty() {
            return Err(ApiError::Invalid("empty template placeholder".into()));
        }
        let Some(value) = vars.get(name) else {
            return Err(ApiError::Invalid(format!(
                "missing template variable '{name}'"
            )));
        };
        if escape_html {
            out.push_str(&html_escape(value));
        } else {
            out.push_str(value);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_module_messaging_api::{Channel, MessageCategory, MessageIntent, MessageLocale};

    fn sample(subject: &str, html: &str) -> MessageTemplate {
        MessageTemplate {
            tenant_id: "default".into(),
            id: "t1".into(),
            template_key: "notification.generic".into(),
            channel: Channel::Email,
            locale: MessageLocale::Zh,
            category: MessageCategory::Ops,
            intent: MessageIntent::Transactional,
            subject: Some(subject.into()),
            text_body: subject.into(),
            html_body: Some(html.into()),
            variables: vec!["name".into()],
            sms_mapping: None,
            enabled: true,
            version: 1,
        }
    }

    #[test]
    fn subject_plain_html_escaped() {
        let t = sample("Hi {{name}}", "<p>{{name}}</p>");
        let mut vars = BTreeMap::new();
        vars.insert("name".into(), "<b>x</b>".into());
        let out = render_template(&t, &vars).unwrap();
        assert_eq!(out.subject.as_deref(), Some("Hi <b>x</b>"));
        assert_eq!(out.html.as_deref(), Some("<p>&lt;b&gt;x&lt;/b&gt;</p>"));
    }

    #[test]
    fn non_ascii_literals_survive_substitution() {
        let t = sample("验证码 {{name}}", "<p>您的验证码是 {{name}}</p>");
        let mut vars = BTreeMap::new();
        vars.insert("name".into(), "123456".into());
        let out = render_template(&t, &vars).unwrap();
        assert_eq!(out.subject.as_deref(), Some("验证码 123456"));
        assert_eq!(out.html.as_deref(), Some("<p>您的验证码是 123456</p>"));
        assert_eq!(out.text, "验证码 123456");
    }
}
