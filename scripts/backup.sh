#!/bin/bash
# Backup the SurrealDB database (namespace/db skpos) to a timestamped .surql dump.
# Uses the HTTP API of the running SurrealDB (container skbot-surreal-1 publishes 127.0.0.1:8001).
set -euo pipefail

URL="${SURREAL_URL:-http://127.0.0.1:8001}"
NS="${SURREAL_NS:-skpos}"
DB="${SURREAL_DB:-skpos}"
U="${SURREAL_USER:-root}"
P="${SURREAL_PASS:-root}"

OUT_DIR="$(cd "$(dirname "$0")/.." && pwd)/backups"
mkdir -p "$OUT_DIR"
F="$OUT_DIR/skpos-$(date +%Y%m%d-%H%M%S).surql"

curl -fsS -u "$U:$P" \
  -H "surreal-ns: $NS" -H "surreal-db: $DB" \
  -H "Accept: text/plain" \
  "$URL/export" -o "$F"

echo "Backup written: $F ($(du -h "$F" | cut -f1))"

# Keep only the last 14 backups
ls -1t "$OUT_DIR"/skpos-*.surql 2>/dev/null | tail -n +15 | xargs -r rm --
