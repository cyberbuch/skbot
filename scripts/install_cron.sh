#!/bin/bash
# Инсталира cron график за автоматичен backup на skbot (SurrealDB export).
# Идемпотентно: повтаряемо изпълнение не дублира записите.
#   всеки ден 03:30  — backup.sh (пази последните 14 dumps в backups/)
#   всеки 1-ви 04:30 — restore_drill.sh (restore в scratch namespace + сравнение)
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
MARK="# skbot-backup"

TMP=$(mktemp)
crontab -l 2>/dev/null | grep -v "$MARK" > "$TMP" || true

cat >> "$TMP" <<EOF
$MARK
30 3 * * * $REPO/scripts/backup.sh >> $REPO/backups/cron.log 2>&1 $MARK-daily
30 4 1 * * $REPO/scripts/restore_drill.sh >> $REPO/backups/cron.log 2>&1 $MARK-drill
EOF

crontab "$TMP"
rm -f "$TMP"
mkdir -p "$REPO/backups"
echo "Cron инсталиран:"
crontab -l | grep "$MARK"
