#!/bin/bash
# Restore a .surql dump into SurrealDB.
# Usage: ./scripts/restore.sh <file.surql> [namespace] [database]
# WARNING: importing into the live namespace overwrites/merges records — prefer the drill script first.
set -euo pipefail

F="${1:?Usage: restore.sh <file.surql> [namespace] [database]}"
URL="${SURREAL_URL:-http://127.0.0.1:8001}"
NS="${2:-${SURREAL_NS:-skpos}}"
DB="${3:-${SURREAL_DB:-skpos}}"
U="${SURREAL_USER:-root}"
P="${SURREAL_PASS:-root}"

[ -f "$F" ] || { echo "File not found: $F" >&2; exit 1; }

echo "Importing $F into ns=$NS db=$DB ..."
curl -fsS -u "$U:$P" \
  -H "surreal-ns: $NS" -H "surreal-db: $DB" \
  -H "Content-Type: application/json" -H "Accept: application/json" \
  -X POST "$URL/import" --data-binary "@$F"

echo "Restore complete."
