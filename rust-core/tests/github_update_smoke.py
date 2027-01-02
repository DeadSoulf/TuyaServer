#!/usr/bin/python3
"""Synthetic release assets and genuine verifier, no network or live services."""
import importlib.util,json,os,pathlib,subprocess,sys,tempfile,hashlib,shutil
root=pathlib.Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('fetcher',root/'deploy/github-update-fetch.py')
f=importlib.util.module_from_spec(spec);spec.loader.exec_module(f)
assert f.allowed_url('https://release-assets.githubusercontent.com/asset')
for bad in ['http://github.com/','https://evil.example/','https://github.com@evil.example/','https://github.com:8443/']:
    assert not f.allowed_url(bad)
binary=pathlib.Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory(prefix='github-update-smoke-') as td:
    td=pathlib.Path(td);home=td/'home';home.mkdir(mode=0o700)
    base=home/'.local/share/tuyaserver-web-update';base.mkdir(parents=True,mode=0o700)
    deployed=home/'.local/share/tuyaserver-rust-production';deployed.mkdir(mode=0o700)
    shutil.copy(binary,deployed/'tuyaserver-core')
    (home/'tuyaserver/data').mkdir(parents=True)
    os.environ['HOME']=str(home)
    os.umask(0o077)
    key=td/'private.pem';other=td/'local.pem'
    for k,p in [(key,base/'github-trusted.key'),(other,base/'trusted.key')]:
        subprocess.run(['openssl','genpkey','-algorithm','ED25519','-out',str(k)],check=True)
        p.write_bytes(subprocess.check_output(['openssl','pkey','-in',str(k),'-pubout','-outform','DER'])[-32:])
    arch=os.uname().machine
    name='tuyaserver-linux-'+arch+'.tar.gz'
    payload=b'synthetic package not executable'
    manifest=json.dumps(dict(version='999.0.0',commit='a'*40,architecture=arch,schema=22,bytes=len(payload),sha256=hashlib.sha256(payload).hexdigest())).encode()
    mf=td/'manifest';mf.write_bytes(manifest)
    sig=subprocess.check_output(['openssl','pkeyutl','-sign','-rawin','-inkey',str(key),'-in',str(mf)])
    assets={name:payload,name+'.manifest.json':manifest,name+'.manifest.sig':sig}
    listing=[dict(tag_name='v1000.0.0',draft=True,prerelease=False,assets=[]),dict(tag_name='v1000.0.0',draft=False,prerelease=True,assets=[]),dict(tag_name='v999.0.0',draft=False,prerelease=False,assets=[dict(name=k,state='uploaded',size=len(v)) for k,v in assets.items()])]
    def get(url,p,limit):
        data=json.dumps(listing).encode() if url==f.API else assets[url.rsplit('/',1)[1]]
        assert len(data)<=limit
        p.write_bytes(data);return len(data)
    # No trust means no network access.
    pk=base/'github-trusted.key';saved=pk.read_bytes();pk.unlink()
    assert f.stage('user',get)=='trust_not_configured';pk.write_bytes(saved)
    # Invalid signature and wrong digest never publish.
    assets[name+'.manifest.sig']=bytes(64)
    try:f.stage('user',get);raise AssertionError('bad signature accepted')
    except subprocess.CalledProcessError:pass
    assert not (base/'stage').exists()
    assets[name+'.manifest.sig']=sig
    assets[name]=b'!'*len(payload)
    try:f.stage('user',get);raise AssertionError('bad digest accepted')
    except ValueError:pass
    assert not (base/'stage').exists()
    assets[name]=payload
    assert f.stage('user',get)=='ready 999.0.0'
    assert (base/'status').read_text()=='ready\n'
    assert (base/'stage/package.tar.gz').read_bytes()==payload
    assert not (home/'tuyaserver/data/web-update.request').exists()
    assert subprocess.check_output([str(binary),'verify-web-release',str(base/'stage'),str(base/'trusted.key')],text=True).startswith('999.0.0 ')
    assert f.stage('user',get)=='candidate_already_ready_or_pending'
    print('PASS: no trust, stable selection, invalid signature/digest, verified stage, separate trust, no automatic install, no replacement')
    # New checker fetches only metadata even when an older package is locally staged.
    calls=[]
    def traced(url,p,limit):
        calls.append(url);return get(url,p,limit)
    assert f.discover('user',traced)=='available 999.0.0'
    assert len(calls)==3 and not any(url.endswith('.tar.gz') for url in calls)
    assert json.loads(json.loads((base/'offer.json').read_text())['manifest'])['version']=='999.0.0'
    dest=base/'download';dest.mkdir(mode=0o700)
    token='999.0.0 '+'a'*40+' '+hashlib.sha256(payload).hexdigest()
    assert f.download_confirmed('user',dest,token,traced)=='downloaded 999.0.0'
    assert (dest/'package.tar.gz').read_bytes()==payload
    assert not (home/'tuyaserver/data/web-update.request').exists()
    print('PASS: genuine Core verification of on-demand metadata and archive after exact confirmation')
