#!/usr/bin/env python3
import importlib.util, os, pathlib, tempfile, unittest
spec=importlib.util.spec_from_file_location('fetch',pathlib.Path(__file__).with_name('github-update-fetch.py'))
fetch=importlib.util.module_from_spec(spec)
spec.loader.exec_module(fetch)
class Retention(unittest.TestCase):
    def test_preserve_previous_and_unknown(self):
        with tempfile.TemporaryDirectory() as d:
            base=pathlib.Path(d)
            def stage(name):
                p=base/name/'stage'
                p.mkdir(parents=True,mode=0o700)
                for f in ('ready.json','ready.sig','package.tar.gz'):(p/f).write_text('fixture')
                return p.parent
            keep=stage('github-previous.abcdefgh')
            older=stage('github-previous.zxcvbnml')
            empty=base/'github-previous.qwertyui';empty.mkdir()
            malformed=stage('github-previous.aaaaaaaa');(malformed/'extra').write_text('preserved')
            other=base/'before-web-update.12345678';other.mkdir()
            link=base/'github-previous.pppppppp';link.symlink_to(keep,target_is_directory=True)
            self.assertEqual(fetch.prune_previous_stages(base,keep,os.geteuid()),(2,2))
            self.assertFalse(older.exists());self.assertFalse(empty.exists())
            self.assertTrue(keep.exists());self.assertTrue(malformed.exists());self.assertTrue(other.exists());self.assertTrue(link.is_symlink())
            self.assertEqual(fetch.prune_previous_stages(base,keep,os.geteuid()),(0,2))
    def test_no_symlinked_member(self):
        with tempfile.TemporaryDirectory() as d:
            base=pathlib.Path(d);other=base/'untouched';other.write_text('secret fixture')
            p=base/'github-previous.12345678'/'stage';p.mkdir(parents=True)
            (p/'ready.json').symlink_to(other);(p/'ready.sig').write_text('x');(p/'package.tar.gz').write_text('x')
            self.assertEqual(fetch.prune_previous_stages(base,None,os.geteuid()),(0,1))
            self.assertEqual(other.read_text(),'secret fixture');self.assertTrue(p.exists())
if __name__=='__main__':unittest.main()
