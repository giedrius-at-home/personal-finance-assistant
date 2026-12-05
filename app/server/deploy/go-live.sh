#!/usr/bin/env bash
# Makes the staged build (stage.sh) live through dev's one root command.
# Used by deploy-here.sh and the CI deploy job.
set -euo pipefail

if [ -x /usr/local/sbin/this-is-giedrius-deploy ]; then
  sudo /usr/local/sbin/this-is-giedrius-deploy
else
  # The server still has its names from when this was the finance
  # repository: rename-from-finance.sh has not been run as root yet. Its
  # deploy command installs and restarts `finance-server`.
  echo "old server names: run app/server/deploy/rename-from-finance.sh as root once" >&2
  mv /home/dev/deploy/this-is-giedrius-server /home/dev/deploy/finance-server
  sudo /usr/local/sbin/finance-deploy
fi
