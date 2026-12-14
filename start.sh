#!/bin/bash
set -e

echo "--- SK POS Startup ---"

trap "kill 0" EXIT

echo "1. Starting SurrealDB..."
if ! command -v surreal &> /dev/null; then
    echo "Error: surreal command not found. Please install SurrealDB."
    exit 1
fi

# The Rust SDK (surrealdb 4.x) needs a SurrealDB server 3.0+.
SURREAL_MAJOR="$(surreal version 2>/dev/null | grep -oE '[0-9]+' | head -1)"
if [ -n "$SURREAL_MAJOR" ] && [ "$SURREAL_MAJOR" -lt 3 ]; then
    echo "Error: SurrealDB 3.0+ required (found: $(surreal version)). Run: surreal upgrade"
    exit 1
fi

surreal start --log info --user root --pass root --bind 127.0.0.1:8000 surrealkv://skbot_data.db &

echo "Waiting for SurrealDB to initialize..."
for i in {1..30}; do
    if curl -s http://127.0.0.1:8000/health > /dev/null; then
        echo "SurrealDB is ready."
        break
    fi
    if [ $i -eq 30 ]; then
        echo "Error: SurrealDB failed to start."
        exit 1
    fi
    sleep 1
done

# Migrations and the default admin seed run automatically at server start (db::init).

echo "2. Starting Dioxus (dx serve)..."
if ! command -v dx &> /dev/null; then
    echo "Error: dx command not found. Please install Dioxus CLI."
    exit 1
fi

dx serve
