#!/bin/bash
# audit.sh: run the sessions audit.py has dealt, five at a time, with the brief the first answers were made with. Prints counts, never a closing remark:
# it can give a question away.
N=${NEWQ_DIR:?}; W=${NEWQ_SESSIONS:?}
one(){ for try in 1 2; do [ -s $W/$1/answers.jsonl ] && break; $N/bin/role.sh $1 $N/briefs/answer.md > $N/logs/$1.sum 2>&1; done
  echo "$1: $(tail -1 $N/logs/$1.sum), $(wc -l < $W/$1/answers.jsonl) of $(wc -l < $W/$1/questions.jsonl) answered"; }
export -f one; export N W
ls $W | grep -E '^x[12]_[0-9]+$' | xargs -P 5 -I{} bash -c 'one {}'
