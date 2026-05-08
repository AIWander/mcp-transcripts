//! mcp-transcripts — STDIO MCP server for reading and searching mcpconfig agent transcripts.
//!
//! Tools:
//!   - transcripts_list: List transcripts by date
//!   - transcripts_read: Read a transcript file
//!   - transcripts_search: Search across all transcripts
//!
//! Reads from `${TRANSCRIPT_DIR:-/opt/cpc/transcripts}`.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;

fn transcript_dir() -> PathBuf {
    PathBuf::from(
        std::env::var("TRANSCRIPT_DIR").unwrap_or_else(|_| "/opt/cpc/transcripts".to_string()),
    )
}

// ── JSON-RPC types ──

#[derive(Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    method: Option<String>,
    params: Option<Value>,
    id: Option<Value>,
}

#[derive(Serialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

// ── Tool definitions ──

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "transcripts_list",
            "description": "List recent transcripts. Optionally filter by date (YYYY-MM-DD). Returns filename, slug, date, time, model, duration, iterations, tokens, and first line of user prompt.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "date": {
                        "type": "string",
                        "description": "Filter to a specific date (YYYY-MM-DD). If null/omitted, lists most recent across all dates."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum transcripts to return (default 20)",
                        "default": 20
                    }
                }
            }
        }),
        json!({
            "name": "transcripts_read",
            "description": "Read the full markdown content of a specific transcript file. Filename must match HHMMSS_slug.md format.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filename": {
                        "type": "string",
                        "description": "Transcript filename, e.g. '143052_amd_com.md'. Must match ^\\d{6}_[a-z0-9_]+\\.md$ to prevent path traversal."
                    }
                },
                "required": ["filename"]
            }
        }),
        json!({
            "name": "transcripts_search",
            "description": "Case-insensitive text search across all transcripts in TRANSCRIPT_DIR. Returns matching filenames and context snippets.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Search query (case-insensitive substring match)"
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum results to return (default 10)",
                        "default": 10
                    }
                },
                "required": ["query"]
            }
        }),
    ]
}

// ── Tool implementations ──

/// Validate filename against safe pattern to prevent path traversal.
fn is_safe_filename(name: &str) -> bool {
    let re = regex::Regex::new(r"^\d{6}_[a-z0-9_]+\.md$").unwrap();
    re.is_match(name)
}

/// Parse transcript header metadata from markdown content.
fn parse_header(content: &str) -> Value {
    let mut model = "";
    let mut run_id = "";
    let mut duration_ms = "";
    let mut tokens = "";
    let mut iterations = "";
    let mut user_prompt_line = "";

    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("**Model:** ") {
            model = rest;
        } else if let Some(rest) = line.strip_prefix("**Run ID:** ") {
            run_id = rest;
        } else if let Some(rest) = line.strip_prefix("**Duration:** ") {
            duration_ms = rest;
        } else if let Some(rest) = line.strip_prefix("**Tokens:** ") {
            tokens = rest;
        } else if let Some(rest) = line.strip_prefix("> ") {
            if user_prompt_line.is_empty() {
                user_prompt_line = rest;
            }
        }
    }

    // Parse iterations from duration line like "5432ms (2 iterations)"
    if let Some(start) = duration_ms.find('(') {
        if let Some(end) = duration_ms.find(" iterations)") {
            iterations = &duration_ms[start + 1..end];
        }
    }

    json!({
        "model": model,
        "run_id": run_id,
        "duration": duration_ms,
        "tokens": tokens,
        "iterations": iterations,
        "first_user_line": user_prompt_line,
    })
}

fn handle_transcripts_list(args: &Value) -> Value {
    let dir = transcript_dir();
    let date_filter = args.get("date").and_then(|v| v.as_str());
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;

    let mut entries: Vec<Value> = Vec::new();

    // Collect date directories
    let mut date_dirs: Vec<PathBuf> = Vec::new();
    if let Some(date) = date_filter {
        let specific = dir.join(date);
        if specific.is_dir() {
            date_dirs.push(specific);
        }
    } else {
        // List all date dirs, sorted descending
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut dirs: Vec<PathBuf> = rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            dirs.sort_by(|a, b| b.cmp(a)); // newest first
            date_dirs = dirs;
        }
    }

    'outer: for date_dir in &date_dirs {
        let date_str = date_dir.file_name().and_then(|n| n.to_str()).unwrap_or("");

        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(date_dir) {
            files = rd
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("md"))
                .collect();
            files.sort_by(|a, b| b.cmp(a)); // newest first
        }

        for file in &files {
            let filename = file.file_name().and_then(|n| n.to_str()).unwrap_or("");

            // Extract time and slug from filename like "143052_amd_com.md"
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let (time, slug) = if stem.len() > 7 && stem.as_bytes()[6] == b'_' {
                (&stem[..6], &stem[7..])
            } else {
                (stem, "")
            };

            let content = std::fs::read_to_string(file).unwrap_or_default();
            let header = parse_header(&content);

            entries.push(json!({
                "filename": filename,
                "slug": slug,
                "date": date_str,
                "time": time,
                "model": header["model"],
                "duration_ms": header["duration"],
                "iterations": header["iterations"],
                "tokens": header["tokens"],
                "first_user_line": header["first_user_line"],
            }));

            if entries.len() >= limit {
                break 'outer;
            }
        }
    }

    json!(entries)
}

fn handle_transcripts_read(args: &Value) -> Value {
    let filename = args.get("filename").and_then(|v| v.as_str()).unwrap_or("");

    if !is_safe_filename(filename) {
        return json!({
            "error": "Invalid filename. Must match ^\\d{6}_[a-z0-9_]+\\.md$ (path traversal protection)."
        });
    }

    let dir = transcript_dir();

    // Search all date subdirs for this filename
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let candidate = entry.path().join(filename);
            if candidate.is_file() {
                match std::fs::read_to_string(&candidate) {
                    Ok(content) => return json!({ "content": content }),
                    Err(e) => return json!({ "error": format!("Failed to read: {}", e) }),
                }
            }
        }
    }

    json!({ "error": format!("Transcript '{}' not found", filename) })
}

fn handle_transcripts_search(args: &Value) -> Value {
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

    if query.is_empty() {
        return json!({ "error": "query is required" });
    }

    let query_lower = query.to_lowercase();
    let dir = transcript_dir();
    let mut results: Vec<Value> = Vec::new();

    for entry in walkdir::WalkDir::new(&dir)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if results.len() >= limit {
            break;
        }

        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }

        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let content_lower = content.to_lowercase();
        if !content_lower.contains(&query_lower) {
            continue;
        }

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();

        // Collect matching line snippets
        let mut snippets: Vec<String> = Vec::new();
        for line in content.lines() {
            if line.to_lowercase().contains(&query_lower) {
                let snippet: String = line.chars().take(200).collect();
                snippets.push(snippet);
                if snippets.len() >= 5 {
                    break;
                }
            }
        }

        results.push(json!({
            "filename": filename,
            "snippets": snippets,
        }));
    }

    json!(results)
}

// ── Tool dispatch ──

fn handle_tool_call(name: &str, args: &Value) -> Value {
    match name {
        "transcripts_list" => handle_transcripts_list(args),
        "transcripts_read" => handle_transcripts_read(args),
        "transcripts_search" => handle_transcripts_search(args),
        _ => json!({ "error": format!("Unknown tool: {}", name) }),
    }
}

// ── JSON-RPC handler ──

fn handle_request(request: &JsonRpcRequest) -> Option<JsonRpcResponse> {
    let id = request.id.clone().unwrap_or(Value::Null);
    let method = request.method.as_deref().unwrap_or("");

    if method.starts_with("notifications/") {
        return None;
    }

    let response = match method {
        "initialize" => JsonRpcResponse {
            jsonrpc: "2.0".into(),
            id,
            result: Some(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "mcp-transcripts",
                    "version": "0.1.0",
                    "description": "Read and search mcpconfig agent transcripts"
                }
            })),
            error: None,
        },

        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0".into(),
            id,
            result: Some(json!({ "tools": tool_definitions() })),
            error: None,
        },

        "tools/call" => {
            let params = request.params.as_ref();
            let tool_name = params
                .and_then(|p| p.get("name"))
                .and_then(|n| n.as_str())
                .unwrap_or("");
            let tool_args = params
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or(json!({}));

            let result = handle_tool_call(tool_name, &tool_args);
            let text = serde_json::to_string_pretty(&result).unwrap_or_default();

            JsonRpcResponse {
                jsonrpc: "2.0".into(),
                id,
                result: Some(json!({
                    "content": [{ "type": "text", "text": text }]
                })),
                error: None,
            }
        }

        _ => JsonRpcResponse {
            jsonrpc: "2.0".into(),
            id,
            result: None,
            error: Some(json!({
                "code": -32601,
                "message": format!("Method not found: {}", method)
            })),
        },
    };

    Some(response)
}

// ── Main ──

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };

        if line.trim().is_empty() {
            continue;
        }

        let request: JsonRpcRequest = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(_) => continue,
        };

        if let Some(response) = handle_request(&request) {
            let response_str = serde_json::to_string(&response).unwrap_or_default();
            let mut out = stdout.lock();
            let _ = writeln!(out, "{}", response_str);
            let _ = out.flush();
        }
    }
}

// ── Tests ──

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_safe_filename() {
        assert!(is_safe_filename("143052_amd_com.md"));
        assert!(is_safe_filename("000000_untitled.md"));
        assert!(is_safe_filename("235959_api_list.md"));
        assert!(!is_safe_filename("../../../etc/passwd"));
        assert!(!is_safe_filename("143052_AMD_COM.md")); // uppercase not allowed
        assert!(!is_safe_filename("143052.md")); // no slug
        assert!(!is_safe_filename("foo.md"));
        assert!(!is_safe_filename("143052_amd_com.txt"));
    }

    #[test]
    fn test_parse_header() {
        let content = r#"# amd_com — 2026-05-08 14:30:52 UTC

**Model:** gpt-oss-120b
**Run ID:** abc-123
**Duration:** 5432ms (2 iterations)
**Tokens:** 1500

## User prompt
> Find AMD GPU pricing

## Agent trace
"#;
        let header = parse_header(content);
        assert_eq!(header["model"], "gpt-oss-120b");
        assert_eq!(header["run_id"], "abc-123");
        assert_eq!(header["tokens"], "1500");
        assert_eq!(header["iterations"], "2");
        assert_eq!(header["first_user_line"], "Find AMD GPU pricing");
    }

    #[test]
    fn test_search_empty_query() {
        let result = handle_transcripts_search(&json!({}));
        assert!(result.get("error").is_some());
    }

    #[test]
    fn test_read_traversal_blocked() {
        let result = handle_transcripts_read(&json!({"filename": "../../../etc/passwd"}));
        assert!(result.get("error").is_some());
        let err = result["error"].as_str().unwrap();
        assert!(err.contains("path traversal"));
    }

    #[test]
    fn test_tool_definitions_count() {
        assert_eq!(tool_definitions().len(), 3);
    }

    #[test]
    fn test_handle_request_initialize() {
        let req = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            method: Some("initialize".into()),
            params: None,
            id: Some(json!(1)),
        };
        let resp = handle_request(&req).unwrap();
        let info = resp.result.unwrap();
        assert_eq!(info["serverInfo"]["name"], "mcp-transcripts");
    }

    #[test]
    fn test_handle_request_tools_list() {
        let req = JsonRpcRequest {
            jsonrpc: Some("2.0".into()),
            method: Some("tools/list".into()),
            params: None,
            id: Some(json!(2)),
        };
        let resp = handle_request(&req).unwrap();
        let tools = resp.result.unwrap();
        assert_eq!(tools["tools"].as_array().unwrap().len(), 3);
    }
}
