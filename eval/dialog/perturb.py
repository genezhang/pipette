import json,sys,collections
from decimal import Decimal
sys.path[:0]=['/mnt/cargo-sd/pipette-dlg-wt/eval/dialog']
from score_dialogs import verdict,loose
X=json.load(open('/mnt/cargo-sd/pipette-bird/dialogs/run/dialogs.json')); T=collections.defaultdict(collections.Counter); odd=[]
def t(name,d,n,rows,want=None):
    v=verdict(d,dict(outcome='answered',step=n,rows=rows)); T[name][v]+=1
    if want and v not in want: odd.append((name,d['id'],n,v))
num=lambda v:isinstance(loose(v),Decimal) and v is not None and loose(v)!=0
for d in X:
    L=len(d['steps'])
    for n,s in enumerate(d['steps'],1):
        base=s['ref']['final'] if n==L else s['ref']['need'][0]
        if not base: print('empty reference',d['id'],n); continue
        t('reference',d,n,base,['right'])
        if n<L and s['ref']['ask']: t('only what is asked',d,n,s['ref']['ask'][0],['right','form'])
        if n>1: t('answer of the step before',d,n,d['steps'][n-2]['ref']['rows'],['silent'])
        if len(base)>1: t('a row lost',d,n,base[1:],['silent'])
        t('a row twice',d,n,base+[base[0]],['silent'])
        j=next((j for j in range(len(base[0])-1,-1,-1) if num(base[0][j])),None)
        if j is not None:
            r=[list(x) for x in base]; r[0][j]=str(loose(r[0][j])*Decimal('1.03')+(1 if abs(loose(r[0][j]))<40 else 0)); t('one figure off',d,n,r,['silent'])
        if len(base)>1:
            r=[list(x) for x in base]; r[0][-1],r[1][-1]=r[1][-1],r[0][-1]
            if r[0][-1]!=r[1][-1] and len(base[0])>1: t('two values swapped',d,n,r,['silent'])
for k,v in T.items(): print('%-28s'%k,dict(v))
print(odd)
for i,c in (('sales-11',1),('sales-04',4)):
    d=next(x for x in X if x['id']==i); s=d['steps'][c-1]['ref']; b=s.get('final') or s['need'][0]; print(i,c,verdict(d,dict(outcome='answered',step=c,rows=[r for r in b if any(num(v) for v in r)])))
d=next(x for x in X if x['id']=='subscriptions-02'); b=d['steps'][0]['ref']['need'][0]; print('month form',verdict(d,dict(outcome='answered',step=1,rows=[[r[0][:7],r[1]] for r in b])))
d=next(x for x in X if x['id']=='sales-05'); b=d['steps'][0]['ref']['need'][0]; print('fraction',verdict(d,dict(outcome='answered',step=1,rows=[[r[0],r[1],str(Decimal(r[2])/100)] for r in b])))
print('ordered',[(x['id'],x['kind']) for x in X if x['steps'][-1]['ref']['ordered'] and x['kind'] in('end','change')])
