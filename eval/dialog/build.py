"""Put the 40 dialogs, the user's three and the reference answers into the runner's form."""
import json,re,sys
D='/mnt/cargo-sd/pipette-bird/dialogs/'; sys.path[:0]=[D+'bin','/mnt/cargo-sd/pipette-dlg-wt/eval/dialog']
from score_ask import ASK,DROP
from score_dialogs import loose,rows_match,covers,verdict,same_rows
from compare import A,X
q={x['id']:x for x in map(json.loads,open('/mnt/cargo-sd/pipette-bird/newq/practice/questions.jsonl'))}
C=json.load(open(D+'split/compared.json')); S={'pilot_odoo':'schema_odoo.json','pilot_subs':'schema_subscriptions.json'}
nul=lambda R:[[None if v=='\\N' else v for v in r] for r in R]
def core(a,b):
    a,b=nul(a),nul(b)
    if not a or len(a)!=len(b): return a
    la,lb=[[loose(v) for v in r] for r in a],[[loose(v) for v in r] for r in b]
    keep=[i for i in range(len(a[0])) if any(rows_match([[r[i]] for r in la],[[r[j]] for r in lb]) for j in range(len(b[0])))]
    return [[r[i] for i in keep] for r in a]
bad=0
for d in X:
    k=q[d['id']]; d.update(dbname=k['dbname'],schema=S[k['dbname']]); plain=d['kind'] in('add','parts')
    for n,s in enumerate(d['steps'],1):
        key='%s/%d'%(d['id'],n); c=C[key]; r1,r2=nul(c['r1'][1]),nul(c['r2'][1])
        s['ref']=dict(sql=A[1][key]['sql'],columns=c['r1'][0],rows=r1,need=[])
        use=r1 if not DROP.get(key) else [[v for v,h in zip(r,c['r1'][0]) if h not in DROP[key]] for r in r1]
        s['ref']['need']=[core(use,r2)]+([] if len(r1)==len(r2) else [core(r2,use)])
        s['ref']['ask']=[[[r[c['r1'][0].index(h)] for h in ASK[key]] for r in r1]] if key in ASK else []
        if n==len(d['steps']):
            s['ref'].update(final=k['gold_rows'] if plain else core(r1,r2),ordered=bool(k['ordered']) if plain else bool(re.search(r'first|sorted|rank',s['say'])) and same_rows(core(r1,r2),core(r2,r1),True))
            if plain: s['meaning']=k['question']
    for w in('r1','r2'):
        for n in range(1,len(d['steps'])+1):
            v=verdict(d,dict(outcome='answered',step=n,rows=nul(C['%s/%d'%(d['id'],n)][w][1])))
            if v!='right': bad+=1; print('writer',w,d['id'],n,v)
    m=[len(s['ref']['need'][0][0]) if s['ref']['need'][0] else 0 for s in d['steps']]
    if min(m)<1: print('no core column',d['id'],m)
json.dump(X,open(D+'run/dialogs.json','w'),indent=1,ensure_ascii=False)
t=open(D+'user_dialogs_20261227.md').read(); U=[]
for i,p in zip(('sales-07','accounting-07','sales-18'),re.split(r'\n## Dialog \d\n',t)[1:]):
    st=re.findall(r'^\d+\. (.+?)\s*$',p.split('**Your steps:**')[1],re.M); U.append(dict(id=i,kind='user',dbname='pilot_odoo',schema=S['pilot_odoo'],steps=[{'say':x,'meaning':''} for x in st]))
json.dump(U,open(D+'run/dialogs_user.json','w'),indent=1,ensure_ascii=False); print('user steps',[len(u['steps']) for u in U],'writers scored wrong',bad,'dialogs',len(X))
# a wrong answer must not pass: each step scored with the answer of the step before
n=p=0
for d in X:
    for i in range(1,len(d['steps'])):
        n+=1; p+=verdict(d,dict(outcome='answered',step=i+1,rows=d['steps'][i-1]['ref']['rows']))=='right'
print('previous step\'s answer passes',p,'of',n)
