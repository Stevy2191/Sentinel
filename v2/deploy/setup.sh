#!/bin/sh
# Sets up Sentinel on this machine with Docker, and asks how people and servers
# reach it: through a proxy of your own, through Caddy with a certificate that it
# makes itself, or by plain http.
#   curl -fsSLO https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy/setup.sh
#   sh setup.sh
# Run it again to choose something else. It keeps your password, your other
# settings and all data. Guide: help/install-with-docker-compose.md.
set -eu

files="${SENTINEL_FILES:-https://raw.githubusercontent.com/Stevy2191/Sentinel/main/v2/deploy}"
mark='# Written by setup.sh, which replaces this file when it runs again.'
choice=''
name=''
proxy=''
dir=''

stop() {
  echo "$1" >&2
  exit 1
}

usage() {
  cat << 'END'
sh setup.sh [--https proxy|caddy|none] [--proxy here|docker|ADDRESS] [--name NAME] [--dir FOLDER]

  --https proxy   HTTPS comes from a proxy of your own. --proxy says where that is:
                  here (on this machine), docker (in a container on this machine),
                  or the address of another machine
  --https caddy   Install Caddy next to Sentinel, with a certificate it makes itself.
                  --name is the name or IP address that people type for Sentinel
  --https none    Only http. Agents cannot be installed then
  --dir           The folder for Sentinel's files (~/sentinel)

It asks for what you leave out.
END
}

# Reads an answer into $answer. Also works as "curl ... | sh", where the script
# itself is what comes in.
ask() {
  printf '%s' "$1"
  if [ -t 0 ]; then
    read -r answer || stop "No answer."
  elif (: < /dev/tty) 2> /dev/null; then
    read -r answer < /dev/tty || stop "No answer."
  else
    echo
    stop "Nobody is here to answer. Say it on the command line: see sh setup.sh --help"
  fi
}

# The value of a setting in .env, without quotes.
setting() {
  [ -e .env ] || return 0
  sed -n "s/^$1=//p" .env | tail -n 1 | sed "s/^'\(.*\)'\$/\1/; s/^\"\(.*\)\"\$/\1/"
}

# Changes one line of .env and leaves the others as they are.
set_setting() {
  changed="$(KEY="$1" VALUE="$2" awk '
    index($0, ENVIRON["KEY"] "=") == 1 { if (!done) print ENVIRON["KEY"] "=" ENVIRON["VALUE"]; done = 1; next }
    { print }
    END { if (!done) print ENVIRON["KEY"] "=" ENVIRON["VALUE"] }' .env)"
  printf '%s\n' "$changed" > .env
}

ours() {
  [ -e "$1" ] && grep -qxF "$mark" "$1"
}

is_name() {
  printf '%s' "$1" | grep -qE '^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$'
}

# The container of Caddy that runs beside Sentinel; with -a also one that stopped.
caddy() {
  docker ps -q "$@" --filter label=com.docker.compose.project=sentinel --filter label=com.docker.compose.service=caddy
}

choose() {
  if [ -z "$choice" ]; then
    cat << 'END'

How will people and servers reach Sentinel?

  1) Through your own proxy
     You already have Nginx Proxy Manager, Traefik, Caddy or another one, and
     it takes care of HTTPS.
  2) Through Caddy, installed next to Sentinel
     HTTPS with a certificate that Caddy makes itself. Each computer and server
     has to trust that certificate once.
  3) Only http
     Nothing is encrypted, passwords included, and agents cannot be installed on
     servers, because they only speak HTTPS. Good for a quick look.

END
    while [ -z "$choice" ]; do
      ask "Choose 1, 2 or 3: "
      case "$answer" in
        1) choice=proxy ;;
        2) choice=caddy ;;
        3) choice=none ;;
      esac
    done
  fi

  case "$choice" in
    proxy)
      if [ -z "$proxy" ]; then
        cat << 'END'

Where does your proxy run?

  1) On this machine
  2) On this machine, in a Docker container (often so with Nginx Proxy Manager)
  3) On another machine

END
        while [ -z "$proxy" ]; do
          ask "Choose 1, 2 or 3: "
          case "$answer" in
            1) proxy=here ;;
            2) proxy=docker ;;
            3)
              ask "The IP address of that machine: "
              proxy="$answer"
              ;;
          esac
        done
      fi
      case "$proxy" in
        here | docker) ;;
        *)
          printf '%s' "$proxy" | grep -qE '^([0-9]{1,3}(\.[0-9]{1,3}){3}|[0-9A-Fa-f:]*:[0-9A-Fa-f:]*)$' \
            || stop "$proxy is not an IP address. Sentinel needs the address of the proxy, not its name."
          ;;
      esac
      ;;
    caddy)
      if [ -z "$name" ]; then
        # The one from last time, or else the full name of this machine.
        before=''
        if ours Caddyfile; then before="$(sed -n 's/^# Address: //p' Caddyfile)"; fi
        [ -n "$before" ] || before="$(hostname -f 2> /dev/null | grep -F . || true)"
        echo
        echo "Which name or IP address will people type for Sentinel? A name such as"
        echo "sentinel.example.org has to be in your DNS and lead to this machine."
        while ! is_name "$name"; do
          ask "Name or address${before:+ [$before]}: "
          name="${answer:-$before}"
          name="${name#https://}"
          name="${name%/}"
        done
      fi
      is_name "$name" || stop "$name is not a name or an IP address. Leave out https:// and the port."
      name="$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')"
      ;;
  esac
}

# Files of somebody else are kept under another name, and only after a yes.
make_room() {
  for file in "$@"; do
    [ -e "$file" ] || continue
    ours "$file" && continue
    found="${found:-}${found:+ and }$file"
  done
  [ -n "${found:-}" ] || return 0
  echo
  echo "In $PWD this script found $found, which it did not write."
  ask "Set aside with .old after the name, and go on? Its changes no longer count then. [y/N] "
  case "$answer" in
    y | Y | yes | Yes) ;;
    *) stop "Nothing was changed." ;;
  esac
  for file in "$@"; do
    [ -e "$file" ] || continue
    ours "$file" && continue
    [ ! -e "$file.old" ] || stop "There is a $file.old already. Move it away first."
    mv "$file" "$file.old"
  done
}

write_caddy() {
  # default_sni: programs do not say which name they want when they are given an
  # IP address. Strict-Transport-Security would forbid people for a year to click
  # past a warning, or to go back to http, should the certificate ever be lost.
  cat > Caddyfile << END
$mark
# Address: $name
{
	admin off
	persist_config off
	skip_install_trust
	default_sni $name
}

$name {
	tls internal
	reverse_proxy sentinel:3101 {
		header_down -Strict-Transport-Security
	}
}
END
  cat > compose.override.yaml << END
$mark
# Docker Compose adds it to compose.yaml by itself.
services:
  caddy:
    image: caddy:2
    restart: unless-stopped
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - ./Caddyfile:/etc/caddy/Caddyfile:ro
      # The certificates. Without this volume every computer has to trust a new one.
      - caddy-data:/data
    read_only: true
    cap_drop:
      - ALL
    cap_add:
      - NET_BIND_SERVICE
    security_opt:
      - no-new-privileges:true

volumes:
  caddy-data:
END
}

# The addresses that Docker gives to these containers. What reaches Sentinel from
# this machine, or from Caddy, comes from one of them and not from 127.0.0.1.
network() {
  docker network inspect sentinel_default > /dev/null 2>&1 || docker compose up --no-start >&2
  docker network inspect sentinel_default -f '{{range .IPAM.Config}}{{.Subnet}} {{end}}' | sed 's/ *$//; s/ /, /g'
}

# All of it is a function, so that nothing runs when the download is cut off.
main() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --https | --proxy | --name | --dir)
        [ $# -ge 2 ] || stop "$1 needs a value."
        case "$1" in
          --https) choice="$2" ;;
          --proxy) proxy="$2" ;;
          --name) name="$2" ;;
          --dir) dir="$2" ;;
        esac
        shift 2
        ;;
      -h | --help) usage; exit 0 ;;
      *) usage >&2; stop "Not known: $1" ;;
    esac
  done
  case "$choice" in
    '' | proxy | caddy | none) ;;
    *) stop "--https is proxy, caddy or none." ;;
  esac

  command -v curl > /dev/null || stop "This needs curl."
  command -v docker > /dev/null || stop "This needs Docker. Install it first: https://docs.docker.com/engine/install/"
  docker compose version > /dev/null 2>&1 || stop "This needs the Compose plugin of Docker: https://docs.docker.com/compose/install/linux/"
  docker info > /dev/null 2>&1 || stop "Docker does not answer. Is it running, and may you use it? If not, put sudo before sh."

  if [ -z "$dir" ]; then
    if grep -qsx 'name: sentinel' compose.yaml; then
      dir="$PWD"
    else
      home="$HOME"
      [ -z "${SUDO_USER:-}" ] || home="$(getent passwd "$SUDO_USER" | cut -d: -f6)"
      dir="$home/sentinel"
    fi
  fi
  if [ ! -d "$dir" ]; then
    mkdir -p "$dir"
    [ -z "${SUDO_UID:-}" ] || chown "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" "$dir"
  fi
  cd "$dir"
  echo "Sentinel's files are in $PWD"

  # A new password would not open a database that is there already.
  if [ -z "$(setting POSTGRES_PASSWORD)" ] && docker volume inspect sentinel_sentinel-db > /dev/null 2>&1; then
    stop "Sentinel has a database on this machine already, but its password is not in $PWD/.env. Is Sentinel in another folder? Then add --dir and that folder."
  fi

  choose
  if [ "$choice" = caddy ]; then
    if [ -z "$(caddy)" ] && command -v ss > /dev/null; then
      for port in 80 443; do
        used="$(ss -Hltnp "sport = :$port")"
        [ -z "$used" ] || stop "$used
Another program uses port $port on this machine, and Caddy needs it. If that is a web server or a proxy, let it pass Sentinel on: run this again and choose your own proxy."
      done
    fi
    make_room compose.override.yaml Caddyfile
  elif ! ours compose.override.yaml && grep -qs '^  caddy:' compose.override.yaml; then
    make_room compose.override.yaml
  fi

  echo
  [ -e compose.yaml ] || curl -fsSL "$files/compose.yaml" -o compose.yaml || stop "compose.yaml could not be downloaded."
  if [ ! -e .env ]; then
    (umask 077 && curl -fsSL "$files/example.env" -o .env) || stop "The settings could not be downloaded."
    half="$(awk '/^MemTotal:/ { print int($2 / 2048) }' /proc/meminfo)"
    set_setting DB_MEMORY "${half}MB"
  fi
  chmod 600 .env
  if [ -z "$(setting POSTGRES_PASSWORD)" ]; then
    set_setting POSTGRES_PASSWORD "$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
  fi

  # Also when Caddy stays: it reads its file only when it starts.
  old="$(caddy -a)"
  if [ -n "$old" ]; then docker rm -f "$old" > /dev/null; fi
  if [ "$choice" = caddy ]; then
    write_caddy
  else
    if ours compose.override.yaml; then rm compose.override.yaml; fi
    if ours Caddyfile; then rm Caddyfile; fi
  fi

  port="$(setting SENTINEL_PORT)"
  port="${port##*:}"
  port="${port:-3101}"
  case "$choice $proxy" in
    caddy* | "proxy here") set_setting SENTINEL_PORT "127.0.0.1:$port" ;;
    *) set_setting SENTINEL_PORT "$port" ;;
  esac
  case "$choice $proxy" in
    none*) trusted=none ;;
    caddy* | "proxy here" | "proxy docker") trusted="$(network)" ;;
    *) trusted="$proxy" ;;
  esac
  set_setting TRUSTED_PROXIES "$trusted"
  if [ -n "${SUDO_UID:-}" ]; then
    for file in .env compose.yaml compose.override.yaml Caddyfile; do
      [ ! -e "$file" ] || chown "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" "$file"
    done
  fi

  echo "Starting Sentinel. The first time takes a few minutes."
  docker compose up -d --wait --wait-timeout 300 || stop "Sentinel did not start. To see why: cd $PWD && docker compose logs"

  here="$(hostname -I 2> /dev/null | cut -d' ' -f1)"
  here="${here:-this-machine}"
  echo
  case "$choice" in
    caddy)
      tries=0
      until docker compose cp caddy:/data/caddy/pki/authorities/local/root.crt sentinel-ca.crt > /dev/null 2>&1 \
        && curl -fsS --noproxy '*' --cacert sentinel-ca.crt --connect-to "$name:443:127.0.0.1:443" "https://$name/health" > /dev/null 2>&1; do
        tries=$((tries + 1))
        [ "$tries" -lt 20 ] || stop "Sentinel runs, but Caddy does not answer. To see why: cd $PWD && docker compose logs caddy"
        sleep 1
      done
      chmod 644 sentinel-ca.crt
      [ -z "${SUDO_UID:-}" ] || chown "$SUDO_UID:${SUDO_GID:-$SUDO_UID}" sentinel-ca.crt
      echo "Sentinel runs: https://$name"
      if ! getent hosts "$name" > /dev/null; then
        echo
        echo "This machine does not find $name yet. Add the name to your DNS, with the address $here."
      fi
      cat << END

Browsers warn, and agents do not install, until they trust this certificate:
  $PWD/sentinel-ca.crt
Copy it to each computer and server, and there run:
  Windows, as an administrator:  certutil -addstore -f Root sentinel-ca.crt
  Debian, Ubuntu, Proxmox VE:    cp sentinel-ca.crt /usr/local/share/ca-certificates/ && update-ca-certificates
  Red Hat and relatives:         cp sentinel-ca.crt /etc/pki/ca-trust/source/anchors/ && update-ca-trust
On Linux as root, or with sudo before both commands. The file is not secret.
END
      ;;
    proxy)
      case "$proxy" in
        here) to="http://127.0.0.1:$port" ;;
        *) to="http://$here:$port" ;;
      esac
      echo "Sentinel runs. Let your proxy pass a name on to $to"
      echo "and open that name with https. How to, with examples: the Help article"
      echo "\"Running behind a reverse proxy\"."
      if [ "$proxy" != here ]; then
        echo
        echo "Port $port is open to your network. Let only the proxy reach it."
        echo "Mind that ufw does not hold back the ports of Docker."
      fi
      ;;
    none)
      echo "Sentinel runs: http://$here:$port"
      echo
      echo "Nothing is encrypted, and agents cannot be installed. To change that, run this"
      echo "script again and choose 1 or 2."
      ;;
  esac
  echo
  code="$(docker compose exec -T sentinel /usr/bin/sentinel-server setup-code 2> /dev/null | grep '^Setup code: ' || true)"
  if [ -n "$code" ]; then
    printf '%s\n' "$code"
    echo "Sentinel asks for it once, to make your account."
  else
    echo "Your accounts and data are as they were. If you filled in External URL under"
    echo "Admin > Settings, change it to the new address."
  fi
}

main "$@"
