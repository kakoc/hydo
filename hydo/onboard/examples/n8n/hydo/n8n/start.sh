#!/bin/sh
# The n8n service's command, in the n8n image as the user node: on the first start, import the
# credential and the two workflows of the test and publish the workflows (n8n's command line
# changes only the database, and `n8n start` activates the published workflows); then start n8n.
set -e
M=/home/node/.n8n/hydo-imported
if [ ! -f "$M" ]; then
  n8n import:credentials --input=/hydo-n8n/credentials.json
  n8n import:workflow --input=/hydo-n8n/workflows.json
  n8n publish:workflow --id=hydoSync00000001
  n8n publish:workflow --id=hydoAsync0000001
  : > "$M"
fi
exec n8n start
