#!/usr/bin/env python3
"""Fixture-only user updater tests. Real services, trust keys and database are never touched."""
import io, os, pathlib, subprocess, tarfile, tempfile
ROOT=pathlib.Path(__file__).resolve().parent
source=(ROOT/'web-update-user.sh').read_text()
assert 'export PATH=/usr/bin:/bin' in source
assert '[[ $EUID != 0 ]] || exit 2' in source
# Mock only in the test's private copy; no overrides in the production worker.
source=source.replace('export PATH=/usr/bin:/bin','export PATH="$FIXTURE_BIN":/usr/bin:/bin').replace('[[ $EUID != 0 ]] || exit 2','')
def exe(path,text):
    path.write_text(text);path.chmod(0o700)
def component(version,core=False):
    return ('#!/bin/bash\ncase "$1" in\n--version) echo '+version+';;\n'+
            ('verify-web-release) cat "$HOME/tuyaserver/data/web-update.request";;\ncheck|check-vault) if [[ $2 == */before-web-update.*/* && ${FAIL_KEEPER:-} == yes ]];then exit 1;fi;;\nbackup) cp "$2" "$3";;\n' if core else '')+
            '*) exit 2;;\nesac\n')
def test(name,gateway,fail=False,active=True,wrong=False,core_failure=False,keeper_failure=False,download_failure=False,download_ok=False):
    with tempfile.TemporaryDirectory(prefix='tuya-update-fixture-') as t:
        home=pathlib.Path(t); share=home/'.local/share'; root=share/'tuyaserver-rust-production'
        base=share/'tuyaserver-web-update';stage=base/'stage';noise=share/'tuyaserver-noise'
        app=home/'tuyaserver/app';data=home/'tuyaserver/data';mock=home/'mock'
        for d in [root,stage,noise,app,data,mock]:d.mkdir(parents=True,exist_ok=True)
        exe(root/'tuyaserver-core',component('1.1.49',True))
        exe(noise/'tuyaserver-noise',component('1.1.45'))
        (app/'index.html').write_text('old ui')
        prior=root/'before-web-update.12345678';prior.mkdir()
        (prior/'tuyaserver-core').write_text('older')
        (prior/'index.html').write_text('older')
        (prior/'tuyaserver.sqlite3').write_text('older')
        unknown=root/'before-web-update.87654321';unknown.mkdir()
        (unknown/'unrecognized').write_text('preserve')
        outside=home/'protected';outside.mkdir()
        (outside/'keep').write_text('keep')
        link=root/'before-web-update.ABCDefgh';link.symlink_to(outside,target_is_directory=True)

        for f in ['server.key','server.pub','clients.txt']:(noise/f).write_text('fixture '+f)
        original={f:(noise/f).read_bytes() for f in ['server.key','server.pub','clients.txt']}
        (data/'tuyaserver.sqlite3').write_text('fixture database')
        (data/'master.key').write_text('fixture key')
        (data/'web-update.request').write_text('1.1.50 '+'a'*40+' '+'b'*64+'\n')
        for f in ['ready.json','ready.sig']:(stage/f).write_text('fixture')
        if download_failure or download_ok:
            (base/'on-demand.enabled').write_text('1\n')
            (base/'github-update-fetch.py').write_text("raise SystemExit(2)\n" if download_failure else """import pathlib,sys,shutil
assert sys.argv[1:3]==['user','download']
dest=pathlib.Path(sys.argv[3])
for n in ('ready.json','ready.sig','package.tar.gz'):
 shutil.copyfile(pathlib.Path(__file__).parent/'stage'/n,dest/n)
""")

        files={'ARCH':os.uname().machine,'VERSION':'1.1.50','index.html':'new ui','tuyaserver':'wrapper','tuyaserver-core':component('1.1.50',True),'tuyaserver-maintenance':'maintenance','tuyaserver.service':'unit'}
        if gateway:files['tuyaserver-noise']=component('1.1.51' if wrong else '1.1.50')
        with tarfile.open(stage/'package.tar.gz','w:gz') as tf:
            for k,v in files.items():
                b=v.encode();m=tarfile.TarInfo(k);m.size=len(b);m.mode=0o700;tf.addfile(m,io.BytesIO(b))
        (home/'core.active').touch()
        if active:(home/'noise.active').touch()
        exe(mock/'sleep','#!/bin/sh\nexit 0\n')
        exe(mock/'systemctl','''#!/bin/bash
set -eu
shift
op=$1;shift
[[ ${1:-} == --quiet ]] && shift
unit=$1;shift
kind=core;[[ $unit != tuyaserver-noise.service ]] || kind=noise
file="$HOME/$kind.active"
case "$op" in
show) case "$*" in *LoadState*) echo loaded;; *) if [[ -f $file ]];then [[ $kind == core ]] && echo 111 || echo 222;else echo 0;fi;;esac;;
is-active) [[ -f $file ]];;
stop) echo "stop $kind" >> "$HOME/events";rm -f "$file";;
start) echo "start $kind" >> "$HOME/events";if [[ $kind == noise && ${FAIL_NOISE:-} == yes && $("$HOME/.local/share/tuyaserver-noise/tuyaserver-noise" --version) == 1.1.50 ]];then exit 1;fi
if [[ $kind == core && ${FAIL_CORE:-} == yes && $("$HOME/.local/share/tuyaserver-rust-production/tuyaserver-core" --version) == 1.1.50 ]];then exit 1;fi;touch "$file";;
reset-failed) :;;
*) exit 2;;
esac
''')
        exe(mock/'curl','''#!/bin/bash
v=$("$HOME/.local/share/tuyaserver-rust-production/tuyaserver-core" --version)
printf '{"status":"ok","production":true,"version":"%s"}' "$v"
''')
        exe(mock/'readlink','''#!/bin/sh
if [ "$1" = /proc/222/exe ];then printf '%s\n' "$HOME/.local/share/tuyaserver-noise/tuyaserver-noise";else /usr/bin/readlink "$@";fi
''')
        exe(mock/'ss','#!/bin/sh\nprintf "LISTEN users:((noise,pid=222,fd=3))\\n"\n')
        worker=home/'worker.sh';exe(worker,source)
        r=subprocess.run([str(worker)],env={**os.environ,'HOME':str(home),'FIXTURE_BIN':str(mock),'FAIL_NOISE':'yes' if fail else 'no','FAIL_CORE':'yes' if core_failure else 'no','FAIL_KEEPER':'yes' if keeper_failure else 'no'},capture_output=True,text=True,timeout=15)
        ok=gateway and not (fail or wrong or core_failure or download_failure)
        assert (r.returncode==0)==ok,(name,r.returncode,r.stdout,r.stderr)
        v=subprocess.check_output([str(root/'tuyaserver-core'),'--version'],text=True).strip()
        n=subprocess.check_output([str(noise/'tuyaserver-noise'),'--version'],text=True).strip()
        assert (v,n)==(('1.1.50','1.1.50') if ok else ('1.1.49','1.1.45')),(name,v,n)
        assert (app/'index.html').read_text()==('new ui' if ok else 'old ui')
        assert (home/'core.active').exists() and (home/'noise.active').exists()==active
        assert all((noise/f).read_bytes()==b for f,b in original.items())
        assert (data/'tuyaserver.sqlite3').read_text()=='fixture database'
        assert not (data/'web-update.request').exists()
        status=(base/'status').read_text()
        if ok:assert status.startswith('installed 1.1.50 ')
        elif download_failure:assert status.strip()=='failed_download_retry' and not (home/'events').exists(),status
        elif fail or core_failure:assert status.strip()=='failed_previous_restored',status
        else:assert status.strip()=='failed_verification_manual_restart_required' and not (home/'events').exists()
        if ok and not keeper_failure:
            assert not prior.exists()
            valid=[p for p in root.glob('before-web-update.*') if p.is_dir() and not p.is_symlink() and (p/'tuyaserver.sqlite3').is_file()]
            assert len(valid)==1 and (valid[0]/'index.html').read_text()=='old ui',valid
        if not ok or keeper_failure:assert prior.exists()
        assert (unknown/'unrecognized').read_text()=='preserve'
        assert link.is_symlink() and (outside/'keep').read_text()=='keep'

        if ok and active:assert (home/'events').read_text().splitlines()==['stop noise','stop core','start core','start noise']
        print('PASS',name)
test('coordinated upgrade',True)
test('Noise startup failure rolls back both',True,fail=True)
test('Core startup failure rolls back both',True,core_failure=True)
test('missing gateway rejected before stopping',False)
test('mismatched gateway version rejected before stopping',True,wrong=True)
test('disabled Noise remains disabled',True,active=False)

test('unverified rollback retained without undoing healthy update',True,keeper_failure=True)

test('explicit on-demand archive download and upgrade',True,download_ok=True)
test('download failure leaves both running and permits retry',True,download_failure=True)
