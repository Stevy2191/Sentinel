# Request security (developer notes)

Code: `crates/sentinel-server/src/api/security.rs`. Tests: unit tests in
that file and `crates/sentinel-server/tests/security.rs`. User-facing
article: `v2/help/reverse-proxy.md`.

## Layers

`api::app` wraps every route, the API fallback and the web UI, from the
outside in:

1. `client_info_layer`: builds `ClientInfo { ip, https, host }` from the
   peer address (`ConnectInfo<SocketAddr>`, so `main.rs` serves with
   `into_make_service_with_connect_info`) and, only when the peer is in
   `AppState::trusted_proxies`, from `X-Forwarded-For/Proto/Host`.
2. `headers_layer`: CSP (`UI_CSP` for pages, `API_CSP` for `/api/`; with a
   background for the map of the sites, `web.rs` adds that one server to
   `img-src`),
   `nosniff`, `X-Frame-Options: DENY`, referrer, permissions, COOP/CORP,
   `Cache-Control: no-store` on `/api/`, HSTS when `ClientInfo::https`.
3. `request::middleware`: request id and the log line (now with `client`).
4. `csrf_layer`: for every method but GET, HEAD and OPTIONS.

## Trusted proxies

`X-Forwarded-For` is walked from the right; the first address that is not
a trusted proxy is the client. An unparsable hop stops the walk and the
peer is used. `X-Forwarded-Proto` and `X-Forwarded-Host` use their last
value. IPv4-mapped IPv6 peers are matched as IPv4. Default: loopback only
(`SENTINEL_TRUSTED_PROXIES`, `none` for an empty list), as in the v1 fix.

Handlers get the client with `Extension<ClientInfo>`; for the audit log
use `client.audit_origin()` (client IP plus the current request id).

## CSRF defense

No CORS is offered, so a page on another site can only send "simple"
requests (forms, `text/plain`), never JSON, and never reads the answer.

- `Origin` present: must equal `scheme://host` of this request (from
  `ClientInfo`) or the `general.external_url` setting, else 403
  `cross_site_request`. `null` and sibling hosts are refused. If the
  setting cannot be read, only the request's own origin is allowed.
- No `Origin` but `Sec-Fetch-Site`: must be `same-origin` or `none`.
- Neither: not a browser (an API script); allowed through.
- A body must be `application/json`, else 415. A body is "absent" when
  `Content-Length: 0` or the stream is already empty (HTTP/2 bodies need
  not have a length).

Sign-in cookies (task B2) are `SameSite`, a second layer; this one does
not depend on them.

## Gotchas

- The Vite dev server proxy must keep the `Host` header
  (`changeOrigin: false`, the default) or every change gets 403.
- CSP has no `'unsafe-inline'`: no inline `<script>`, no `style=""`
  attributes in server-rendered HTML. React's `style` prop is set through
  the DOM and is allowed. Charts that inject `<style>` tags need a change
  to `UI_CSP` with a reason in the PR.
- A new route that must accept cross-site posts (push and heartbeat URLs,
  task D8) is still under `csrf_layer`: senders there are scripts without
  `Origin`, which pass. Do not add exceptions by path.

See also the [threat model](threat-model.md) for what these layers defend against.
