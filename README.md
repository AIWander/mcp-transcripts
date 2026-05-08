# mcp-transcripts

STDIO MCP server for reading and searching agent transcripts written by [mcpconfig](https://github.com/AIWander/mcpconfig). Model-agnostic, droplet-resident, zero dependencies beyond the Rust standard library + serde.

## Install

```bash
cargo build --release
# Binary at target/release/mcp-transcripts
```

Add to your MCP config:

```json
{
  "name": "transcripts",
  "command": "/path/to/mcp-transcripts",
  "args": [],
  "env": { "TRANSCRIPT_DIR": "/opt/cpc/transcripts" }
}
```

## Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `TRANSCRIPT_DIR` | `/opt/cpc/transcripts` | Root directory containing date-based transcript subdirectories |

## Tools

### `transcripts_list`

List recent transcripts with metadata.

| Parameter | Type | Default | Description |
|-----------|------|---------|-------------|
| `date` | string? | null | Filter to YYYY-MM-DD. If omitted, lists most recent across all dates |
| `limit` | integer | 20 | Maximum results |

Returns: `[{filename, slug, date, time, model, duration_ms, iterations, tokens, first_user_line}]`

### `transcripts_read`

Read the full markdown content of a transcript.

| Parameter | Type | Required | Description |
|-----------|------|----------|-------------|
| `filename` | string | yes | Must match `^\d{6}_[a-z0-9_]+\.md$` |

Returns: `{content: "..."}` or `{error: "..."}`

### `transcripts_search`

Case-insensitive search across all transcripts.

| Parameter | Type | Default | Description |
|-----------|------|---------|-------------|
| `query` | string | required | Search text |
| `limit` | integer | 10 | Maximum results |

Returns: `[{filename, snippets: ["..."]}]`

## Security

- **Path traversal protection**: `transcripts_read` validates filenames against `^\d{6}_[a-z0-9_]+\.md$`. Arbitrary paths are rejected.
- **Read-only**: This server only reads files. It cannot write, delete, or modify transcripts.
- All file access is confined to `TRANSCRIPT_DIR` and its subdirectories.

## License

MIT
