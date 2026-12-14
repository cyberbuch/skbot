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

# SurrealDB 4.x /import requires `OPTION IMPORT;` as the first statement.
# Dumps exported by 4.x already contain it; older 2.x dumps get it prepended.
SRC="$F"
if ! grep -qm1 'OPTION IMPORT' "$F"; then
    TMP="$(mktemp)"
    { echo "OPTION IMPORT;"; cat "$F"; } > "$TMP"
    SRC="$TMP"
    trap 'rm -f "$TMP"' EXIT
fi

# SurrealDB 4.x /import requires the target namespace/database to exist beforehand.
curl -fsS -u "$U:$P" -H "Accept: application/json" -X POST "$URL/sql" \
  --data-binary "DEFINE NAMESPACE IF NOT EXISTS $NS; USE NS $NS; DEFINE DATABASE IF NOT EXISTS $DB;" > /dev/null

echo "Importing $F into ns=$NS db=$DB ..."
curl -fsS -u "$U:$P" \
  -H "surreal-ns: $NS" -H "surreal-db: $DB" \
  -H "Content-Type: text/plain" -H "Accept: application/json" \
  -X POST "$URL/import" --data-binary "@$SRC"

echo "Restore complete."
