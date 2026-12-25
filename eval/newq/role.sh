#!/bin/bash
# role.sh NAME PROMPT_FILE [MODEL]: one blind session. It sees only $NEWQ_SESSIONS/NAME (a path that names no project) and the database through ./q,
# and no project instructions, notes or MCP servers. Needs a login for claude in the environment.
N=${NEWQ_DIR:?}; D=${NEWQ_SESSIONS:?}/$1; mkdir -p "$D" $N/logs $N/cfg/$1; cp $N/bin/q "$D/q"
P=$(realpath "$2"); cd "$D" || exit 1
env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT CLAUDE_CONFIG_DIR=$N/cfg/$1 timeout ${ROLE_TIMEOUT:-3000} claude -p --safe-mode --strict-mcp-config --no-session-persistence \
  --tools "Read,Write,Edit,Bash" --allowedTools "Read(./**)" "Write(./**)" "Edit(./**)" "Bash(./q:*)" --model "${3:-claude-sonnet-5-6}" --output-format json < "$P" > $N/logs/$1.json 2> $N/logs/$1.err
echo "exit $?"; python3 -I - $N/logs/$1.json <<'PY'
import json,sys
try: d=json.load(open(sys.argv[1]))
except Exception as e: print('no result',e); sys.exit(1)
u=d.get('usage',{}); print('error' if d.get('is_error') else 'ok','turns',d.get('num_turns'),'min',round(d.get('duration_ms',0)/60000,1),'out',u.get('output_tokens'),'cache read',u.get('cache_read_input_tokens'),'denied',len(d.get('permission_denials') or []))
PY
