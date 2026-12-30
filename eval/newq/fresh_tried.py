#!/usr/bin/env python3
"""FRESH.md: two warnings tried on saved answers and not built. Which answers would each flag, and how did those end?

  python3 newq/fresh_tried.py RUNS
"""
import collections, glob, json, os, re, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from fresh_test import kind,rows,REAL
B = sys.argv[1] + '/'  # the folder that holds fresh/, newq/, pilot/ and full1228/
F = B + 'fresh/'; R=F+'results/'
Q=rows(F+'questions.jsonl')
D={}
for l in('sql','pip'):
    f,k,n=(rows(R+f'{l}_{s}_r1/{x}.jsonl') for s,x in(('first','records'),('look','both'),('note','both')))
    for i in Q: D[l,i]=(f[i],k[i],n.get(i))
def K(l,i): 
    f,k,n=D[l,i]; return kind(Q[i],f),kind(Q[i],k),kind(Q[i],n) if n else None


# 1. A column of numbers that is never positive.
num=lambda v: v is not None and re.fullmatch(r'-?\d+(\.\d+)?',str(v))
def neg(rr):
    if not rr: return False
    for j in range(len(rr[0])):
        v=[float(x[j]) for x in rr if num(x[j])]
        if v and all(num(x[j]) or x[j] is None for x in rr) and max(v)<=0 and min(v)<0: return True
    return False
c=collections.Counter(); w=[]
for l,i in D:
    r=D[l,i][2] or D[l,i][1]; k=K(l,i)[2] or K(l,i)[1]
    if neg(r['turns'][-1].get('rows')): c['fresh',l,k]+=1; w.append((l,i,k))
P=rows(B + 'pilot/questions/pilot.jsonl'); seen=set()
for f in glob.glob(B+'newq/practice/v1_r*/both.jsonl')+glob.glob(B+'newq/practice/v2/*/both.jsonl')+glob.glob(B+'full1228/**/both.jsonl',recursive=True)+glob.glob(B+'pilot/results/*/records.jsonl'):
    for r in map(json.loads,open(f)):
        if r.get('id') in P and r.get('turns') and 'rows' in r['turns'][-1]:
            q=P[r['id']]; q.setdefault('money',[]); q.setdefault('ordered',False)
            try: k=kind(q,r)
            except KeyError: continue
            c['practice','all',k]+=1
            if neg(r['turns'][-1]['rows']): c['practice','neg',k]+=1
print('never positive:', w); print(sorted(c.items()))


# 2. A scalar(...) that does not name the outer row, beside others that do.
def scalars(p):
    out=[]
    for m in re.finditer(r'scalar\(',p):
        d=0
        for j in range(m.end()-1,len(p)):
            d+=(p[j]=='(')-(p[j]==')')
            if not d: break
        out.append(p[m.end():j])
    return out
def odd(p):
    s=scalars(p)
    link=lambda x: bool(re.search(r'\b(\w+)\.\w+ = (\w+)\.\w+',x))
    k=[link(x) for x in s if '| filter' in x]
    return len(k)>1 and any(k) and not all(k)
c=collections.Counter()
P=rows(B + 'pilot/questions/pilot.jsonl')
for l,i in D:
    if l=='pip':
        r=D[l,i][2] or D[l,i][1]; q=r['turns'][-1].get('query') or ''
        if odd(q): c['fresh',K(l,i)[2] or K(l,i)[1]]+=1
for f in glob.glob(B + 'full1228/**/*.jsonl',recursive=True)+glob.glob(B + 'newq/practice/v2/**/*.jsonl',recursive=True):
    for r in map(json.loads,open(f)):
        if r.get('id') in P: P[r['id']].setdefault('money',[])
        if r.get('turns') and r.get('id') in P and odd(r['turns'][-1].get('query') or ''): c['practice',kind(P[r['id']],r)]+=1
print('scalar without the outer row:', sorted(c.items()))
