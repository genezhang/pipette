#!/bin/bash
# chain.sh BATCH AREA...: check, answer, compare and settle one batch. Prints counts, never a question.
N=${NEWQ_DIR:?}; W=${NEWQ_SESSIONS:?}; b=$1; shift; K=${K:-2}
C="python3 $(dirname "$0")/collect.py"; O="--batch $b --closed $N/closed --db $W/db:54341:awdw:newq_reader"
docs(){ mkdir -p $1; cp $W/describe/description.md $W/define/definitions.md $1/; }
line(){ echo "-- $1: $(tail -1 $N/logs/$1.sum)"; }     # never the closing remark: it can give a question away
w=(); for a in "$@"; do w+=("$a=$W/w${b}_$a"); done
c=(); s=(); for i in $(seq $K); do docs $W/c${b}_$i; docs $W/a${b}_$i; c+=($W/c${b}_$i); s+=($W/a${b}_$i); done; docs $W/s$b
$C to-check $O --writers "${w[@]}" --checkers "${c[@]}" || exit 1
for i in $(seq $K); do $N/bin/role.sh c${b}_$i $N/briefs/check.md > $N/logs/c${b}_$i.sum 2>&1 & done; wait
for i in $(seq $K); do line c${b}_$i; done
$C to-answer $O --checkers "${c[@]}" --answerers "${s[@]}" || exit 1
for i in $(seq $K); do $N/bin/role.sh a${b}_$i $N/briefs/answer.md > $N/logs/a${b}_$i.sum 2>&1 & done; wait
for i in $(seq $K); do line a${b}_$i; done
$C compare $O --checkers "${c[@]}" --answerers "${s[@]}" --settler $W/s$b || exit 1
[ -s $W/s$b/differ.jsonl ] && { $N/bin/role.sh s$b $N/briefs/settle.md > $N/logs/s$b.sum 2>&1; line s$b; }
$C finish $O --settler $W/s$b
