#!/bin/sh
# Before each start of the service, as root: only root may read which machine
# this is, and the agent is not root. Each time, because a machine can be copied
# with the agent in it. The folder is root's, so that nothing the agent puts
# there can lead root to another file.
set -e
dir=/run/sentinel-agent
install -d -m 0750 -o root -g sentinel-agent "$dir"
rm -f "$dir/machine-uuid"
# In a container it is the number of the server below, which is another host.
if ! systemd-detect-virt --quiet --container && [ -r /sys/class/dmi/id/product_uuid ]; then
  install -m 0640 -o root -g sentinel-agent /dev/null "$dir/machine-uuid"
  cat /sys/class/dmi/id/product_uuid > "$dir/machine-uuid"
fi
