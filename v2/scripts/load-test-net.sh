#!/usr/bin/env bash
# Two networks that exist only on this machine, for load tests that scan
# (docs/dev/load-test.md). Nothing in them can reach a real network: there is
# no route out. Needs root and iproute2; Linux only.
#
#   sudo ./scripts/load-test-net.sh up
#   sudo ip netns exec lt-app ...     # the server, seeding and reports
#   sudo ip netns exec lt-net ...     # the simulated switches
#   sudo ./scripts/load-test-net.sh down
#
# In 10.20.0.0/16 there are 4,096 devices that answer a ping (10.20.0.0/20;
# the upper half of them says nothing else, like computers with a firewall)
# and room for switches (10.20.240.0/21). All other addresses are silent.
set -euo pipefail

down() {
  ip netns del lt-app 2>/dev/null || true
  ip netns del lt-net 2>/dev/null || true
}

up() {
  down
  ip netns add lt-app
  ip netns add lt-net
  ip -n lt-app link add wire type veth peer name wire netns lt-net
  for n in lt-app lt-net; do
    ip -n "$n" link set lo up
    ip -n "$n" link set wire up
  done
  ip -n lt-app address add 10.99.0.1/30 dev wire
  ip -n lt-net address add 10.99.0.2/30 dev wire
  ip -n lt-app route add 10.20.0.0/16 via 10.99.0.2
  ip -n lt-net route add local 10.20.0.0/20 dev lo
  ip -n lt-net route add local 10.20.240.0/21 dev lo
  ip -n lt-net route add blackhole 10.20.0.0/16
  # Linux answers only 1,000 pings a second.
  ip netns exec lt-net sh -c 'echo 0 > /proc/sys/net/ipv4/icmp_ratelimit
    [ ! -w /proc/sys/net/ipv4/icmp_msgs_per_sec ] || echo 100000 > /proc/sys/net/ipv4/icmp_msgs_per_sec'
  ip netns exec lt-net iptables -A INPUT -d 10.20.8.0/21 ! -p icmp -j DROP
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  *) sed -n '2,15s/^# \{0,1\}//p' "$0"; exit 2 ;;
esac
