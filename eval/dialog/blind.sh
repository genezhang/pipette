#!/bin/bash
# blind.sh NAME PROMPT_FILE [MODEL]: one blind session without tools. It sees the prompt only: no project instructions, notes, files or MCP servers.
D=/mnt/cargo-sd/pipette-bird/dialogs; W=/mnt/cargo-sd/wh/dlg_$1; mkdir -p "$W" $D/logs $D/cfg/$1; P=$(realpath "$2"); cd "$W" || exit 1
eval "$(grep -E '^[[:space:]]*(export[[:space:]]+)?CLAUDE_CODE_OAUTH_TOKEN=' ~/.bashrc | tail -1)"; export CLAUDE_CODE_OAUTH_TOKEN
env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT CLAUDE_CONFIG_DIR=$D/cfg/$1 timeout ${ROLE_TIMEOUT:-600} claude -p --safe-mode --strict-mcp-config --no-session-persistence \
  --tools "" --model "${3:-claude-sonnet-5-6}" --output-format json < "$P" > $D/logs/$1.json 2> $D/logs/$1.err
echo "$1 exit $?"; python3 -I - $D/logs/$1.json $D/split/$1.md <<'PY'
import json,sys
try: d=json.load(open(sys.argv[1]))
except Exception as e: print('no result',e); sys.exit(1)
open(sys.argv[2],'w').write(d.get('result') or ''); print('error' if d.get('is_error') else 'ok','turns',d.get('num_turns'),'min',round(d.get('duration_ms',0)/60000,1),'models',list(d.get('modelUsage',{})))
PY
