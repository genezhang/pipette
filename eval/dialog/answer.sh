#!/bin/bash
# answer.sh NAME PROMPT_FILE DBNAME: one blind session that answers questions with SQL. It sees its own folder and ./q, no project instructions, notes or MCP servers.
D=/mnt/cargo-sd/pipette-bird/dialogs; W=/mnt/cargo-sd/wh/$1; mkdir -p "$W/work" $D/logs $D/cfg/$1; cp $D/bin/q "$W/q"; echo "$3" > "$W/dbname"
k=${3#pilot_}; [ $k = subs ] && k=subscriptions; G=/mnt/cargo-sd/pipette-pilot-wt/eval/pilot; cp $G/definitions/$k.md "$W/definitions.md"; cp $G/descriptions/$k.md "$W/description.md"
P=$(realpath "$2"); cd "$W" || exit 1
eval "$(grep -E '^[[:space:]]*(export[[:space:]]+)?CLAUDE_CODE_OAUTH_TOKEN=' ~/.bashrc | tail -1)"; export CLAUDE_CODE_OAUTH_TOKEN
env -u CLAUDECODE -u CLAUDE_CODE_ENTRYPOINT CLAUDE_CONFIG_DIR=$D/cfg/$1 timeout ${ROLE_TIMEOUT:-2400} claude -p --safe-mode --strict-mcp-config --no-session-persistence \
  --tools "Read,Write,Edit,Bash" --allowedTools "Read(./**)" "Write(./**)" "Edit(./**)" "Bash(./q:*)" --model claude-sonnet-5-6 --output-format json < "$P" > $D/logs/$1.json 2> $D/logs/$1.err
echo "$1 exit $? $(ls "$W"/answers.json 2>&1 | tail -1) min $(python3 -I -c "import json,sys;d=json.load(open(sys.argv[1]));print(round(d['duration_ms']/60000,1),'error' if d.get('is_error') else 'ok','denied',len(d.get('permission_denials') or []))" $D/logs/$1.json 2>&1 | tail -1)"
