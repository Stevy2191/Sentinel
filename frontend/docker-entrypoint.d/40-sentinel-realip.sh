#!/bin/sh
# Writes /etc/nginx/sentinel-realip.conf from UPSTREAM_PROXIES, a
# comma-separated list of the reverse proxies in front of Sentinel (Nginx
# Proxy Manager, Caddy, Traefik, cloudflared...), as IPs or CIDRs.
#
# With it set, nginx takes the client address from X-Forwarded-For, but only
# when the request came through one of those proxies. Left empty, nothing is
# trusted and the client address is whoever connected to nginx. Either way
# nginx then sends the backend a single, clean X-Forwarded-For (see
# nginx.conf), so a client can't plant its own address in the header.
set -eu
out=/etc/nginx/sentinel-realip.conf
: > "$out"
[ -n "${UPSTREAM_PROXIES:-}" ] || exit 0

for p in $(printf '%s' "$UPSTREAM_PROXIES" | tr ',' ' '); do
  # IPv4 or IPv6, optional /prefix. Anything else is refused so the value
  # can't inject nginx directives.
  if ! printf '%s' "$p" | grep -Eq '^[0-9A-Fa-f:.]+(/[0-9]{1,3})?$'; then
    echo "sentinel: UPSTREAM_PROXIES entry '$p' is not an IP or CIDR; refusing to start" >&2
    exit 1
  fi
  echo "set_real_ip_from $p;" >> "$out"
done
{
  echo "real_ip_header X-Forwarded-For;"
  echo "real_ip_recursive on;"
} >> "$out"
echo "sentinel: trusting X-Forwarded-For from: $UPSTREAM_PROXIES"
