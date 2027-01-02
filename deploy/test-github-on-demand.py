#!/usr/bin/python3
"""Synthetic signed release metadata + explicit download: no network/production."""
import hashlib,importlib.util,json,os,pathlib,subprocess,tempfile,unittest
spec=importlib.util.spec_from_file_location('fetcher',pathlib.Path(__file__).with_name('github-update-fetch.py'))
f=importlib.util.module_from_spec(spec);spec.loader.exec_module(f)
class Demand(unittest.TestCase):
    def test_only_metadata_until_exact_confirmation(self):
        with tempfile.TemporaryDirectory() as d:
            root=pathlib.Path(d);base=root/'base';base.mkdir(mode=0o700)
            key=root/'private.pem';subprocess.run(['openssl','genpkey','-algorithm','ED25519','-out',str(key)],check=True)
            (base/'github-trusted.key').write_bytes(subprocess.check_output(['openssl','pkey','-in',str(key),'-pubout','-outform','DER'])[-32:])
            binary=root/'core';binary.write_text("""#!/usr/bin/python3
import sys,json,pathlib,hashlib
if sys.argv[1]=='--version':print('1.1.96')
elif sys.argv[1]=='verify-web-release':
 p=pathlib.Path(sys.argv[2]);m=json.loads((p/'ready.json').read_bytes())
 assert hashlib.sha256((p/'package.tar.gz').read_bytes()).hexdigest()==m['sha256']
 print(m['version'],m['commit'],m['sha256'])
else:sys.exit(1)
""");binary.chmod(0o700)
            req=root/'request';lock=root/'lock'
            old_config=f.configuration;f.configuration=lambda mode:(base,binary,req,lock,os.getegid())
            arch=os.uname().machine;name='tuyaserver-linux-'+arch+'.tar.gz';assets={};rows=[];calls=[]
            def release(version,complete=True):
                data=('data '+version).encode()
                mf=json.dumps(dict(version=version,commit='a'*40,architecture=arch,schema=22,bytes=len(data),sha256=hashlib.sha256(data).hexdigest())).encode()+b'\r\n'
                m=root/'sign';m.write_bytes(mf)
                sig=subprocess.check_output(['openssl','pkeyutl','-sign','-rawin','-inkey',str(key),'-in',str(m)])
                a={name:data,name+'.manifest.json':mf,name+'.manifest.sig':sig}
                assets[version]=a
                rows.append(dict(tag_name='v'+version,draft=False,prerelease=False,body='Test notes',assets=[dict(name=k,state='uploaded',size=len(v)) for k,v in a.items() if complete or k!=name]))
                return json.loads(mf)
            def get(url,p,limit):
                calls.append(url)
                if url==f.API:data=json.dumps(rows).encode()
                else:
                    tag,asset=url.rsplit('/',2)[-2:];data=assets[tag[1:]][asset]
                assert len(data)<=limit;p.write_bytes(data);return len(data)
            try:
                first=release('1.1.97');assert f.discover('user',get)=='available 1.1.97'
                assert len(calls)==3 and not any(url.endswith('.tar.gz') for url in calls)
                latest=release('1.1.99');release('1.1.100',False)
                calls.clear();assert f.discover('user',get)=='available 1.1.99'
                offer=json.loads((base/'offer.json').read_bytes());assert json.loads(offer['manifest'])['version']=='1.1.99'
                assert offer['manifest'].encode()==assets['1.1.99'][name+'.manifest.json']
                assert len(calls)==3 and not any(url.endswith('.tar.gz') for url in calls)
                assert not (base/'stage').exists()
                req.write_text('pending');calls.clear();assert f.discover('user',get)=='request_pending' and calls==[];req.unlink()
                wrong=base/'wrong';wrong.mkdir(mode=0o700)
                calls.clear()
                with self.assertRaises(ValueError):f.download_confirmed('user',wrong,'1.1.99 '+'a'*40+' '+'0'*64,get)
                assert not any(url.endswith('.tar.gz') for url in calls)
                corrupt=base/'corrupt';corrupt.mkdir(mode=0o700)
                payload=assets['1.1.99'][name];assets['1.1.99'][name]=b'x'*len(payload)
                token=' '.join([latest['version'],latest['commit'],latest['sha256']])
                with self.assertRaises(subprocess.CalledProcessError):f.download_confirmed('user',corrupt,token,get)
                assets['1.1.99'][name]=payload
                dest=base/'confirmed';dest.mkdir(mode=0o700);calls.clear()
                assert f.download_confirmed('user',dest,token,get)=='downloaded 1.1.99'
                assert len(calls)==3 and (dest/'package.tar.gz').read_bytes()==payload
                assert not req.exists()
                print('ON-DEMAND PASS metadata-only, new offer replaces old, incomplete skipped, exact token, wrong hash rejected, no automatic installation')
            finally:f.configuration=old_config
if __name__=='__main__':unittest.main()
