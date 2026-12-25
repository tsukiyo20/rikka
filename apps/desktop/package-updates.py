"""Create only the public metadata needed by the native NSH updater."""
import base64
import json
import os
import pathlib
import sys
import re
import urllib.parse

url = os.getenv('RIKKA_UPDATE_URL')
repo = os.getenv('RIKKA_UPDATE_REPO')
mirror = (os.getenv('RIKKA_MIRROR_URL') or '').rstrip('/')
if bool(url) == bool(repo):
    raise SystemExit('Set exactly one of RIKKA_UPDATE_REPO or RIKKA_UPDATE_URL')
channels = {}
if repo:
    if not re.fullmatch(r'[A-Za-z0-9-]+/[A-Za-z0-9_.-]+', repo) or repo.split('/')[1] in ('.', '..'):
        raise SystemExit('Expected owner/repository')
    base = mirror or f'https://raw.githubusercontent.com/{repo}/rikka-updates'
    url = f'{base}/stable/latest.json'
    channels['beta'] = f'{base}/beta/latest.json'

key = os.environ['RIKKA_UPDATE_PUBLIC_KEY']
source = urllib.parse.urlsplit(url)
if source.scheme != 'https' or not source.hostname or source.username or source.password:
    raise SystemExit('Expected a public HTTPS manifest URL')
if len(base64.b64decode(key, validate=True)) != 32:
    raise SystemExit('Expected a base64 NSH public key')
info = dict(id='com.rikka.app', name='Rikka', version=sys.argv[1])
for root in sys.argv[2:]:
    directory = pathlib.Path(root) / 'nsh'
    (directory / 'assets').mkdir(parents=True, exist_ok=True)
    (directory / 'app.json').write_text(json.dumps(info))
    config = dict(info, url=url, publicKey=key)
    if channels:
        config['channels'] = channels
    (directory / 'assets' / 'nsh-updater.json').write_text(json.dumps(config))
