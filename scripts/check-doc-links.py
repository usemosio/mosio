#!/usr/bin/env python3
"""Check that every relative `](path)` link in the repository's Markdown files points at a file that exists.

Usage: python3 scripts/check-doc-links.py   (from anywhere in the repository; exits 1 and lists the dead links)
"""
import re,subprocess,os,sys
os.chdir(subprocess.check_output(['git','rev-parse','--show-toplevel'],text=True).strip())
files=subprocess.check_output(['git','ls-files','-co','--exclude-standard','*.md'],text=True).split('\n')
bad=0
for f in filter(None,files):
    txt=open(f,encoding='utf-8',errors='replace').read()
    txt=re.sub(r'```.*?```','',txt,flags=re.S)
    txt=re.sub(r'`[^`\n]*`','',txt)
    for m in re.finditer(r'\]\(([^)\s]+)(?:\s+"[^"]*")?\)',txt):
        u=m.group(1)
        if re.match(r'^(https?:|mailto:|#|<)',u): continue
        p=u.split('#')[0]
        if not p: continue
        t=os.path.normpath(os.path.join(os.path.dirname(f),p)) if not p.startswith('/') else p[1:]
        if not os.path.exists(t):
            print(f"{f}: {u}"); bad+=1
print("broken:",bad); sys.exit(1 if bad else 0)
