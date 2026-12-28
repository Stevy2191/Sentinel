#!/usr/bin/env bash
# Starts a Samba share and S3 storage for the tests of copies elsewhere
# (crates/sentinel-offsite), and prints what to set. `stop` removes them.
set -euo pipefail
docker rm -f sentinel-test-smb sentinel-test-s3 >/dev/null 2>&1 || true
[ "${1:-}" = stop ] && exit 0
docker run -d --name sentinel-test-smb -p 127.0.0.1:1445:445 dperson/samba:latest \
  -u "backup;only-for-tests" -s "backups;/share;yes;no;no;backup" -p >/dev/null
docker run -d --name sentinel-test-s3 -p 127.0.0.1:1900:8080 --entrypoint sh rclone/rclone:1 -c \
  'mkdir -p /data/backups && exec rclone serve s3 --addr :8080 --auth-key backup,only-for-tests /data' >/dev/null
for port in 1445 1900; do
  for _ in $(seq 100); do
    (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null && break
    sleep 0.2
  done
done
echo "SENTINEL_TEST_SMB=127.0.0.1:1445"
echo "SENTINEL_TEST_S3=http://127.0.0.1:1900"
