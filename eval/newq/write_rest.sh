#!/bin/bash
# write_rest.sh BATCH: write one of the batches 2 to 11 and take it through the chain
N=${NEWQ_DIR:?}; W=${NEWQ_SESSIONS:?}; b=$1; shift
for a in "$@"; do mkdir -p $W/w${b}_$a; cp $W/describe/description.md $W/w${b}_$a/
  if [ $a = stock ]; then sed "s/{ROLE}/$(sed -n "$((b-3))p" $N/briefs/roles.txt)/" $N/briefs/stock2.md > $N/logs/stock_$b.md; p=$N/logs/stock_$b.md; else p=$N/briefs/adapt.md; fi
  ( for try in 1 2; do $N/bin/role.sh w${b}_$a $p > $N/logs/w${b}_$a.sum 2>&1; [ -s $W/w${b}_$a/questions.jsonl ] && break; done ) &
done; wait
for a in "$@"; do echo "-- w${b}_$a: $(tail -1 $N/logs/w${b}_$a.sum)"; done
$N/bin/chain.sh $b "$@"
