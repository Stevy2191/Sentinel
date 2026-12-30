#!/usr/bin/env bash
# Waits until the tests of a commit on main have ended, and fails when one did.
# The job "publish" of .github/workflows/v2-image.yml uses it.
#
#   GH_REPO=owner/name ./scripts/wait-for-tests.sh COMMIT [MINUTES]
#
# v2.yml has to have run. v2-agent.yml counts when it ran: it only does when the
# agent changed. v2-setup.yml does not count, since it tries the image that is
# published already. Needs gh, signed in, with the right to read actions.
set -euo pipefail

commit="$1"
end=$((SECONDS + ${2:-60} * 60))

# The last run of a workflow for this commit: "completed success", or nothing.
run() {
  gh api "repos/$GH_REPO/actions/workflows/$1/runs?head_sha=$commit&event=push&per_page=1" \
    --jq '.workflow_runs[] | "\(.status) \(.conclusion) \(.html_url)"'
}

while :; do
  waiting=""
  for workflow in v2.yml v2-agent.yml; do
    # GitHub not answering once is no reason to give up.
    if ! found="$(run "$workflow")"; then
      waiting+=" $workflow"
      continue
    fi
    read -r status conclusion url <<< "$found" || true
    if [ -z "$found" ]; then
      [ "$workflow" != v2.yml ] || waiting+=" $workflow"
    elif [ "$status" != completed ]; then
      waiting+=" $workflow"
    elif [ "$conclusion" != success ]; then
      echo "::error::Not published: the tests ended with \"$conclusion\", see $url. Was it the test and not the change? Run its failed jobs again, then this job."
      exit 1
    fi
  done
  [ -n "$waiting" ] || { echo "All tests passed."; exit 0; }
  [ "$SECONDS" -lt "$end" ] || { echo "::error::Not published: still waiting for$waiting."; exit 1; }
  echo "Waiting for$waiting"
  sleep "${WAIT_SECONDS:-30}"
done
