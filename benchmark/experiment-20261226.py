#!/usr/bin/env python3
import json, re, subprocess, sys, time, urllib.request, urllib.error, os, random, statistics
from pathlib import Path

ROOT = Path('/root/lab/gwejh-code')
OUT = ROOT / 'benchmark' / 'results-20261226'
OUT.mkdir(exist_ok=True)

def parse_jsonc(text):
    out=[]; i=0; instr=False; esc=False
    while i < len(text):
        c=text[i]
        if instr:
            out.append(c)
            if esc: esc=False
            elif c=='\\': esc=True
            elif c=='"': instr=False
            i+=1; continue
        if c=='"': instr=True; out.append(c); i+=1; continue
        if c=='/' and i+1<len(text) and text[i+1]=='/':
            while i<len(text) and text[i]!='\n': i+=1
            continue
        if c=='/' and i+1<len(text) and text[i+1]=='*':
            i+=2
            while i+1<len(text) and not (text[i]=='*' and text[i+1]=='/'): i+=1
            i+=2; continue
        out.append(c); i+=1
    s=''.join(out)
    s=re.sub(r',(\s*[}\]])', r'\1', s)
    return json.loads(s)

cfg=parse_jsonc(Path('/root/.config/opencode/opencode.jsonc').read_text())
providers=cfg.get('provider') or cfg.get('providers') or {}
# structure may be under another key; search recursively for the explabs provider
def find_provider(o, name):
    if isinstance(o,dict):
        if name in o and isinstance(o[name],dict) and 'settings' in o[name]:
            return o[name]
        for v in o.values():
            r=find_provider(v,name)
            if r: return r
    if isinstance(o,list):
        for v in o:
            r=find_provider(v,name)
            if r: return r
    return None

CANDIDATES=[('explabs','gpt-6-luna:free'),('anoman',None),('nara','mistral-medium-free'),('explabs','deepseek-flash-latest:free')]
chosen=None
for pname,mid in CANDIDATES:
    p=find_provider(cfg,pname)
    if not p: continue
    models=p.get('models') or {}
    if mid is None:
        mid=next(iter(models),None)
    if mid and mid in models:
        chosen=(pname,p,mid); break
if not chosen:
    print('provider not found'); sys.exit(1)
pname,prov,model_id=chosen
base=prov['settings']['baseURL'].rstrip('/')
key=prov['settings'].get('apiKey') or prov['settings'].get('api_key') or ''
print(f'provider={pname} model={model_id} base={base} has_key={bool(key)}')

guide=subprocess.run(['./gw','guide'],cwd=ROOT,capture_output=True,text=True).stdout.strip()

TASKS={
 'shopping':'shopping(price, quantity, discount): Unit price times quantity, minus a fixed discount once.',
 'remaining':'remaining(bill, installments): Subtract all payments in the installments array from the bill; may be negative.',
 'status':'status(stock): For non-negative stock, return the text `out` if 0, `low` if 1-4, otherwise `ok`.',
 'income':'income(changes): Sum only the positive values in the changes array.',
 'peak':'peak(changes): Starting balance 0; return the highest balance including the starting balance after processing the changes array in order.',
}
LANGS={
 'gw':('Gwejh Code','gw',''),
 'py':('Python without type annotations','py','Do not use type annotations.'),
 'py_typed':('Python with type annotations','py','Use complete type annotations on parameters and the result.'),
 'go':('Go','go',''),
}

def call(messages):
    body=json.dumps({'model':model_id,'messages':messages,'temperature':0,'max_tokens':800}).encode()
    req=urllib.request.Request(base+'/chat/completions',data=body,headers={'Content-Type':'application/json','Authorization':'Bearer '+key})
    t0=time.time()
    try:
        with urllib.request.urlopen(req,timeout=120) as r:
            data=json.loads(r.read())
    except urllib.error.HTTPError as e:
        return None, time.time()-t0, f'HTTP {e.code}: '+e.read().decode(errors='replace')[:500]
    except Exception as e:
        return None, time.time()-t0, str(e)
    return data, time.time()-t0, None

def extract(text):
    m=re.search(r'```[a-zA-Z]*\n(.*?)```',text,re.S)
    return (m.group(1) if m else text).strip()+'\n'

# test the connection first
data,dt,err=call([{'role':'user','content':'Reply only: ok'}])
print('connection test:', 'ok' if data else err, 'usage=', (data or {}).get('usage'))
if not data:
    # try the next candidate once
    sys.exit(2)

sessions=[]
order=[(t,l) for t in TASKS for l in LANGS]
random.Random(20261226).shuffle(order)
raw=[]
for task,lang in order:
    lname,ext,extra=LANGS[lang]
    prompt=(f'Write one {lname} function for the following contract. Return only the function code and required standard library imports, without a caller or package declaration. {extra}\n'
            f'All numbers are integers; arrays are non-empty.\nContract: {TASKS[task]}')
    if lang=='gw':
        prompt=guide+'\n\n'+prompt
    messages=[{'role':'user','content':prompt}]
    total_in=total_out=0; attempts=0; passed=False; first_fail=None; t_start=time.time(); usage_missing=False
    for attempt in range(1,4):
        attempts=attempt
        data,dt,err=call(messages)
        if not data:
            raw.append({'lang':lang,'task':task,'trial':'1','attempt':attempt,'error':err,'passed':False})
            if first_fail is None: first_fail=True
            break
        usage=data.get('usage') or {}
        pin=usage.get('prompt_tokens', usage.get('input_tokens'))
        pout=usage.get('completion_tokens', usage.get('output_tokens'))
        if pin is None or pout is None: usage_missing=True
        else: total_in+=pin; total_out+=pout
        text=data['choices'][0]['message'].get('content') or ''
        code=extract(text)
        f=OUT/f'{task}-{lang}-attempt{attempt}.{ext}'
        f.write_text(code)
        t0=time.time()
        r=subprocess.run(['python3','benchmark/bench.py','--test',task,str(f)],cwd=ROOT,capture_output=True,text=True,timeout=120)
        test_dt=time.time()-t0
        ok=(r.returncode==0)
        diag=(r.stdout+r.stderr).strip()[-1500:]
        raw.append({'lang':lang,'task':task,'trial':'1','attempt':attempt,'input_tokens':pin,'output_tokens':pout,'seconds':round(dt+test_dt,3),'passed':ok,'diagnostic':diag,'code_file':f.name})
        print(task,lang,'attempt',attempt,'passed' if ok else 'failed','in',pin,'out',pout,flush=True)
        if attempt==1: first_fail=not ok
        if ok:
            passed=True; break
        messages.append({'role':'assistant','content':text})
        messages.append({'role':'user','content':f'That code failed the tests. Diagnostics:\n{diag}\nFix it. Return only the complete function code and required imports.'})
    sessions.append({'task':task,'lang':lang,'total_input':total_in,'total_output':total_out,'total':total_in+total_out,'attempts':attempts,'passed':passed,'first_fail':first_fail,'seconds':round(time.time()-t_start,2),'usage_missing':usage_missing})

(OUT/'raw.json').write_text(json.dumps({'provider':pname,'model':model_id,'guide_chars':len(guide),'sessions':sessions,'attempts':raw},indent=2,ensure_ascii=False))
with open(OUT/'usage.jsonl','w') as fh:
    for a in raw:
        if a.get('input_tokens') is not None:
            fh.write(json.dumps({k:a[k] for k in ('lang','task','trial','input_tokens','output_tokens','seconds','passed')})+'\n')
print('\n=== SUMMARY ===')
for lang in LANGS:
    ss=[s for s in sessions if s['lang']==lang]
    ok=[s for s in ss if s['passed']]
    print(lang,'passed',len(ok),'/',len(ss),'first_fail',sum(1 for s in ss if s['first_fail']),'total_tokens_all',sum(s['total'] for s in ss),'median_passed',statistics.median([s['total'] for s in ok]) if ok else None,'total_attempts',sum(s['attempts'] for s in ss))
print(json.dumps(sessions,indent=1))
