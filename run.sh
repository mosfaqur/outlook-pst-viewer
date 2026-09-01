#!/usr/bin/env bash
set -e

PORT=${1:-8000}
HOST="0.0.0.0"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

echo "================================================="
echo " Starting Outlook PST Web Viewer on http://${HOST}:${PORT}"
echo "================================================="

python3 -m uvicorn app:app --host "${HOST}" --port "${PORT}"
