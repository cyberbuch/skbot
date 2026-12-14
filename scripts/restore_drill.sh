#!/bin/bash
# Restore drill (P8): backup the live DB, restore it into a scratch namespace,
# compare record counts, then drop the scratch namespace. Proves backups are restorable.
set -euo pipefail

cd "$(dirname "$0")/.."
URL="${SURREAL_URL:-http://127.0.0.1:8001}"
NS="${SURREAL_NS:-skpos}"
DB="${SURREAL_DB:-skpos}"
U="${SURREAL_USER:-root}"
P="${SURREAL_PASS:-root}"
DRILL_NS="skpos_drill"
DRILL_DB="skpos"

./scripts/backup.sh
DUMP=$(ls -1t backups/skpos-*.surql | head -1)
echo "Using dump: $DUMP"

echo "--- preparing scratch namespace $DRILL_NS/$DRILL_DB"
# SurrealDB 4.x /import needs the namespace/database to exist; drop any leftover first.
curl -fsS -u "$U:$P" -H "Accept: application/json" -X POST "$URL/sql" \
  --data-binary "REMOVE NAMESPACE IF EXISTS $DRILL_NS;" > /dev/null
curl -fsS -u "$U:$P" -H "Accept: application/json" -X POST "$URL/sql" \
  --data-binary "DEFINE NAMESPACE IF NOT EXISTS $DRILL_NS; USE NS $DRILL_NS; DEFINE DATABASE IF NOT EXISTS $DRILL_DB;" > /dev/null

echo "--- importing into $DRILL_NS/$DRILL_DB"
curl -fsS -u "$U:$P" -H "surreal-ns: $DRILL_NS" -H "surreal-db: $DRILL_DB" \
  -H "Content-Type: application/json" -H "Accept: application/json" -X POST "$URL/import" --data-binary "@$DUMP" > /dev/null

sql() { # sql <ns> <db> <query>
  curl -fsS -u "$U:$P" -H "surreal-ns: $1" -H "surreal-db: $2" \
    -H "Accept: application/json" -H "Content-Type: application/json" \
    -X POST "$URL/sql" --data-binary "$3"
}

count() { # count <ns> <db> <table>
  sql "$1" "$2" "SELECT count() FROM $3 GROUP ALL" | python3 -c "import sys,json; d=json.load(sys.stdin); print(d[0]['result'][0]['count'])"
}

FAIL=0
for T in user company sale purchase product customer supplier stock audit session; do
  A=$(count "$NS" "$DB" "$T" 2>/dev/null || echo "?")
  B=$(count "$DRILL_NS" "$DRILL_DB" "$T" 2>/dev/null || echo "?")
  if [ "$A" = "$B" ]; then
    echo "OK   $T: $A"
  else
    echo "DIFF $T: live=$A drill=$B"
    FAIL=1
  fi
done

echo "--- dropping scratch namespace $DRILL_NS"
curl -fsS -u "$U:$P" -H "Accept: application/json" -X POST "$URL/sql" \
  --data-binary "REMOVE NAMESPACE IF EXISTS $DRILL_NS;" > /dev/null || true

if [ "$FAIL" = "0" ]; then
  echo "RESTORE DRILL PASSED"
else
  echo "RESTORE DRILL FAILED" >&2
  exit 1
fi
