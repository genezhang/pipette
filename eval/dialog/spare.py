"""time-13's lifted condition doesn't change its answer, so the dialog can't show that mistake. Replace it by the next `end` dialog in draw order."""
import json,re
D='/mnt/cargo-sd/pipette-bird/dialogs/split/'
X=json.load(open(D+'dialogs_40.json')); have={x['id'] for x in X}
s=next(x for x in json.load(open(D+'dialogs_draft.json')) if x['kind']=='end' and x['id'] not in have)
q={x['id']:x for x in map(json.loads,open('/mnt/cargo-sd/pipette-bird/newq/practice/questions.jsonl'))}
print(q[s['id']]['dbname'],s['id']); [print(n,t['say'],'|',t['meaning'],t['chances']) for n,t in enumerate(s['steps'],1)]
json.dump(s,open(D+'spare.json','w'),indent=1)
f={'pilot_subs':'check_01.md','pilot_odoo':'check_03.md'}[q[s['id']]['dbname']]
t=open(D+f).read(); i=t.index('\n\n# The dialogs\n\n')
open(D+'check_spare.md','w').write(t[:i]+'\n\n# The dialogs\n\n## %s\n\nFinished question: %s\n\n%s'%(s['id'],q[s['id']]['question'],json.dumps({k:s[k] for k in('id','kind','steps')},indent=1)))
h=open(D+'ans_01.md').read(); h=h[:h.index('# Questions\n')+12]
open(D+'ans_spare.md','w').write(h+'\n## Group 1\n\n'+'\n'.join('- **%s/%d**: %s'%(s['id'],n,t['meaning'].replace('\n',' ')) for n,t in enumerate(s['steps'],1))+'\n')
open(D+'spare_db','w').write(q[s['id']]['dbname'])
