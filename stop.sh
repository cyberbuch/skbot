#!/bin/bash
# Stop SK POS dev processes (dx serve + SurrealDB) started from this project.

pkill -f "target/debug/skbot" 2>/dev/null
pkill -f "target/dx/skbot" 2>/dev/null
pkill -f "dx serve" 2>/dev/null
pkill -f "surreal start.*skbot_data.db" 2>/dev/null

echo "SK POS stopped."
