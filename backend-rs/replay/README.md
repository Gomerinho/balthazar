# Dev-Only Outbound HTTP Replay (`PICSOU_REPLAY_DIR`)

When `PICSOU_PROFILE=dev` and `PICSOU_REPLAY_DIR` points to a directory of JSON cassettes, the
backend starts an in-process HTTP replay server on `127.0.0.1:0`, rewrites configured upstream
HTTP(S) base URLs to it, and attaches a process-local proxy in `crate::http::http_client_builder`
so outbound HTTP calls never escape to the network.

Outside `PICSOU_PROFILE=dev`, `PICSOU_REPLAY_DIR` is ignored and the replay layer stays completely
inactive.

## Usage

```bash
PICSOU_PROFILE=dev \
PICSOU_REPLAY_DIR=replay/cassettes \
DATABASE_URL=sqlite://.local/picsou.db \
PICSOU_SECRETS_DIR=.local/secrets \
  backend-rs/target/debug/picsou
```

## Cassette Format

Every `*.json` file under `PICSOU_REPLAY_DIR` (recursively, sorted lexicographically by path;
dotfiles and dot-directories are skipped) is loaded at startup. Invalid JSON or a missing
directory fails startup immediately.

Each file may be:
- an object with an `"entries"` array (plus optional `"name"` / `"description"` metadata),
- a bare JSON array of entries, or
- a single entry object.

Each entry has the shape:

```json
{
  "request": {
    "method": "GET",
    "host": "query1.finance.yahoo.com",
    "path": "/v8/finance/chart/AAPL",
    "pathPrefix": false,
    "query": {
      "interval": "1d"
    },
    "once": false
  },
  "response": {
    "status": 200,
    "headers": {
      "content-type": "application/json"
    },
    "body": { "example": true },
    "bodyText": null
  }
}
```

### Request Matching

- `method` (optional, default `"GET"`): HTTP method (case-insensitive), or `"*"` for any method.
- `host` (required): Upstream host (case-insensitive). For non-native sidecars (e.g. `tr-auth`,
  `revolut-auth`), use the compose service name from `backend-rs/src/sidecars.tsv`.
- `path` (required): Percent-decoded request path. Exact match unless `pathPrefix: true`.
- `query` (optional): Map of required query key/value pairs. Extra query parameters on the
  incoming request are allowed.
- `once` (optional, default `false`): When `true`, the entry matches at most once (useful for
  sequencing a `429` followed by a `200`).

Entries are evaluated in deterministic sorted `(file, index)` order; the first matching entry
wins.

### Response Fields

- `status` (optional, default `200`): HTTP status code.
- `headers` (optional): Response headers. Defaults to `content-type: application/json` for `body`
  and `text/plain; charset=utf-8` for `bodyText`.
- `body` (optional): JSON value serialized as the response body.
- `bodyText` (optional): Raw UTF-8 string body (takes precedence over `body`).

### Unmatched Requests

Any request with no matching cassette entry logs a warning (method, host, and path only — never
secrets, query values, or amounts) and returns `502 Bad Gateway` with:

```json
{
  "error": "replay_unmatched",
  "method": "GET",
  "host": "query1.finance.yahoo.com",
  "path": "/v8/finance/chart/UNKNOWN"
}
```

## Privacy Rule

Cassettes committed to this repository must contain only invented/anonymized data: no real names,
amounts, IBANs, account numbers, tokens, or private hosts.
