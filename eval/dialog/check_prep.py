"""Take the first 20 add, 10 parts, 5 end and 5 change dialogs in draw order, and write the checkers' prompts."""
import json
D='/mnt/cargo-sd/pipette-bird/dialogs/split/'; G='/mnt/cargo-sd/pipette-pilot-wt/eval/pilot/definitions/'
q={x['id']:x for x in map(json.loads,open('/mnt/cargo-sd/pipette-bird/newq/practice/questions.jsonl'))}
need={'add':20,'parts':10,'end':5,'change':5}; pick=[]
for x in json.load(open(D+'dialogs_draft.json')):
    if 'steps' in x and need[x['kind']]>0: need[x['kind']]-=1; pick.append(x)
assert not any(need.values()); json.dump(pick,open(D+'dialogs_40.json','w'),indent=1)
task='''# Checking dialogs

Someone took finished questions apart into dialogs, following the rules below. Check each dialog on its own. Report only real problems, not matters of taste.

1. **Same question?** For `add` and `parts`: do the steps together say what the finished question says, with no condition lost, added or changed? Is the last `meaning` the finished question?
2. **Right kind?** For `parts`: are there at least two results that don't build on each other? For `end`: does a step lift a condition? For `change`: does a late step correct an early one?
3. **`meaning` right?** Reading only the steps up to there, is `meaning` what a sensible colleague would understand, with every condition that holds and none that doesn't?
4. **One clear reading?** Could a sensible colleague understand a step in another way that gives a different result?
5. **`chances` right?**

Answer only with a JSON array, one object per dialog in the order given: `{"id": "...", "ok": true}` or
`{"id": "...", "ok": false, "problems": [{"step": 2, "check": 3, "what": "...", "fix": "the corrected say or meaning, in full"}]}`

# The rules they followed

'''
rules=open(D+'rules.md').read(); b=0
for sub in (True,False):
    xs=[x for x in pick if (q[x['id']]['dbname']=='pilot_subs')==sub]
    for a in range(0,len(xs),7):
        b+=1; page=open(G+('subscriptions.md' if sub else 'odoo.md')).read()
        open(D+'check_%02d.md'%b,'w').write(task+rules+'\n\n# The company\n\n'+page+'\n\n# The dialogs\n\n'+'\n\n'.join('## %s\n\nFinished question: %s\n\n%s'%(x['id'],q[x['id']]['question'],json.dumps({k:x[k] for k in('id','kind','steps')},indent=1)) for x in xs[a:a+7]))
print(b,len(pick))
