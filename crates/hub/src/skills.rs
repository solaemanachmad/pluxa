use crate::auth::{self, AuthPrincipal};
use crate::AppState;
use anyhow::{ensure, Result};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx_core::{query::query, row::Row};
use std::collections::BTreeMap;
use uuid::Uuid;

const MAX_SKILL_BYTES: usize = 64 * 1024;

struct BuiltinDef {
    slug: &'static str,
    raw_md: &'static str,
}

const BUILTIN_SKILLS: &[BuiltinDef] = &[
    BuiltinDef {
        slug: "pluxa-machines",
        raw_md: include_str!("../../../skills/pluxa-machines/SKILL.md"),
    },
    BuiltinDef {
        slug: "pluxa-compute",
        raw_md: include_str!("../../../skills/pluxa-compute/SKILL.md"),
    },
    BuiltinDef {
        slug: "pluxa-research",
        raw_md: include_str!("../../../skills/pluxa-research/SKILL.md"),
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedSkillMd {
    pub name: String,
    pub description: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkillRecord {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub raw_md: String,
    pub enabled: bool,
    pub source: &'static str, // "builtin" | "custom"
    pub overridden: bool,
    pub updated_at: Option<DateTime<Utc>>,
}

pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

pub fn normalize_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() || lower == '_' {
            out.push(lower);
            prev_dash = false;
        } else if (lower == '-' || lower.is_whitespace() || lower == '.' || lower == '/')
            && !out.is_empty()
            && !prev_dash
        {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 64 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn unquote_yaml(val: &str) -> String {
    let v = val.trim();
    if v.len() >= 2
        && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\'')))
    {
        v[1..v.len() - 1].trim().to_string()
    } else {
        v.to_string()
    }
}

/// Parses standard Agent Skills `SKILL.md` content (YAML frontmatter + Markdown body).
pub fn parse_skill_md(raw: &str) -> Result<ParsedSkillMd> {
    let normalized = raw.replace("\r\n", "\n");
    let trimmed = normalized.trim_start_matches('\u{feff}').trim();
    ensure!(!trimmed.is_empty(), "SKILL.md content cannot be empty.");
    ensure!(
        trimmed.len() <= MAX_SKILL_BYTES,
        "SKILL.md exceeds maximum size of 64 KB."
    );

    let mut name = String::new();
    let mut description = String::new();
    let body;

    if let Some(after_open) = trimmed.strip_prefix("---\n") {
        if let Some(end_idx) = after_open.find("\n---") {
            let frontmatter = &after_open[..end_idx];
            let rest = &after_open[end_idx + 4..];
            body = rest.trim_start_matches('\n').trim().to_string();

            let mut current_key: Option<&str> = None;
            for line in frontmatter.lines() {
                let is_indented = line.starts_with(' ') || line.starts_with('\t');
                if is_indented {
                    if let Some(key) = current_key {
                        let extra = line.trim();
                        if !extra.is_empty() {
                            let target = match key {
                                "name" => &mut name,
                                "description" => &mut description,
                                _ => continue,
                            };
                            if !target.is_empty() {
                                target.push(' ');
                            }
                            target.push_str(extra);
                        }
                    }
                    continue;
                }
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim();
                    let val = v.trim();
                    match key {
                        "name" => {
                            current_key = Some("name");
                            if val != "|" && val != ">" && val != "|-" && val != ">-" {
                                name = unquote_yaml(val);
                            }
                        }
                        "description" => {
                            current_key = Some("description");
                            if val != "|" && val != ">" && val != "|-" && val != ">-" {
                                description = unquote_yaml(val);
                            }
                        }
                        _ => {
                            current_key = None;
                        }
                    }
                }
            }
        } else {
            body = trimmed.to_string();
        }
    } else {
        body = trimmed.to_string();
    }

    // Fallback: derive name from first markdown heading if frontmatter omitted it
    if name.is_empty() {
        if let Some(h1) = body
            .lines()
            .find_map(|l| l.trim().strip_prefix("# ").map(str::trim))
            .filter(|s| !s.is_empty())
        {
            name = h1.chars().take(80).collect();
        }
    }

    ensure!(!name.is_empty(), "Skill must include a 'name' in frontmatter or a '# Heading'.");
    ensure!(!body.is_empty(), "Skill instructions body cannot be empty.");

    if description.is_empty() {
        description = body
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .unwrap_or(&name)
            .chars()
            .take(240)
            .collect();
    }

    Ok(ParsedSkillMd {
        name: name.chars().take(80).collect(),
        description: description.chars().take(320).collect(),
        body,
    })
}

pub fn format_skill_md(name: &str, description: &str, body: &str) -> String {
    let safe_name = name.replace('\n', " ").trim().to_string();
    let safe_desc = description.replace('\n', " ").trim().to_string();
    format!(
        "---\nname: {safe_name}\ndescription: {safe_desc}\n---\n\n{}\n",
        body.trim()
    )
}

fn builtin_records() -> Vec<SkillRecord> {
    BUILTIN_SKILLS
        .iter()
        .filter_map(|b| {
            let parsed = parse_skill_md(b.raw_md).ok()?;
            Some(SkillRecord {
                slug: b.slug.to_string(),
                name: parsed.name,
                description: parsed.description,
                body: parsed.body,
                raw_md: b.raw_md.to_string(),
                enabled: true,
                source: "builtin",
                overridden: false,
                updated_at: None,
            })
        })
        .collect()
}

fn is_builtin(slug: &str) -> bool {
    BUILTIN_SKILLS.iter().any(|b| b.slug == slug)
}

#[derive(Debug, Clone)]
struct DbSkillRow {
    slug: String,
    name: String,
    description: String,
    content: String,
    enabled: bool,
    updated_at: DateTime<Utc>,
}

fn merge_skills(builtins: Vec<SkillRecord>, user_rows: Vec<DbSkillRow>) -> Vec<SkillRecord> {
    let mut map: BTreeMap<String, SkillRecord> = builtins
        .into_iter()
        .map(|s| (s.slug.clone(), s))
        .collect();

    for row in user_rows {
        let parsed_body = parse_skill_md(&row.content)
            .map(|p| p.body)
            .unwrap_or_else(|_| row.content.clone());
        if let Some(existing) = map.get_mut(&row.slug) {
            let content_changed = existing.name != row.name
                || existing.description != row.description
                || existing.body.trim() != parsed_body.trim();
            existing.name = row.name;
            existing.description = row.description;
            existing.body = parsed_body;
            existing.raw_md = row.content;
            existing.enabled = row.enabled;
            existing.overridden = content_changed;
            existing.updated_at = Some(row.updated_at);
        } else {
            map.insert(
                row.slug.clone(),
                SkillRecord {
                    slug: row.slug,
                    name: row.name,
                    description: row.description,
                    body: parsed_body,
                    raw_md: row.content,
                    enabled: row.enabled,
                    source: "custom",
                    overridden: false,
                    updated_at: Some(row.updated_at),
                },
            );
        }
    }

    let mut out: Vec<SkillRecord> = map.into_values().collect();
    out.sort_by(|a, b| {
        let rank = |s: &str| if s == "builtin" { 0 } else { 1 };
        rank(a.source)
            .cmp(&rank(b.source))
            .then_with(|| a.slug.cmp(&b.slug))
    });
    out
}

pub async fn list_skills_for_user(state: &AppState, user_id: &str) -> Result<Vec<SkillRecord>> {
    let rows = query(
        "SELECT slug, name, description, content, enabled, updated_at
         FROM agent_skills
         WHERE user_id = $1
         ORDER BY slug ASC",
    )
    .bind(user_id)
    .fetch_all(state.db.pool())
    .await?;

    let db_rows: Vec<DbSkillRow> = rows
        .into_iter()
        .map(|r| DbSkillRow {
            slug: r.get("slug"),
            name: r.get("name"),
            description: r.get("description"),
            content: r.get("content"),
            enabled: r.get("enabled"),
            updated_at: r.get("updated_at"),
        })
        .collect();

    Ok(merge_skills(builtin_records(), db_rows))
}

pub async fn get_enabled_skill_for_user(
    state: &AppState,
    user_id: &str,
    slug: &str,
) -> Result<Option<SkillRecord>> {
    let target = slug.trim().to_ascii_lowercase();
    let skills = list_skills_for_user(state, user_id).await?;
    Ok(skills
        .into_iter()
        .find(|s| s.enabled && s.slug == target))
}

async fn principal(state: &AppState, headers: &HeaderMap) -> Option<AuthPrincipal> {
    auth::resolve_principal(headers, &state.db, &state.config.master_token).await
}

fn err_resp(status: StatusCode, msg: impl Into<String>) -> axum::response::Response {
    (
        status,
        Json(json!({ "ok": false, "error": msg.into() })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct CreateSkillReq {
    pub slug: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
    pub raw_md: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct UpdateSkillReq {
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
    pub raw_md: Option<String>,
    pub enabled: Option<bool>,
}

fn resolve_skill_payload(
    raw_md: Option<&str>,
    name: Option<&str>,
    description: Option<&str>,
    body: Option<&str>,
) -> Result<(String, String, String)> {
    if let Some(raw) = raw_md.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = parse_skill_md(raw)?;
        let canonical = format_skill_md(&parsed.name, &parsed.description, &parsed.body);
        return Ok((parsed.name, parsed.description, canonical));
    }
    let clean_name = name.unwrap_or_default().trim();
    let clean_body = body.unwrap_or_default().trim();
    ensure!(!clean_name.is_empty(), "Skill name is required.");
    ensure!(clean_name.len() <= 80, "Skill name is too long.");
    ensure!(!clean_body.is_empty(), "Skill instructions are required.");
    let clean_desc = description
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(clean_name);
    let canonical = format_skill_md(clean_name, clean_desc, clean_body);
    ensure!(
        canonical.len() <= MAX_SKILL_BYTES,
        "SKILL.md exceeds maximum size of 64 KB."
    );
    Ok((
        clean_name.to_string(),
        clean_desc.chars().take(320).collect(),
        canonical,
    ))
}

pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to view skills.");
    };
    match list_skills_for_user(&state, &user.user_id).await {
        Ok(skills) => (StatusCode::OK, Json(json!({ "ok": true, "skills": skills }))).into_response(),
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateSkillReq>,
) -> impl IntoResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to create skills.");
    };
    let (name, description, canonical_md) = match resolve_skill_payload(
        input.raw_md.as_deref(),
        input.name.as_deref(),
        input.description.as_deref(),
        input.body.as_deref(),
    ) {
        Ok(v) => v,
        Err(err) => return err_resp(StatusCode::BAD_REQUEST, err.to_string()),
    };

    let slug = input
        .slug
        .as_deref()
        .map(normalize_slug)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| normalize_slug(&name));
    if !valid_slug(&slug) {
        return err_resp(
            StatusCode::BAD_REQUEST,
            "Slug must use lowercase letters, numbers, '-' or '_' (max 64 chars).",
        );
    }

    let enabled = input.enabled.unwrap_or(true);
    let id = Uuid::new_v4().to_string();
    let res = query(
        "INSERT INTO agent_skills (id, user_id, slug, name, description, content, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (user_id, slug) DO UPDATE
         SET name = EXCLUDED.name,
             description = EXCLUDED.description,
             content = EXCLUDED.content,
             enabled = EXCLUDED.enabled,
             updated_at = NOW()",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(&slug)
    .bind(&name)
    .bind(&description)
    .bind(&canonical_md)
    .bind(enabled)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => match list_skills_for_user(&state, &user.user_id).await {
            Ok(skills) => {
                let saved = skills.into_iter().find(|s| s.slug == slug);
                (StatusCode::OK, Json(json!({ "ok": true, "skill": saved }))).into_response()
            }
            Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        },
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub async fn update(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
    Json(input): Json<UpdateSkillReq>,
) -> impl IntoResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to update skills.");
    };
    let clean_slug = slug.trim().to_ascii_lowercase();
    if !valid_slug(&clean_slug) {
        return err_resp(StatusCode::BAD_REQUEST, "Invalid skill slug.");
    }

    let existing = match list_skills_for_user(&state, &user.user_id).await {
        Ok(list) => list.into_iter().find(|s| s.slug == clean_slug),
        Err(err) => return err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let Some(current) = existing else {
        return err_resp(StatusCode::NOT_FOUND, "Skill not found.");
    };

    let has_content_edit =
        input.raw_md.is_some() || input.name.is_some() || input.description.is_some() || input.body.is_some();

    let (name, description, canonical_md) = if has_content_edit {
        match resolve_skill_payload(
            input.raw_md.as_deref(),
            input.name.as_deref().or(Some(&current.name)),
            input.description.as_deref().or(Some(&current.description)),
            input.body.as_deref().or(Some(&current.body)),
        ) {
            Ok(v) => v,
            Err(err) => return err_resp(StatusCode::BAD_REQUEST, err.to_string()),
        }
    } else {
        (current.name.clone(), current.description.clone(), current.raw_md.clone())
    };

    let enabled = input.enabled.unwrap_or(current.enabled);
    let id = Uuid::new_v4().to_string();
    let res = query(
        "INSERT INTO agent_skills (id, user_id, slug, name, description, content, enabled)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (user_id, slug) DO UPDATE
         SET name = EXCLUDED.name,
             description = EXCLUDED.description,
             content = EXCLUDED.content,
             enabled = EXCLUDED.enabled,
             updated_at = NOW()",
    )
    .bind(&id)
    .bind(&user.user_id)
    .bind(&clean_slug)
    .bind(&name)
    .bind(&description)
    .bind(&canonical_md)
    .bind(enabled)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => match list_skills_for_user(&state, &user.user_id).await {
            Ok(skills) => {
                let saved = skills.into_iter().find(|s| s.slug == clean_slug);
                (StatusCode::OK, Json(json!({ "ok": true, "skill": saved }))).into_response()
            }
            Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
        },
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

pub async fn remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
) -> impl IntoResponse {
    let Some(user) = principal(&state, &headers).await else {
        return err_resp(StatusCode::UNAUTHORIZED, "Sign in to manage skills.");
    };
    let clean_slug = slug.trim().to_ascii_lowercase();
    if !valid_slug(&clean_slug) {
        return err_resp(StatusCode::BAD_REQUEST, "Invalid skill slug.");
    }

    let res = query("DELETE FROM agent_skills WHERE user_id = $1 AND slug = $2")
        .bind(&user.user_id)
        .bind(&clean_slug)
        .execute(state.db.pool())
        .await;

    match res {
        Ok(_) => {
            let action = if is_builtin(&clean_slug) { "reset" } else { "deleted" };
            (StatusCode::OK, Json(json!({ "ok": true, "action": action }))).into_response()
        }
        Err(err) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_skill_md_frontmatter() {
        let md = "---\nname: \"Deploy Helper\"\ndescription: Safely deploy services\n---\n\n# Steps\n1. Run tests\n";
        let parsed = parse_skill_md(md).unwrap();
        assert_eq!(parsed.name, "Deploy Helper");
        assert_eq!(parsed.description, "Safely deploy services");
        assert!(parsed.body.contains("# Steps"));
    }

    #[test]
    fn built_in_skills_are_valid_skill_md() {
        let builtins = builtin_records();
        assert_eq!(builtins.len(), BUILTIN_SKILLS.len());
        for s in &builtins {
            assert!(valid_slug(&s.slug));
            assert!(!s.name.is_empty());
            assert!(!s.description.is_empty());
            assert!(!s.body.is_empty());
        }
    }

    #[test]
    fn merges_user_overrides_and_custom_skills() {
        let builtins = builtin_records();
        let rows = vec![
            DbSkillRow {
                slug: "pluxa-compute".into(),
                name: "Pluxa Compute Custom".into(),
                description: "Custom compute workflow".into(),
                content: format_skill_md("Pluxa Compute Custom", "Custom compute workflow", "# Custom body"),
                enabled: false,
                updated_at: Utc::now(),
            },
            DbSkillRow {
                slug: "paper-review".into(),
                name: "Paper Review".into(),
                description: "Review papers".into(),
                content: format_skill_md("Paper Review", "Review papers", "# Review checklist"),
                enabled: true,
                updated_at: Utc::now(),
            },
        ];
        let merged = merge_skills(builtins, rows);
        let compute = merged.iter().find(|s| s.slug == "pluxa-compute").unwrap();
        assert_eq!(compute.source, "builtin");
        assert!(compute.overridden);
        assert!(!compute.enabled);
        assert_eq!(compute.name, "Pluxa Compute Custom");

        let custom = merged.iter().find(|s| s.slug == "paper-review").unwrap();
        assert_eq!(custom.source, "custom");
        assert!(!custom.overridden);
        assert!(custom.enabled);
    }

    #[test]
    fn normalizes_slugs_cleanly() {
        assert_eq!(normalize_slug("My Cool Skill v2!"), "my-cool-skill-v2");
        assert!(valid_slug("pluxa-compute"));
        assert!(!valid_slug("../escape"));
    }
}
