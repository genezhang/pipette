"""Draw practice questions for the 40 dialogs, in a fixed random order, and write one prompt per batch."""
import json,random,collections
D='/mnt/cargo-sd/pipette-bird/dialogs/'; G='/mnt/cargo-sd/pipette-pilot-wt/eval/pilot/definitions/'
Q=[json.loads(l) for l in open('/mnt/cargo-sd/pipette-bird/newq/practice/questions.jsonl')]
user={'sales-07','accounting-07','sales-18'}
ids=sorted(q['id'] for q in Q if q['id'] not in user); random.Random(20261227).shuffle(ids)
q={x['id']:x for x in Q}
# 25% more than needed, because some will be skipped; the first ones that fit are used, in this order
kinds=['add']*26+['parts']*14+['end']*7+['change']*7; random.Random(1).shuffle(kinds)
draw=[{'n':n,'id':i,'kind':k} for n,(i,k) in enumerate(zip(ids,kinds))]
json.dump(draw,open(D+'split/draw.json','w'),indent=0)
by=collections.defaultdict(list)
for d in draw: by[q[d['id']]['dbname']].append(d)
rules=open(D+'split/rules.md').read(); b=0
for db,ds in by.items():
    page=open(G+('odoo.md' if 'odoo' in db else 'subscriptions.md')).read()
    for a in range(0,len(ds),7):
        b+=1; part=ds[a:a+7]
        open(D+'split/batch_%02d.md'%b,'w').write(rules+'\n\n# The company\n\n'+page+'\n\n# The finished questions\n\n'+'\n'.join('## %s (kind: %s)\n\n%s\n'%(d['id'],d['kind'],q[d['id']]['question']) for d in part))
print(b,{k:len(v) for k,v in by.items()},collections.Counter(d['kind'] for d in draw))
