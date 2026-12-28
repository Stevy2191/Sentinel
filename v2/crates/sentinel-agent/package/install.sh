#!/bin/sh
# Installs the Sentinel agent on Linux. Sentinel shows the whole command:
#   curl -fsS https://sentinel.example.org/install.sh | sudo sh -s -- --token snta_...
# Run it again to update the agent; then it needs no token.
set -eu

server='@SERVER@'
token=''
proxy=''
state=/var/lib/sentinel-agent

stop() {
  echo "$1" >&2
  exit 1
}

usage() {
  echo "sh install.sh [--token TOKEN] [--server ADDRESS] [--proxy ADDRESS]"
}

get() {
  if command -v curl > /dev/null; then
    curl -fsS ${proxy:+--proxy "$proxy"} -o "$2" "$1"
  elif command -v wget > /dev/null; then
    if [ -n "$proxy" ]; then
      https_proxy="$proxy" wget -q -O "$2" "$1"
    else
      wget -q -O "$2" "$1"
    fi
  else
    stop "This needs curl or wget."
  fi
}

# All of it is a function, so that nothing runs when the download is cut off.
main() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --token | --server | --proxy)
        [ $# -ge 2 ] || stop "$1 needs a value."
        case "$1" in
          --token) token="$2" ;;
          --server) server="${2%/}" ;;
          --proxy) proxy="$2" ;;
        esac
        shift 2
        ;;
      -h | --help) usage; exit 0 ;;
      *) usage >&2; stop "Not known: $1" ;;
    esac
  done

  [ "$(uname -s)" = Linux ] || stop "This installer is for Linux."
  [ "$(id -u)" = 0 ] || stop "This needs root: put sudo before sh."
  [ -d /run/systemd/system ] || stop "The agent needs systemd, which does not run here. Sentinel can watch this host with ping, ports or SNMP instead."
  [ -n "$server" ] || stop "Say where Sentinel is: --server https://sentinel.example.org"
  case "$server" in
    https://* | http://127.0.0.1* | http://localhost*) ;;
    *) stop "The agent only speaks https, and $server is not. See the Help article \"Running behind a reverse proxy\", then use --server https://..." ;;
  esac
  if [ -z "$token" ] && [ ! -e "$state/server.key" ]; then
    stop "This needs an install token. Copy the whole command from Sentinel: Hosts, Add host, Server."
  fi
  case "$(uname -m)" in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) stop "There is no agent for $(uname -m). Sentinel can watch this host with ping, ports or SNMP instead." ;;
  esac
  if command -v dpkg > /dev/null && [ -e /var/lib/dpkg/status ]; then
    kind=deb
  elif command -v rpm > /dev/null && command -v dnf > /dev/null || command -v zypper > /dev/null; then
    kind=rpm
  else
    kind=tar.gz
  fi

  file="sentinel-agent_$arch.$kind"
  dir="$(mktemp -d)"
  trap 'rm -rf "$dir"' EXIT
  echo "Downloading the agent from $server"
  get "$server/agent/$file" "$dir/$file" || stop "The agent could not be downloaded from $server."
  get "$server/agent/sha256.txt" "$dir/sha256.txt" || stop "The agent could not be downloaded from $server."
  (cd "$dir" && grep " $file\$" sha256.txt | sha256sum -c - > /dev/null) || stop "The download is damaged. Try again."

  if grep -qsx 'ExecStart=/usr/local/bin/sentinel-agent' /etc/systemd/system/sentinel-agent.service; then
    echo "The agent of Sentinel 1 is here too. It keeps running, and is called sentinel-v1-agent from now on."
  fi
  echo "Installing it"
  case "$kind" in
    deb) dpkg -i "$dir/$file" > "$dir/log" 2>&1 || { cat "$dir/log" >&2; stop "The package could not be installed."; } ;;
    rpm) rpm -U --replacepkgs --oldpackage "$dir/$file" || stop "The package could not be installed." ;;
    tar.gz)
      tar -xzf "$dir/$file" -C "$dir"
      sh "$dir/before-install.sh"
      # A running program cannot be written to, only replaced.
      install -m 0755 "$dir/sentinel-agent" /usr/bin/sentinel-agent.new
      mv /usr/bin/sentinel-agent.new /usr/bin/sentinel-agent
      install -D -m 0755 "$dir/which-machine.sh" /usr/libexec/sentinel-agent/which-machine
      install -D -m 0644 "$dir/sentinel-agent.service" /etc/systemd/system/sentinel-agent.service
      install -D -m 0644 "$dir/sysusers.conf" /etc/sysusers.d/sentinel-agent.conf
      sh "$dir/after-install.sh"
      ;;
  esac

  # By its place: another program with this name may come first.
  agent=/usr/bin/sentinel-agent
  "$agent" setup --server "$server" ${token:+--token "$token"} ${proxy:+--proxy "$proxy"}
  systemctl enable --quiet sentinel-agent.service
  systemctl restart sentinel-agent.service
  echo
  result=0
  "$agent" status --wait 30 || result=$?
  # 3: it waits for approval, which is no mistake.
  [ "$result" = 3 ] && result=0
  # Root may have no sudo.
  echo "Look again any time with: ${SUDO_USER:+sudo }sentinel-agent status"
  exit "$result"
}

main "$@"
