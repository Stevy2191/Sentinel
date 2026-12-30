# Running behind a reverse proxy

Sentinel serves plain HTTP. For HTTPS, put a reverse proxy in front of it
(Caddy, nginx, Traefik, HAProxy) and let the proxy hold the certificate.

No proxy yet? The [setup script](install-with-docker-compose.md#1-run-the-setup-script)
can install Caddy next to Sentinel. It also fills in which proxy to trust, as below.

## What the proxy must send

| Header | Why |
| --- | --- |
| `Host` (or `X-Forwarded-Host`) | Sentinel checks that changes come from its own pages by comparing the browser's `Origin` with the address you used |
| `X-Forwarded-Proto: https` | Tells Sentinel the browser used HTTPS, so it turns on HSTS (browsers then refuse plain HTTP for a year) |
| `X-Forwarded-For` | The real client address, shown in the log and the audit log |

Caddy and Traefik send all three by default. For nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:3101;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}
```

## Live updates

The top bar says **Live** while the page gets changes as they happen. They
come over one long answer (`/api/v2/live`, server-sent events). It needs no
websockets. Sentinel tells nginx, and so Nginx Proxy Manager, not to buffer
it. If the top bar keeps saying **Connecting…**, turn off response buffering
for that path in your proxy, and allow an answer to last at least 30
seconds without data.

## Tell Sentinel which proxies to trust

Anyone can write an `X-Forwarded-For` header, so Sentinel believes these
headers only from the proxies listed in `SENTINEL_TRUSTED_PROXIES`. The
default is this machine only (`127.0.0.0/8` and `::1`), which is right
when the proxy runs on the same server.

When the proxy is elsewhere, list its address or network, separated by
commas:

```
SENTINEL_TRUSTED_PROXIES=10.20.9.5, 172.18.0.0/16
```

- In Docker Compose the setting is `TRUSTED_PROXIES` in `.env`. A proxy on the
  same machine, in a container or not, reaches Sentinel from the Compose
  network and not from `127.0.0.1`: list that network (for example
  `172.18.0.0/16`, shown by `docker network inspect sentinel_default`).
- Set `none` to trust no proxy at all.
- List only proxies. Listing a whole office network lets anyone there
  pretend to be any address in the audit log.

If the client address in the log is always the proxy's, the proxy is not
in the list. If changes fail with "This request came from another site
and was refused", the proxy is not passing `Host` (or the proxy is not
trusted and Sentinel sees its internal address).

## External URL

If people reach Sentinel by more than one name, set **External URL**
(`SENTINEL_EXTERNAL_URL`, see [Server configuration](configuration.md))
to the main one. Pages loaded from that address are always allowed to make
changes, whatever `Host` the proxy passes.

## What Sentinel does for every page

You do not need to add security headers in the proxy. Sentinel sends a
strict Content Security Policy, refuses to be shown inside another site's
frame, turns off content-type guessing, and asks browsers not to cache API
answers. Changes are accepted only from Sentinel's own pages or from
scripts that send JSON with no browser `Origin` (API clients).
