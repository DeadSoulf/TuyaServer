#!/usr/bin/python3
"""Stage a signed stable GitHub release; never install or execute downloaded code.
Uses the existing update worker's lock and owner confirmation. No credentials.
"""
import fcntl
import grp
import hashlib
import json
import os
import pathlib
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

REPO = 'DeadSoulf/TuyaServer'
API = 'https://api.github.com/repositories/1475212160/releases?per_page=100'
MAX_PACKAGE = 128 * 1024 * 1024
ALLOWED_HOSTS = {'api.github.com', 'github.com', 'release-assets.githubusercontent.com', 'objects.githubusercontent.com'}
VERSION = re.compile(r'(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\Z')
HEX40 = re.compile(r'[0-9a-f]{40}\Z')
HEX64 = re.compile(r'[0-9a-f]{64}\Z')


def version(value):
    if not isinstance(value, str) or not VERSION.fullmatch(value):
        raise ValueError('invalid stable version')
    return tuple(map(int, value.split('.')))


def allowed_url(url):
    p = urllib.parse.urlsplit(url)
    return (p.scheme == 'https' and p.hostname in ALLOWED_HOSTS and p.port in (None, 443)
            and p.username is None and p.password is None and not p.fragment)


class Redirect(urllib.request.HTTPRedirectHandler):
    max_redirections = 4

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not allowed_url(newurl):
            raise ValueError('unexpected GitHub redirect')
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download(url, path, limit):
    if not allowed_url(url):
        raise ValueError('unexpected download host')
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), Redirect())
    req = urllib.request.Request(url, headers={'User-Agent': 'HomeAiServer-update', 'Accept': 'application/vnd.github+json' if url == API else 'application/octet-stream'})
    deadline = time.monotonic() + 90
    size = 0
    with opener.open(req, timeout=10) as response, path.open('xb') as out:
        if not allowed_url(response.geturl()):
            raise ValueError('unexpected response host')
        while True:
            if time.monotonic() > deadline:
                raise TimeoutError('download deadline')
            chunk = response.read(min(65536, limit + 1 - size))
            if not chunk:
                break
            size += len(chunk)
            if size > limit:
                raise ValueError('download exceeds limit')
            out.write(chunk)
        out.flush()
        os.fsync(out.fileno())
    return size


def verify_manifest(folder, public, current, arch, tag):
    raw = (folder / 'ready.json').read_bytes()
    sig = (folder / 'ready.sig').read_bytes()
    key = public.read_bytes()
    if len(raw) > 4096 or len(sig) != 64 or len(key) != 32:
        raise ValueError('invalid signature format')
    der = folder / 'public.der'
    der.write_bytes(bytes.fromhex('302a300506032b6570032100') + key)
    try:
        subprocess.run(['/usr/bin/openssl', 'pkeyutl', '-verify', '-pubin', '-keyform', 'DER',
                        '-inkey', str(der), '-rawin', '-in', str(folder/'ready.json'),
                        '-sigfile', str(folder/'ready.sig')], check=True,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=5)
    finally:
        der.unlink()
    m = json.loads(raw)
    if set(m) != {'version','commit','architecture','schema','bytes','sha256'}:
        raise ValueError('invalid manifest fields')
    if ('v' + m['version'] != tag or version(m['version']) <= version(current)
            or m['architecture'] != arch or type(m['schema']) is not int or m['schema'] != 22
            or type(m['bytes']) is not int or not 0 < m['bytes'] <= MAX_PACKAGE
            or not HEX40.fullmatch(m['commit']) or not HEX64.fullmatch(m['sha256'])):
        raise ValueError('incompatible manifest')
    return m


def choose_release(data, current, arch):
    if not isinstance(data, dict) or data.get('draft') is not False or data.get('prerelease') is not False:
        return None
    tag = data['tag_name']
    if not isinstance(tag, str) or not tag.startswith('v') or version(tag[1:]) <= version(current):
        return None
    name = 'tuyaserver-linux-' + arch + '.tar.gz'
    for asset, limit in ((name, MAX_PACKAGE),(name+'.manifest.json',4096),(name+'.manifest.sig',64)):
        rows = [a for a in data['assets'] if a.get('name') == asset]
        if len(rows) != 1 or rows[0].get('state') != 'uploaded' or type(rows[0].get('size')) is not int or not 0 < rows[0]['size'] <= limit:
            raise ValueError('missing or oversized signed assets')
    return tag, name


def safe_public(path, uid):
    m = path.lstat()
    if not stat.S_ISREG(m.st_mode) or m.st_uid != uid or m.st_mode & 0o022 or m.st_size != 32:
        raise ValueError('unsafe GitHub public key')


def prune_previous_stages(base, keep, uid):
    """Under the updater lock, prune only recognized private staging caches.
    Never touch installed rollback directories, databases, keys or snapshots.
    Unknown layouts and symlinks are preserved for explicit inspection.
    """
    removed = skipped = 0
    def safe(path, kind):
        m = path.lstat()
        return kind(m.st_mode) and m.st_uid == uid and not m.st_mode & 0o022
    for folder in sorted(base.glob('github-previous.*')):
        if folder == keep or not re.fullmatch(r'github-previous\.[a-zA-Z0-9_]{8}', folder.name):
            continue
        try:
            if not safe(folder,stat.S_ISDIR):
                skipped += 1
                continue
            children = list(folder.iterdir())
            if children:
                stage_dir = folder/'stage'
                expected = {'ready.json','ready.sig','package.tar.gz'}
                if (children != [stage_dir] or not safe(stage_dir,stat.S_ISDIR)
                        or {f.name for f in stage_dir.iterdir()} != expected
                        or not all(safe(stage_dir/f,stat.S_ISREG) for f in expected)):
                    skipped += 1
                    continue
                for f in expected:
                    (stage_dir/f).unlink()
                stage_dir.rmdir()
            folder.rmdir()
            removed += 1
        except OSError:
            skipped += 1
    return removed, skipped


def stage(mode, fetch=download):
    uid = os.geteuid()
    if mode == 'system' and uid == 0:
        base = pathlib.Path('/etc/tuyaserver/web-update-test')
        bin = pathlib.Path('/opt/tuyaserver/current/tuyaserver-core')
        request = pathlib.Path('/var/lib/tuyaserver/data/web-update.request')
        lock = base / 'worker.lock'
        gid = grp.getgrnam('tuyaserver').gr_gid
    elif mode == 'user' and uid != 0:
        home = pathlib.Path.home()
        base = home / '.local/share/tuyaserver-web-update'
        root = home / '.local/share/tuyaserver-rust-production'
        bin = root / 'tuyaserver-core'
        request = home / 'tuyaserver/data/web-update.request'
        lock = root / 'web-update.lock'
        gid = os.getegid()
    else:
        raise ValueError('invalid deployment mode')
    baseinfo = base.lstat()
    if not stat.S_ISDIR(baseinfo.st_mode) or baseinfo.st_uid != uid or baseinfo.st_mode & 0o022:
        raise ValueError('unsafe update directory')
    public = base / 'github-trusted.key'
    if not public.exists():
        return 'trust_not_configured'
    safe_public(public, uid)
    arch = os.uname().machine
    if arch not in ('x86_64','aarch64'):
        raise ValueError('unsupported architecture')
    current = subprocess.check_output([str(bin),'--version'], text=True, timeout=5).strip()
    if version(current) < (1,1,1):
        return 'bootstrap_required'
    with tempfile.TemporaryDirectory(prefix='.github-fetch.', dir=base) as work:
        work = pathlib.Path(work)
        try:
            fetch(API, work/'release.json', 2*1024*1024)
        except urllib.error.HTTPError as e:
            if e.code == 404:
                return 'no_releases'
            raise
        rows = json.loads((work/'release.json').read_bytes())
        if not isinstance(rows, list):
            raise ValueError('invalid release list')
        stable = [r for r in rows if isinstance(r,dict) and r.get('draft') is False and r.get('prerelease') is False
                  and isinstance(r.get('tag_name'),str) and r['tag_name'].startswith('v') and VERSION.fullmatch(r['tag_name'][1:])]
        if not stable:
            return 'no_releases'
        candidate = choose_release(max(stable,key=lambda r:version(r['tag_name'][1:])),current,arch)
        if candidate is None:
            return 'up_to_date'
        tag, name = candidate
        url = 'https://github.com/' + REPO + '/releases/download/' + tag + '/'
        fetch(url+name+'.manifest.json',work/'ready.json',4096)
        fetch(url+name+'.manifest.sig',work/'ready.sig',64)
        m = verify_manifest(work,public,current,arch,tag)
        # Only one candidate at a time: don't replace a verified package the owner
        # may already be confirming, or race the maintenance worker.
        def verified(path, key):
            return subprocess.run([str(bin),'verify-web-release',str(path),str(key)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=20).returncode == 0
        if os.path.lexists(request) or verified(base/'stage',base/'trusted.key'):
            return 'candidate_already_ready_or_pending'
        n = fetch(url+name,work/'package.tar.gz',m['bytes'])
        if n != m['bytes'] or not verified(work,public):
            raise ValueError('downloaded package signature/digest failed')
        fd = os.open(lock, os.O_RDWR|os.O_CREAT|os.O_NOFOLLOW|os.O_CLOEXEC, 0o600)
        with os.fdopen(fd, 'rb+') as lk:
            try:
                fcntl.flock(lk,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:
                return 'worker_busy'
            if os.path.lexists(request):
                return 'request_pending'
            if verified(base/'stage',base/'trusted.key'):
                return 'candidate_already_ready'
            if (base/'status').exists():
                prior = (base/'status').read_text().split()
                if prior and prior[0] not in ('ready','installed','unknown'):
                    return 'manual_recovery_required'
            if subprocess.check_output([str(bin),'--version'],text=True,timeout=5).strip() != current or os.path.lexists(request):
                return 'deployment_changed'
            nextdir = work/'stage'
            nextdir.mkdir()
            for f in ('ready.json','ready.sig','package.tar.gz'):
                os.replace(work/f,nextdir/f)
                os.chown(nextdir/f,uid,gid)
                os.chmod(nextdir/f,0o640 if mode=='system' else 0o600)
            os.chown(nextdir,uid,gid)
            os.chmod(nextdir,0o750 if mode=='system' else 0o700)
            status_tmp = work/'status'
            status_tmp.write_text('ready\n')
            os.chown(status_tmp,uid,gid)
            os.chmod(status_tmp,0o640 if mode=='system' else 0o600)
            old = base/'stage'
            backup = pathlib.Path(tempfile.mkdtemp(prefix='github-previous.',dir=base))
            moved = False
            try:
                if old.exists():
                    os.rename(old,backup/'stage')
                    moved=True
                os.rename(nextdir,old)
                os.replace(status_tmp,base/'status')
            except BaseException:
                if old.exists() and not nextdir.exists():
                    os.rename(old,nextdir)
                if moved:
                    os.rename(backup/'stage',old)
                raise
            # Keep one previous stage; only after the new package is committed.
            # The installed rollback and the daily snapshot are separate.
            if moved:
                removed, skipped = prune_previous_stages(base, backup, uid)
                if skipped:
                    print('Previous stage cleanup skipped:', skipped, file=sys.stderr)
            else:
                backup.rmdir()
            return 'ready ' + m['version']


def configuration(mode):
    uid = os.geteuid()
    if mode == 'system' and uid == 0:
        base = pathlib.Path('/etc/tuyaserver/web-update-test')
        binary = pathlib.Path('/opt/tuyaserver/current/tuyaserver-core')
        request = pathlib.Path('/var/lib/tuyaserver/data/web-update.request')
        lock = base/'worker.lock'
        gid = grp.getgrnam('tuyaserver').gr_gid
    elif mode == 'user' and uid != 0:
        home = pathlib.Path.home()
        base = home/'.local/share/tuyaserver-web-update'
        root = home/'.local/share/tuyaserver-rust-production'
        binary = root/'tuyaserver-core'
        request = home/'tuyaserver/data/web-update.request'
        lock = root/'web-update.lock'
        gid = os.getegid()
    else:
        raise ValueError('invalid deployment mode')
    st = base.lstat()
    if not stat.S_ISDIR(st.st_mode) or st.st_uid != uid or st.st_mode & 0o022:
        raise ValueError('unsafe update directory')
    return base, binary, request, lock, gid


def latest_release(rows, current, arch):
    if not isinstance(rows, list):
        raise ValueError('invalid release list')
    stable = [r for r in rows if isinstance(r, dict) and r.get('draft') is False
              and r.get('prerelease') is False and isinstance(r.get('tag_name'),str)
              and r['tag_name'].startswith('v') and VERSION.fullmatch(r['tag_name'][1:])]
    for row in sorted(stable,key=lambda r:version(r['tag_name'][1:]),reverse=True):
        try:
            result=choose_release(row,current,arch)
        except (ValueError,KeyError,TypeError,AttributeError):
            continue  # published release without all compatible assets
        if result:return result
        if version(row['tag_name'][1:])<=version(current):break
    return None


def read_manifest(fetch, work, public, current, arch, tag, name):
    # Fixed repository ID is used for discovery; only known GitHub HTTPS hosts
    # and a version-validated release tag are allowed for downloads.
    url = 'https://github.com/' + REPO + '/releases/download/' + tag + '/'
    fetch(url+name+'.manifest.json',work/'ready.json',4096)
    fetch(url+name+'.manifest.sig',work/'ready.sig',64)
    return verify_manifest(work,public,current,arch,tag), url


def discover(mode, fetch=download):
    """A minute check transfers metadata and signature ONLY; never the archive."""
    base,binary,request,lock,gid = configuration(mode)
    uid=os.geteuid()
    public=base/'github-trusted.key'
    if not public.exists():return 'trust_not_configured'
    safe_public(public,uid)
    if os.path.lexists(request):return 'request_pending'
    current=subprocess.check_output([str(binary),'--version'],text=True,timeout=5).strip()
    arch=os.uname().machine
    if arch not in ('x86_64','aarch64'):raise ValueError('unsupported architecture')
    with tempfile.TemporaryDirectory(prefix='.github-offer.',dir=base) as tmp:
        work=pathlib.Path(tmp)
        fetch(API,work/'release.json',2*1024*1024)
        rows=json.loads((work/'release.json').read_bytes())
        candidate=latest_release(rows,current,arch)
        # No unverified information becomes an installable offer.
        manifest=None; signature=None; notes=''
        if candidate:
            tag,name=candidate
            m,_=read_manifest(fetch,work,public,current,arch,tag,name)
            manifest=(work/'ready.json').read_bytes().decode('utf-8')
            signature=(work/'ready.sig').read_bytes().hex()
            row=next(r for r in rows if r.get('tag_name')==tag)
            body=row.get('body')
            notes=''.join(c for c in body if c=='\n' or c.isprintable())[:4000] if isinstance(body,str) else ''
        fd=os.open(lock,os.O_RDWR|os.O_CREAT|os.O_NOFOLLOW|os.O_CLOEXEC,0o600)
        with os.fdopen(fd,'rb+') as lk:
            try:fcntl.flock(lk,fcntl.LOCK_EX|fcntl.LOCK_NB)
            except BlockingIOError:return 'worker_busy'
            if os.path.lexists(request):return 'request_pending'
            if subprocess.check_output([str(binary),'--version'],text=True,timeout=5).strip()!=current:return 'deployment_changed'
            offer=work/'offer.json'
            offer.write_text(json.dumps({'checked_at':int(time.time()),'manifest':manifest,'signature':signature,'notes':notes},ensure_ascii=False),encoding='utf-8')
            os.chown(offer,uid,gid);os.chmod(offer,0o640 if mode=='system' else 0o600)
            os.replace(offer,base/'offer.json')
        return 'available '+m['version'] if candidate else 'up_to_date'


def download_confirmed(mode, target, token, fetch=download):
    """Called under the install worker lock after exact owner confirmation."""
    base,binary,request,_,_=configuration(mode)
    public=base/'github-trusted.key'
    safe_public(public,os.geteuid())
    fields=token.split()
    if len(fields)!=3 or not VERSION.fullmatch(fields[0]) or not HEX40.fullmatch(fields[1]) or not HEX64.fullmatch(fields[2]):
        raise ValueError('invalid confirmed token')
    current=subprocess.check_output([str(binary),'--version'],text=True,timeout=5).strip()
    arch=os.uname().machine
    if arch not in ('x86_64','aarch64'):raise ValueError('unsupported architecture')
    target=pathlib.Path(target)
    st=target.lstat()
    if not stat.S_ISDIR(st.st_mode) or st.st_uid!=os.geteuid() or st.st_mode & 0o077:
        raise ValueError('unsafe download destination')
    tag='v'+fields[0]; name='tuyaserver-linux-'+arch+'.tar.gz'
    m,url=read_manifest(fetch,target,public,current,arch,tag,name)
    if [m['version'],m['commit'],m['sha256']]!=fields:
        raise ValueError('confirmed release changed')
    if fetch(url+name,target/'package.tar.gz',m['bytes'])!=m['bytes']:
        raise ValueError('wrong archive size')
    if subprocess.check_output([str(binary),'verify-web-release',str(target),str(public)],text=True,timeout=20).split()!=fields:
        raise ValueError('archive digest/signature rejected')
    return 'downloaded '+m['version']


if __name__ == '__main__':
    os.umask(0o077)
    try:
        mode=sys.argv[1]
        if len(sys.argv)==5 and sys.argv[2]=='download':
            print(download_confirmed(mode,sys.argv[3],sys.argv[4]))
        elif len(sys.argv)==2:
            base,*_=configuration(mode)
            marker=base/'on-demand.enabled'
            if os.path.lexists(marker):
                if marker.is_symlink() or not marker.is_file() or marker.read_bytes()!=b'1\n':raise ValueError('invalid on-demand marker')
                print(discover(mode))
            else:print(stage(mode))
        else:raise ValueError('invalid update action')
    except Exception as exc:
        # Avoid leaking signed redirect URLs, headers or host paths.
        print('GitHub update check failed: ' + type(exc).__name__, file=sys.stderr)
        sys.exit(1)
