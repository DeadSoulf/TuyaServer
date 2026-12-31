"""Integration with disposable keys, loopback only. No router access."""
import json
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time

exe = str(Path(sys.argv[1]).resolve())


def call(*args, ok=True, runner=()):
    p = subprocess.run([*runner, exe, *args], capture_output=True, timeout=25)
    assert (p.returncode == 0) == ok, (args[0], p.stderr[:180])
    return p.stdout


def start():
    p = subprocess.Popen([exe, 'serve', hub, addr], stderr=subprocess.DEVNULL)
    for _ in range(80):
        assert p.poll() is None
        try:
            with socket.create_connection(('127.0.0.1', port), timeout=.2):
                return p
        except OSError:
            time.sleep(.05)
    p.terminate()
    raise RuntimeError('hub not ready')


def rows():
    return {row['Node']: row for row in json.loads(call('status', hub))}


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    hub = root / 'hub'
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    addr = f'127.0.0.1:{port}'
    endpoint = 'https://' + addr
    call('init', hub, '127.0.0.1')
    call('init', hub, '127.0.0.1', ok=False)
    call('enroll', hub, '../x', 'home', endpoint, ok=False)
    call('enroll', hub, 'n1', 'home', 'http://' + addr, ok=False)
    for node, site in [('n1','home'), ('n2','home'), ('n3','office')]:
        call('enroll', hub, node, site, endpoint)
        (root/node).mkdir()
        shutil.copyfile(hub/'nodes'/(node+'.json'), root/node/'node.json')
    call('enroll', hub, 'n1', 'home', endpoint, ok=False)
    call('once', root/'n1', ok=False)
    p = start()
    try:
        for node in ['n1','n2','n3']:
            call('once', root/node)
        assert rows()['n1']['Report']['Seq'] == 2
        forged = root/'other'
        forged.mkdir()
        cfg = json.loads((root/'n1/node.json').read_text())
        for node,site in [('n2','home'), ('n1','office')]:
            (forged/'node.json').write_text(json.dumps(dict(cfg, Node=node, Site=site)))
            (forged/'state.json').unlink(missing_ok=True)
            call('once', forged, ok=False)
        assert rows()['n2']['Report']['Seq'] == 1
        call('revoke', hub, 'n1')
        call('once', root/'n1', ok=False)
        assert rows()['n1']['Revoked']
        call('once', root/'n2')
        assert rows()['n2']['Report']['Seq'] == 2
    finally:
        p.terminate()
        p.wait(timeout=5)
    # Renew only the server certificate while the fixture Hub is stopped.
    # Existing clients and revoked registrations must remain unchanged.
    old_rows = rows()
    old_hub = json.loads((hub/'hub.json').read_text())
    before = json.loads(call('cert-status', hub))
    assert {n['Node']: n['Revoked'] for n in before['Nodes']} == {'n1': True, 'n2': False, 'n3': False}
    call('renew-hub-cert', hub)
    new_hub = json.loads((hub/'hub.json').read_text())
    after = json.loads(call('cert-status', hub))
    assert new_hub['CA'] == old_hub['CA'] and new_hub['Host'] == old_hub['Host']
    assert new_hub['Cert'] != old_hub['Cert'] and new_hub['Key'] != old_hub['Key']
    assert before['CA'] == after['CA'] and before['Nodes'] == after['Nodes']
    assert old_rows == rows()
    p = start()
    try:
        call('once', root/'n1', ok=False)
        call('once', root/'n3')
        assert rows()['n3']['Report']['Seq'] == 2
        for variant, runner in [('arm64',['qemu-aarch64']),('armv7',['qemu-arm','-cpu','cortex-a9']),('armv5',['qemu-arm','-cpu','arm926'])]:
            if '--all' in sys.argv:
                exe = sys.argv[1].replace('amd64', variant)
                call('once', root/'n3', runner=runner)
    finally:
        p.terminate()
        p.wait(timeout=5)
print('PASS: three nodes, two sites, outage, replay, isolation, revocation, same-CA server renewal, restart')
