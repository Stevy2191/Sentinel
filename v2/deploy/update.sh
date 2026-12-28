#!/bin/sh
# Updates Sentinel, as root. "setup.sh --updates on" puts it in
# /usr/local/lib/sentinel, and sentinel-update.path starts it when an
# administrator pressed "Update Sentinel" on the page About: Sentinel then
# puts the file update-wanted among its backups. Only that it is there counts.
# Nothing is read from that folder, and what is told there replaces a name
# without following it, so whoever breaks into Sentinel can at most start an
# update. Notes: docs/dev/updates.md.
set -u
here="$(dirname "$0")"

ours() {
  docker ps -aq --filter label=com.docker.compose.project=sentinel --filter label=com.docker.compose.service=sentinel | head -n 1
}

# Tells Sentinel how it goes. The folder above belongs to root alone.
tell() {
  next="$(mktemp "$(dirname "$shelf")/sentinel-update.XXXXXX")" || return 0
  printf '{"state":"%s","at":%s}\n' "$1" "$(date +%s)" > "$next"
  chmod 644 "$next"
  mv -fT "$next" "$shelf/update-status" || rm -f "$next"
  echo "$1"
}

# Changing the database can take long, and Sentinel does not answer until then.
# One that does not work ends, and Docker starts it again and again.
works() {
  tries=0
  while [ "$tries" -lt 360 ]; do
    how="$(docker inspect "$(ours)" -f '{{.State.Health.Status}} {{.RestartCount}}' 2> /dev/null)"
    [ "${how% *}" != healthy ] || return 0
    [ "${how#* }" -lt 5 ] || return 1
    tries=$((tries + 1))
    sleep 5
  done
  return 2
}

# The database and a proxy stay as they are.
start() {
  docker compose up -d --no-deps --no-build --pull never sentinel && works
}

id="$(ours)"
[ -n "$id" ] || { echo "Sentinel does not run on this machine."; exit 1; }
shelf="$(docker inspect "$id" -f '{{range .Mounts}}{{if and (eq .Type "volume") (eq .Destination "/var/lib/sentinel/backups")}}{{.Source}}{{end}}{{end}}')"
[ -n "$shelf" ] || { echo "Sentinel has no volume for its backups."; exit 1; }
rm -f "$shelf/update-wanted"
if [ "${1:-}" = ready ]; then
  tell ready
  exit
fi

# Docker keeps the old folder when somebody moved it by hand.
folder="$(docker inspect "$id" -f '{{index .Config.Labels "com.docker.compose.project.working_dir"}}')"
[ -e "$folder/compose.yaml" ] || folder="$(cat "$here/folder")"
if ! cd "$folder" || [ ! -e compose.yaml ]; then
  tell no_folder
  exit 1
fi

tell downloading
# A name for the one that runs, or Docker throws it away when the new one comes.
keep=sentinel:before-update
old="$(docker inspect "$id" -f '{{.Image}}')"
docker rmi "$keep" > /dev/null 2>&1
docker tag "$old" "$keep" || echo "There is no way back to the image that runs."
if ! docker compose pull --quiet sentinel; then
  docker rmi "$keep" > /dev/null
  tell no_download
  exit 1
fi
tell restarting
start
case $? in
  0)
    docker rmi "$keep" > /dev/null 2>&1
    # The same image: compose left everything as it was.
    if [ "$(docker inspect "$(ours)" -f '{{.Image}}')" = "$old" ]; then
      tell same
      exit
    fi
    tell updated
    ;;
  2)
    tell slow
    exit 1
    ;;
  *)
    docker compose logs --tail 30 sentinel
    # The one before does not start either when the database was changed already.
    if SENTINEL_IMAGE="$keep" start; then
      tell went_back
    else
      docker compose up -d --no-deps --no-build --pull never sentinel
      tell broken
    fi
    exit 1
    ;;
esac
