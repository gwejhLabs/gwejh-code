import json, re, subprocess, time, urllib.request, os, sys
os.chdir('/root/lab/gwejh-code')
cfg = open('/root/.config/opencode/opencode.jsonc').read()
m = re.search(r'"explabs": \{.*?"baseURL": "([^"]+)".*?"apiKey": "([^"]+)"', cfg, re.S)
base, key = m.group(1), m.group(2)
MODEL = 'deepseek-flash-latest:free'
outdir = 'benchmark/results-20261227'
os.makedirs(outdir, exist_ok=True)
log = outdir + '/runs.jsonl'
if os.path.exists(log): os.remove(log)
plan = subprocess.check_output(['python3','benchmark/trial.py','plan'], text=True).strip().splitlines()
open(outdir+'/plan.tsv','w').write('\n'.join(plan)+'\n')
results = []
for line in plan:
    trial, task, lang = line.split('\t')
    prompt = subprocess.check_output(['python3','benchmark/trial.py','prompt',task,lang,'--guide','mini'], text=True)
    messages = [{'role':'user','content':prompt}]
    passed = False
    for attempt in (1,2,3):
        body = json.dumps({'model':MODEL,'messages':messages,'temperature':0}).encode()
        req = urllib.request.Request(base.rstrip('/')+'/chat/completions', data=body,
            headers={'Authorization':'Bearer '+key,'Content-Type':'application/json'})
        t0=time.time()
        try:
            with urllib.request.urlopen(req, timeout=120) as r:
                resp = json.load(r)
        except Exception as e:
            print(task, lang, attempt, 'API_ERROR', e, flush=True)
            subprocess.run(['python3','benchmark/trial.py','interrupt',task,lang,'api_error','--log',log,'--trial',trial,'--model',MODEL])
            break
        secs = round(time.time()-t0,2)
        usage = resp.get('usage') or {}
        code = resp['choices'][0]['message']['content'] or ''
        code = re.sub(r'^```[a-z]*\n|```$','',code.strip(),flags=re.M).strip()+'\n'
        ext = 'gw' if lang=='gw' else 'py'
        fn = f'{outdir}/{task}-{lang}-attempt{attempt}.{ext}'
        open(fn,'w').write(code)
        inp, out = usage.get('prompt_tokens'), usage.get('completion_tokens')
        if not inp or not out:
            print(task, lang, attempt, 'NO_USAGE', usage, flush=True)
            subprocess.run(['python3','benchmark/trial.py','interrupt',task,lang,'missing_usage','--log',log,'--trial',trial,'--model',MODEL])
            break
        p = subprocess.run(['python3','benchmark/trial.py','submit',task,fn,'--reviewed','--guide','mini',
            '--log',log,'--trial',trial,'--attempt',str(attempt),'--model',MODEL,
            '--tokens',str(inp),str(out),'--model-seconds',str(secs)],
            capture_output=True, text=True)
        diag = (p.stdout+p.stderr).strip()
        ok = p.returncode==0
        print(task, lang, attempt, 'PASS' if ok else 'FAIL', inp, out, secs, diag[:200], flush=True)
        results.append({'task':task,'lang':lang,'attempt':attempt,'passed':ok,'input':inp,'output':out,'seconds':secs})
        if ok:
            passed=True; break
        messages.append({'role':'assistant','content':code})
        messages.append({'role':'user','content':'Tests failed. Diagnostics: '+diag[:500]+'\nFix it. Only code, without Markdown.'})
    print('=>',task,lang,'PASSED' if passed else 'FAILED/INTERRUPTED', flush=True)
json.dump(results, open(outdir+'/raw-summary.json','w'), indent=1)
print(subprocess.run(['python3','benchmark/usage.py','--plan',outdir+'/plan.tsv',log], capture_output=True, text=True).stdout)
print(subprocess.run(['python3','benchmark/usage.py',log], capture_output=True, text=True).stdout)
