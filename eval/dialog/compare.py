"""Run both writers' queries for every step, compare them, and compare the last step of plain dialogs with the checked answer."""
import json,subprocess,csv,io,re,sys,os,collections,concurrent.futures as cf
from decimal import Decimal,InvalidOperation
D='/mnt/cargo-sd/pipette-bird/dialogs/'
q={x['id']:x for x in map(json.loads,open('/mnt/cargo-sd/pipette-bird/newq/practice/questions.jsonl'))}
X=json.load(open(D+'split/dialogs_40.json')); A={1:{},2:{}}
for l in open(D+'split/ans_jobs.txt'):
    n=l.split()[0]
    for x in json.load(open('/mnt/cargo-sd/wh/%s/answers.json'%n)): A[int(n[-1])][x['key']]=x
# The correction from 500 to 400 changed no row, so it could not show a mistake: it is 800 now.
for d in X:
    if d['id']=='subscriptions-25':
        for f in ('say','meaning'): d['steps'][-1][f]=d['steps'][-1][f].replace('400 credits','800 credits')
for w in A: A[w]['subscriptions-25/5']['sql']=A[w]['subscriptions-25/5']['sql'].replace('> 400','> 800')
def run(db,sql):
    e=dict(os.environ,PGOPTIONS='-c default_transaction_read_only=on -c statement_timeout=60s')
    p=subprocess.run(['psql','-X','-q','--csv','-P','null=\\N','-h','/mnt/cargo-sd/wh/pdb','-p','54337','-U','mover','-d',db,'-v','ON_ERROR_STOP=1','-c',sql.strip().rstrip(';')],capture_output=True,text=True,env=e)
    if p.returncode: return None,p.stderr[:200]
    r=list(csv.reader(io.StringIO(p.stdout))); return r[0],r[1:]
def norm(v):
    if v in('\\N',None): return None
    s=str(v).strip()
    m=re.fullmatch(r'(\d{4}-\d\d)-01( 00:00:00(\+00)?)?',s)
    if m: return m.group(1)
    try: return Decimal(s)
    except InvalidOperation: return s.lower()
def close(a,b):
    a,b=norm(a),norm(b)
    if a==b: return True
    if a is None or b is None: return (a or 0)==0==(b or 0) if not isinstance(a,str) and not isinstance(b,str) else False
    if isinstance(a,Decimal) and isinstance(b,Decimal): return abs(a-b)<=max(Decimal('0.0051'),abs(b)*Decimal('0.000001')) 
    return False
def same(r1,r2):
    """Every column of the narrower answer has a partner in the other one with equal values, rows matched in sorted order of that column set."""
    if r1 is None or r2 is None: return 'error'
    if len(r1)!=len(r2): return 'rows %d/%d'%(len(r1),len(r2))
    if not r1: return 'same'
    if len(r1[0])>len(r2[0]): r1,r2=r2,r1
    k=lambda v:(lambda n:(0,'') if n is None else (1,'%020.2f'%n) if isinstance(n,Decimal) else (2,n))(norm(v))
    used=[]
    for c in range(len(r1[0])):
        c1=sorted((x[c] for x in r1),key=k); hit=[d for d in range(len(r2[0])) if d not in used and all(close(a,b) for a,b in zip(c1,sorted((x[d] for x in r2),key=k)))]
        if not hit: return 'column %d'%(c+1)
        used.append(hit[0])
    a=sorted(([norm(v) for v in x] for x in r1),key=lambda x:[k(v) for v in x]); b=sorted(([norm(x[d]) for d in used] for x in r2),key=lambda x:[k(v) for v in x])
    return 'same' if all(close(u,v) for x,y in zip(a,b) for u,v in zip(x,y)) else 'pairing'
if __name__=='__main__':
    keys=[(x,n) for x in X for n in range(1,len(x['steps'])+1)]
    def one(t):
        x,n=t; k='%s/%d'%(x['id'],n); db=q[x['id']]['dbname']; r=[run(db,A[w][k]['sql']) if k in A[w] else (None,'missing') for w in(1,2)]
        v=same(*[y[1] if y[0] else None for y in r]); g=None
        if x['kind'] in('add','parts') and n==len(x['steps']): g=[same(y[1],q[x['id']]['gold_rows']) if y[0] else 'error' for y in r]
        return k,x['kind'],v,g,r
    with cf.ThreadPoolExecutor(3) as ex: R=list(ex.map(one,keys))
    print(len(R),collections.Counter(v.split()[0] for _,_,v,_,_ in R)); print('gold',collections.Counter(tuple(y=='same' for y in g) for *_,g,_ in R if g))
    json.dump({k:dict(kind=kd,verdict=v,gold=g,r1=r[0],r2=r[1]) for k,kd,v,g,r in R},open(D+'split/compared.json','w'))
    for k,kd,v,g,r in R:
        if v!='same' or (g and g!=['same','same']): print(k,kd,v,g,[len(y[1]) if y[0] else y[1][:100] for y in r])
    nt=[(k,w,A[w][k]['note']) for w in(1,2) for k in A[w] if A[w][k].get('note')]; print('notes',len(nt))
