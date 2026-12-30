import json, re, subprocess, time, urllib.request, urllib.error, os
os.chdir('/root/lab/gwejh-code')
cfg = open('/root/.config/opencode/opencode.jsonc').read()
import sys
PROVIDER = sys.argv[1] if len(sys.argv)>1 else 'zai-free'
m = re.search(r'"'+re.escape(PROVIDER)+r'": \{.*?"baseURL": "([^"]+)".*?"apiKey": "([^"]+)"', cfg, re.S)
base, key = m.group(1), m.group(2)
MODEL = sys.argv[2] if len(sys.argv)>2 else 'glm-4.7-flash'
outdir = 'benchmark/results-20261227-model2'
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
        time.sleep(6.5)
        body = json.dumps({'model':MODEL,'messages':messages,'temperature':0}).encode()
        req = urllib.request.Request(base.rstrip('/')+'/chat/completions', data=body,
            headers={'Authorization':'Bearer '+key,'Content-Type':'application/json'})
        t0=time.time()
        try:
            with urllib.request.urlopen(req, timeout=180) as r:
                resp = json.load(r)
        except Exception as e:
            detail = ''
            if isinstance(e, urllib.error.HTTPError):
                try: detail = e.read()[:300].decode('utf-8','replace')
                except Exception: pass
            print(task, lang, attempt, 'API_ERROR', e, detail, flush=True)
            results.append({'task':task,'lang':lang,'attempt':attempt,'passed':False,'error':str(e),'detail':detail})
            subprocess.run(['python3','benchmark/trial.py','interrupt',task,lang,'api_error','--log',log,'--trial',trial,'--attempt',str(attempt),'--model',MODEL])
            break
        secs = round(time.time()-t0,2)
        usage = resp.get('usage') or {}
        msg = resp['choices'][0]['message']
        raw = msg.get('content') or ''
        reasoning = msg.get('reasoning_content') or msg.get('reasoning') or ''
        code = re.sub(r'^```[a-z]*\n|```$','',raw.strip(),flags=re.M).strip()+'\n'
        ext = 'gw' if lang=='gw' else 'py'
        fn = f'{outdir}/{task}-{lang}-attempt{attempt}.{ext}'
        open(fn,'w').write(code)
        if reasoning: open(f'{outdir}/{task}-{lang}-attempt{attempt}.reasoning.txt','w').write(reasoning)
        inp, out = usage.get('prompt_tokens'), usage.get('completion_tokens')
        ctd = usage.get('completion_tokens_details') or {}
        rec = {'task':task,'lang':lang,'attempt':attempt,'input':inp,'output':out,
               'total':usage.get('total_tokens'),'reasoning_tokens':ctd.get('reasoning_tokens'),
               'usage_raw':usage,'finish_reason':resp['choices'][0].get('finish_reason'),
               'message_keys':list(msg.keys()),'raw_content_chars':len(raw),
               'reasoning_chars':len(reasoning),'code_bytes':len(code.encode()),
               'prompt_chars':len(prompt),'seconds':secs}
        if not inp or not out:
            print(task, lang, attempt, 'NO_USAGE', usage, flush=True)
            rec['passed']=False; rec['error']='missing_usage'; results.append(rec)
            subprocess.run(['python3','benchmark/trial.py','interrupt',task,lang,'usage_missing','--log',log,'--trial',trial,'--attempt',str(attempt),'--model',MODEL])
            break
        p = subprocess.run(['python3','benchmark/trial.py','submit',task,fn,'--reviewed','--guide','mini',
            '--log',log,'--trial',trial,'--attempt',str(attempt),'--model',MODEL,
            '--tokens',str(inp),str(out),'--model-seconds',str(secs)],
            capture_output=True, text=True)
        diag = (p.stdout+p.stderr).strip()
        ok = p.returncode==0
        rec['passed']=ok; rec['diag']=diag[:500]
        print(task, lang, attempt, 'PASS' if ok else 'FAIL', inp, out,
              'reasoning_tokens=',ctd.get('reasoning_tokens'),'code_bytes=',rec['code_bytes'], secs, diag[:200], flush=True)
        results.append(rec)
        if ok:
            passed=True; break
        messages.append({'role':'assistant','content':code})
        messages.append({'role':'user','content':'Tests failed. Diagnostics: '+diag[:500]+'\nFix it. Only code, without Markdown.'})
    print('=>',task,lang,'PASSED' if passed else 'FAILED/INTERRUPTED', flush=True)
    json.dump(results, open(outdir+'/raw-summary.json','w'), indent=1)
print(subprocess.run(['python3','benchmark/usage.py','--plan',outdir+'/plan.tsv',log], capture_output=True, text=True).stdout)
print(subprocess.run(['python3','benchmark/usage.py',log], capture_output=True, text=True).stdout)
