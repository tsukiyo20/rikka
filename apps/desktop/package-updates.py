"""Create only the public metadata needed by the native NSH updater."""
import base64
import json
import os
import pathlib
import sys
import urllib.parse

url = os.environ['ORVYN_UPDATE_URL']
key = os.environ['ORVYN_UPDATE_PUBLIC_KEY']
source = urllib.parse.urlsplit(url)
if source.scheme != 'https' or not source.hostname or source.username or source.password:
    raise SystemExit('Expected a public HTTPS manifest URL')
if len(base64.b64decode(key, validate=True)) != 32:
    raise SystemExit('Expected a base64 NSH public key')
info = dict(id='dev.orvyn.desktop', name='Orvyn', version=sys.argv[1])
for root in sys.argv[2:]:
    directory = pathlib.Path(root) / 'nsh'
    (directory / 'assets').mkdir(parents=True, exist_ok=True)
    (directory / 'app.json').write_text(json.dumps(info))
    config = dict(info, url=url, publicKey=key)
    (directory / 'assets' / 'nsh-updater.json').write_text(json.dumps(config))
