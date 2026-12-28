#!/bin/sh
# Runs deploy/setup.sh for real, with every choice, and looks at Sentinel from
# outside after each. Needs Docker, and ports 80, 443 and 3101. It removes the
# Compose project "sentinel" with its data, so it refuses where there is one.
#   SENTINEL_IMAGE=sentinel:dev ./scripts/try-setup.sh
set -eu
cd "$(dirname "$0")/.."
SENTINEL_FILES="file://$PWD/deploy"
export SENTINEL_FILES
setup="$PWD/deploy/setup.sh"
if docker volume inspect sentinel_sentinel-db > /dev/null 2>&1; then
  echo "There is a Sentinel here already. This test would delete it." >&2
  exit 1
fi
dir="$(mktemp -d)"
end() {
  result=$?
  [ "$result" = 0 ] || (cd "$dir" && docker compose logs --tail 40)
  docker rm -f try-setup-proxy > /dev/null 2>&1 || true
  (cd "$dir" && docker compose down -v > /dev/null 2>&1) || true
  rm -rf "$dir"
  exit "$result"
}
trap end EXIT

run() { echo "== $*"; sh "$setup" --dir "$dir" "$@" < /dev/null > "$dir/said" 2>&1 || { cat "$dir/said"; return 1; }; }
# Says what is wrong; a bare [ only fails.
is() { [ "$2" = "$3" ] || { echo "$1: \"$2\" instead of \"$3\""; return 1; }; }
has() { grep -qF -- "$1" "$2" || { echo "\"$1\" is not in $2:"; cat "$2"; return 1; }; }
refuses() { echo "== refuses $*"; if sh "$setup" --dir "$dir" "$@" < /dev/null > "$dir/said" 2>&1; then echo "It did not refuse."; return 1; fi; }
get() { curl -fsS --noproxy '*' "$@"; }
# The address that Sentinel puts in the command for a new agent.
thinks() { get "$@" | sed -n "s/^server='\(.*\)'\$/\1/p"; }

run --https none
has 'Setup code: ' "$dir/said"
get http://127.0.0.1:3101/health > /dev/null
is 'published on' "$(docker port sentinel-sentinel-1 3101 | sed -n 1p)" 0.0.0.0:3101
password="$(grep '^POSTGRES_PASSWORD=' "$dir/.env")"
is 'length of the password' "${#password}" 82
is 'rights of .env' "$(stat -c %a "$dir/.env")" 600
is 'http address' "$(thinks http://127.0.0.1:3101/install.sh)" http://127.0.0.1:3101
is 'a header from anybody' "$(thinks -H 'X-Forwarded-Proto: https' http://127.0.0.1:3101/install.sh)" http://127.0.0.1:3101

echo 'LOG_LEVEL=debug' >> "$dir/.env"
run --https caddy --name sentinel.example.org
caddy() { get --cacert "$dir/sentinel-ca.crt" --connect-to "$name:443:127.0.0.1:443" "$@"; }
name=sentinel.example.org
is 'https address' "$(thinks --cacert "$dir/sentinel-ca.crt" --connect-to "$name:443:127.0.0.1:443" "https://$name/install.sh")" "https://$name"
if caddy -D - -o /dev/null "https://$name/" | grep -i strict-transport; then echo "HSTS came through"; exit 1; fi
is 'from http to https' "$(curl -sS --noproxy '*' -o /dev/null -w '%{redirect_url}' --connect-to "$name:80:127.0.0.1:80" "http://$name/")" "https://$name/"
is 'published on' "$(docker port sentinel-sentinel-1 3101)" 127.0.0.1:3101
is password "$(grep '^POSTGRES_PASSWORD=' "$dir/.env")" "$password"
has LOG_LEVEL=debug "$dir/.env"

# By address: such a program does not say which name it wants. Same certificate.
cp "$dir/sentinel-ca.crt" "$dir/before.crt"
name="$(hostname -I | cut -d' ' -f1)"
run --https caddy --name "$name"
cmp "$dir/before.crt" "$dir/sentinel-ca.crt"
is 'https address' "$(thinks --cacert "$dir/sentinel-ca.crt" "https://$name/install.sh")" "https://$name"

# A proxy on this machine: Sentinel believes it, and is not open to the network.
run --https proxy --proxy here
is 'published on' "$(docker port sentinel-sentinel-1 3101)" 127.0.0.1:3101
is 'https address' "$(thinks -H 'X-Forwarded-Proto: https' -H 'Host: monitor.example.org' http://127.0.0.1:3101/install.sh)" https://monitor.example.org
is 'Caddy is gone' "$(docker ps -aq --filter label=com.docker.compose.service=caddy)" ''
[ ! -e "$dir/compose.override.yaml" ] && [ ! -e "$dir/Caddyfile" ]

# A proxy in a container that has a network of its own, like Nginx Proxy Manager.
run --https proxy --proxy docker
docker run -d --name try-setup-proxy caddy:2 caddy reverse-proxy --from :8080 --to "$name:3101" --header-up "X-Forwarded-Proto: https" > /dev/null
sleep 3
inside="$(docker inspect try-setup-proxy -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}')"
is 'https address' "$(thinks "http://$inside:8080/install.sh")" "https://$inside:8080"
docker rm -f try-setup-proxy > /dev/null

# One on another machine: only that one is believed.
run --https proxy --proxy 10.20.0.15
has TRUSTED_PROXIES=10.20.0.15 "$dir/.env"
is 'a header from anybody' "$(thinks -H 'X-Forwarded-Proto: https' http://127.0.0.1:3101/install.sh)" http://127.0.0.1:3101

refuses --https proxy --proxy proxy.example.org
refuses --https caddy --name 'a b'
refuses --https sometimes
# What somebody wrote stays, unless they say yes.
printf 'services:\n  caddy:\n    image: caddy:2\n' > "$dir/compose.override.yaml"
refuses --https caddy --name "$name"
has 'which it did not write' "$dir/said"
is 'their file' "$(sed -n 3p "$dir/compose.override.yaml")" '    image: caddy:2'
rm "$dir/compose.override.yaml"
# Without the password the database that is there cannot be opened.
mv "$dir/.env" "$dir/env"
refuses --https none
has 'another folder' "$dir/said"
mv "$dir/env" "$dir/.env"
echo "All of it works."
