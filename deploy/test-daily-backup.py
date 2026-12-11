#!/usr/bin/env python3
"""Synthetic rehearsal marker regression: no real data or service access."""
import importlib.util, pathlib, tempfile, os
root=pathlib.Path(__file__).resolve().parent
def load(name,path):
    spec=importlib.util.spec_from_file_location(name,path)
    mod=importlib.util.module_from_spec(spec);spec.loader.exec_module(mod);return mod
daily=load("daily",root/"daily-backup-user.py")
backup=load("backup",root/"full-backup-user.py")
class Fixture:
    digest=staticmethod(backup.digest)
    @staticmethod
    def verify_files(p):
        assert p.is_dir()
        if not (p/"manifest.json").is_file():raise ValueError("missing")
os.umask(0o077)
with tempfile.TemporaryDirectory() as tmp:
    p=pathlib.Path(tmp)
    good=p/"tuya-full-aaaaaaaa";bad=p/"tuya-full-bbbbbbbb";changed=p/"tuya-full-cccccccc";link=p/"tuya-full-dddddddd"
    for q in [good,bad,changed,link]:
        q.mkdir(mode=0o700);(q/"manifest.json").write_text("synthetic")
    daily.mark_rehearsed(Fixture,p,good);daily.mark_rehearsed(Fixture,p,changed)
    (changed/"manifest.json").write_text("changed")
    daily.marker(p,link).symlink_to(daily.marker(p,good))
    assert daily.rehearsed_snapshots(Fixture,p)==[good]
    assert bad.exists() and changed.exists() and link.exists()
    try:daily.mark_rehearsed(Fixture,p,good)
    except FileExistsError:pass
    else:raise AssertionError("replaced marker")
    newer=p/"tuya-full-eeeeeeee";newer.mkdir(mode=0o700);(newer/"manifest.json").write_text("new")
    try:daily.retain_one(Fixture,p,newer)
    except ValueError:pass
    else:raise AssertionError("unverified replacement accepted")
    assert good.exists()
    daily.mark_rehearsed(Fixture,p,newer)
    daily.retain_one(Fixture,p,newer)
    assert not good.exists() and not daily.marker(p,good).exists()
    assert daily.rehearsed_snapshots(Fixture,p)==[newer]
    assert bad.exists() and changed.exists() and link.exists()
print("DAILY BACKUP SINGLE RETENTION PASS")
