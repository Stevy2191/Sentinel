# The Sentinel API

Everything the web interface does goes through Sentinel's REST API, so
scripts and other tools can do the same.

- **Address:** `https://<your Sentinel>/api/v2/`
- **Description:** `https://<your Sentinel>/api/v2/openapi.json` is an
  OpenAPI 3 document listing every endpoint, its fields and its answers.
  Load it into any OpenAPI viewer or client generator.
- **Format:** requests and answers are JSON. Send request bodies with
  `Content-Type: application/json`; other formats are refused.
- **Sign-in:** scripts use an [API token](api-tokens.md):
  `Authorization: Bearer sntl_...`.

## Checking that Sentinel is up

| Address | Answer |
| --- | --- |
| `/health` | `{"state":"ok"}` whenever the server is running. For container and load-balancer checks |
| `/api/v2/health` | `ok`, or `degraded` when the server cannot reach its database |

## Errors

Every error has the same shape:

```json
{
  "error": {
    "code": "validation_failed",
    "message": "Some fields need attention.",
    "fields": { "name": "Required." },
    "request_id": "3f2a9c0d4b6e4f81a2c35d7e9b1f0a64"
  }
}
```

- `code` is stable; scripts should check it rather than the message.
  Common codes: `bad_request`, `validation_failed`, `unauthorized`,
  `forbidden`, `not_found`, `conflict`, `rate_limited`, `internal`.
- `fields` appears with `validation_failed` and names each field to fix.
- `request_id` is also in the `x-request-id` header of every answer. If
  something goes wrong, quote it: an administrator can find the matching
  lines in the server log.

If you run Sentinel behind a reverse proxy that sets its own
`x-request-id`, Sentinel keeps it when it is a plain value (8 to 64
letters, digits, `-`, `_` or `.`), so the proxy's and Sentinel's logs match.
