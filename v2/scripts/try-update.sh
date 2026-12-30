#!/bin/sh
# Updates a real Sentinel with deploy/update.sh, as the button on the page About
# does: to a newer image, to the same one, and to some that do not work. Needs
# Docker, systemd, sudo (or root) and ports 3101 and 5055. It removes the Compose project
# "sentinel" with its data, so it refuses where there is one.
#   SENTINEL_IMAGE=sentinel:dev ./scripts/try-update.sh
set -eu
cd "$(dirname "$0")/.."
SENTINEL_FILES="file://$PWD/deploy"
export SENTINEL_FILES
first="${SENTINEL_IMAGE:-ghcr.io/stevy2191/sentinel:edge}"
unset SENTINEL_IMAGE
edge=127.0.0.1:5055/sentinel:edge
next=127.0.0.1:5055/sentinel:next
kinds=application/vnd.oci.image.index.v1+json,application/vnd.oci.image.manifest.v1+json,application/vnd.docker.distribution.manifest.v2+json,application/vnd.docker.distribution.manifest.list.v2+json
if docker volume inspect sentinel_sentinel-db > /dev/null 2>&1; then
  echo "There is a Sentinel here already. This test would delete it." >&2
  exit 1
fi
root() { if [ "$(id -u)" = 0 ]; then "$@"; else sudo "$@"; fi; }
dir="$(mktemp -d)"
end() {
  result=$?
  [ "$result" = 0 ] || root journalctl -u sentinel-update.service --no-pager -n 60 || true
  root env SENTINEL_FILES="$SENTINEL_FILES" sh deploy/setup.sh --updates off || true
  (cd "$dir" && docker compose down -v > /dev/null 2>&1) || true
  docker rm -f try-update-registry > /dev/null 2>&1 || true
  docker rmi "$edge" sentinel:before-update > /dev/null 2>&1 || true
  root rm -rf "$dir"
  exit "$result"
}
trap end EXIT
is() { [ "$2" = "$3" ] || { echo "$1: \"$2\" instead of \"$3\""; return 1; }; }
updates() { root env SENTINEL_FILES="$SENTINEL_FILES" sh deploy/setup.sh --updates "$@"; }
image() { docker inspect sentinel-sentinel-1 -f '{{.Image}}'; }
healthy() { curl -fsS --noproxy '*' -o /dev/null http://127.0.0.1:3101/health; }
db() { docker exec sentinel-db-1 psql -U sentinel -d sentinel -qAtc "$1"; }
# Publishes a new edge: the first image and what comes in. The name moves in the
# registry only: here it would take the name from the image that runs.
publish() {
  { echo "FROM $first"; cat; } | docker build -q -t "$next" - > /dev/null
  docker push -q "$next" > /dev/null
  docker rmi "$next" > /dev/null
  api=http://127.0.0.1:5055/v2/sentinel/manifests
  kind="$(curl -fsS --noproxy '*' -H "Accept: $kinds" -o "$dir/manifest" -w '%{content_type}' "$api/next")"
  curl -fsS --noproxy '*' -X PUT -H "Content-Type: $kind" --data-binary "@$dir/manifest" "$api/edge"
}
# Presses the button, and waits for one of the ends.
press() {
  echo "== $1"
  root rm -f "$shelf/update-status"
  root touch "$shelf/update-wanted"
  tries=0
  while :; do
    state="$(root cat "$shelf/update-status" 2> /dev/null | sed -n 's/.*"state":"\([a-z_]*\)".*/\1/p')"
    case "$state" in '' | downloading | restarting) ;; *) break ;; esac
    tries=$((tries + 1))
    [ "$tries" -lt 180 ] || { echo "It did not end: \"$state\""; return 1; }
    sleep 1
  done
  is "$1" "$state" "$2"
  if root test -e "$shelf/update-wanted"; then echo "The wish is still there."; return 1; fi
}

docker run -d --name try-update-registry -p 127.0.0.1:5055:5000 registry:2 > /dev/null
sleep 2
docker image inspect "$first" > /dev/null 2>&1 || docker pull -q "$first"
echo 'LABEL try=1' | publish
echo 'LABEL try=2' > "$dir/two"
# As setup.sh leaves it, but with an image of our own.
cp deploy/compose.yaml "$dir/compose.yaml"
printf 'POSTGRES_PASSWORD=try\nDB_MEMORY=1GB\nSENTINEL_IMAGE=%s\n' "$edge" > "$dir/.env"
(cd "$dir" && docker compose up -d --quiet-pull --wait --wait-timeout 200 > "$dir/said" 2>&1) || { cat "$dir/said"; exit 1; }
updates on
shelf="$(docker volume inspect sentinel_sentinel-backups -f '{{.Mountpoint}}')"
is 'told' "$(root sed 's/,.*//' "$shelf/update-status")" '{"state":"ready"'

one="$(image)"
press 'nothing newer' same
is 'image' "$(image)" "$one"

publish < "$dir/two"
press 'a newer one' updated
two="$(image)"
[ "$two" != "$one" ] || { echo "It still runs the old image."; exit 1; }
healthy
if docker image inspect "$one" > /dev/null 2>&1; then echo "The old image is still there."; exit 1; fi

echo 'ENTRYPOINT ["/usr/bin/sentinel-server", "no-such-command"]' | publish
press 'one that does not start' went_back
is 'image' "$(image)" "$two"
healthy

# It changed the database before it failed, so the one before cannot start either.
db "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (999999, 'try', true, '', 0)"
press 'one that leaves the database changed' broken
[ "$(image)" != "$two" ] || { echo "It does not run the new image."; exit 1; }
db 'DELETE FROM _sqlx_migrations WHERE version = 999999'

docker stop try-update-registry > /dev/null
press 'no registry' no_download
docker start try-update-registry > /dev/null
sleep 2

# Whoever is in Sentinel can put what they like in its folder.
publish < "$dir/two"
echo mine > "$dir/victim"
root ln -s "$dir/victim" "$shelf/update-status.link"
(
  sleep 0.5
  root mv -fT "$shelf/update-status.link" "$shelf/update-status"
) &
press 'a way back to one that works' updated
wait
healthy
is 'a file elsewhere' "$(cat "$dir/victim")" mine

# The folder was moved by hand.
mv "$dir" "$dir.moved"
dir="$dir.moved"
updates on --dir "$dir" > /dev/null
press 'after a move' same

updates off
[ ! -e /etc/systemd/system/sentinel-update.path ] && [ ! -e /usr/local/lib/sentinel ]
if root test -e "$shelf/update-status"; then echo "Sentinel still thinks that it can."; exit 1; fi
echo "All of it works."
