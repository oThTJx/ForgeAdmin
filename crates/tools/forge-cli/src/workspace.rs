//! Patch root `Cargo.toml` workspace.members.

use std::fs;
use std::path::{Path, PathBuf};

/// Walk up from `start` looking for a Cargo.toml that contains `[workspace]`.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        let candidate = cur.join("Cargo.toml");
        if candidate.is_file() {
            if let Ok(text) = fs::read_to_string(&candidate) {
                if text.contains("[workspace]") {
                    return Some(cur);
                }
            }
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

/// Ensure `member` (posix path, e.g. `apps/foo`) is listed in workspace.members.
/// Returns `Ok(true)` when a line was inserted.
pub fn ensure_workspace_member(workspace_root: &Path, member: &str) -> Result<bool, String> {
    let member = member.replace('\\', "/");
    let cargo = workspace_root.join("Cargo.toml");
    let text = fs::read_to_string(&cargo).map_err(|e| e.to_string())?;
    let quoted = format!("\"{member}\"");
    if text.contains(&quoted) {
        return Ok(false);
    }

    let marker = "members = [";
    let Some(members_pos) = text.find(marker) else {
        return Err("workspace Cargo.toml has no members = [".into());
    };
    let list_start = members_pos + marker.len();
    let Some(rel_close) = text[list_start..].find(']') else {
        return Err("workspace members list is not closed".into());
    };
    let close_at = list_start + rel_close;

    let before = &text[..close_at];
    let after = &text[close_at..];

    // Ensure the previous entry has a trailing comma.
    let mut body = before.to_string();
    let trimmed = body.trim_end();
    if !trimmed.ends_with('[') && !trimmed.ends_with(',') {
        if let Some(q) = trimmed.rfind('"') {
            let abs_q = trimmed.len() - (trimmed.len() - q);
            // Map trimmed index back onto `body` carefully: operate on trimmed copy.
            let mut t = trimmed.to_string();
            t.insert(abs_q + 1, ',');
            body = t;
            // Preserve a trailing newline before the new entry.
            if !body.ends_with('\n') {
                body.push('\n');
            }
        }
    } else if !body.ends_with('\n') && !trimmed.ends_with('[') {
        body.push('\n');
    }

    if !body.ends_with('\n') {
        body.push('\n');
    }
    body.push_str("    ");
    body.push_str(&quoted);
    body.push(',');
    body.push('\n');
    body.push_str(after);

    fs::write(&cargo, body).map_err(|e| e.to_string())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn inserts_member_once() {
        let dir = std::env::temp_dir().join(format!(
            "forge_ws_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            r#"[workspace]
members = [
    "crates/kernel/forge-kernel",
    "examples/golden-path",
]
"#,
        )
        .unwrap();
        assert!(ensure_workspace_member(&dir, "apps/demo").unwrap());
        let text = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
        assert!(text.contains("\"apps/demo\""));
        assert!(text.contains("\"examples/golden-path\",") || text.contains("golden-path\","));
        assert!(!ensure_workspace_member(&dir, "apps/demo").unwrap());
        let _ = fs::remove_dir_all(&dir);
    }
}
