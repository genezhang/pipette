#!/bin/bash
# one more round of ledger and stock questions, then the duplicate check for the new pairs
N=${NEWQ_DIR:?}; W=${NEWQ_SESSIONS:?}; T=$(dirname "$0")/twins.py
for b in 12 13 14; do $N/bin/write_rest.sh $b ledger stock > $N/logs/batch_$b.txt 2>&1 & done; wait
for b in 12 13 14; do echo "== $b"; /usr/bin/grep -E "adapted|verdicts|agree|kept|settled" $N/logs/batch_$b.txt; done
rm -rf $W/tw2; mkdir -p $W/tw2; python3 $T pairs --closed $N/closed --session $W/tw2 || exit 1
split -n l/3 -d -a 1 $W/tw2/pairs.jsonl $W/tw2/part_
for i in 0 1 2; do d=$W/tw2_$i; mkdir -p $d; rm -f $d/verdicts.jsonl; mv $W/tw2/part_$i $d/pairs.jsonl; n=$(/usr/bin/wc -l < $d/pairs.jsonl)
  (cat $N/briefs/twins.md; echo; echo "The file has $n pairs; verdicts.jsonl must have $n lines.") > $N/logs/tw2_$i.md
  ( for t in 1 2; do $N/bin/role.sh tw2_$i $N/logs/tw2_$i.md > $N/logs/tw2_$i.sum 2>&1; [ "$(cat $d/verdicts.jsonl 2>/dev/null | /usr/bin/wc -l)" = $n ] && break; done ) & done; wait
cat $W/tw2_[0-2]/verdicts.jsonl > $W/tw2/verdicts.jsonl; python3 $T drop --closed $N/closed --session $W/tw2
