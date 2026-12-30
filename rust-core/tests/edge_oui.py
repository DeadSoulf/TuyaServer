"""Generate offline smart-home hints from https://standards-oui.ieee.org/oui/oui.csv
Run with a local IEEE MA-L CSV as the sole argument. No customer data required.
"""
import csv, re, sys
from pathlib import Path

brands = {
    'Tuya Smart': 'Tuya', 'Espressif': 'Espressif', 'Hangzhou Ezviz': 'EZVIZ',
    'LG Innotek': 'LG Innotek', 'TPVision Europe': 'TP Vision',
    'FN-LINK TECHNOLOGY': 'FN-Link', 'Hikvision': 'Hikvision',
    'Zhejiang Dahua': 'Dahua', 'Xiaomi': 'Xiaomi', 'TP-Link': 'TP-Link',
    'Roborock': 'Roborock', 'BroadLink': 'BroadLink', 'Lumi United': 'Lumi United',
    'Meross': 'Meross', 'Shelly Europe': 'Shelly', 'Beken Corporation': 'Beken',
    'Samsung Electronics': 'Samsung', 'Honor Device': 'Honor', 'Apple, Inc': 'Apple',
    'Huawei Technologies': 'Huawei', 'Huawei Device': 'Huawei',
    'LG Electronics': 'LG Electronics', 'Midea': 'Midea', 'Routerboard': 'MikroTik',
}
rows = {}
with open(sys.argv[1], encoding='utf-8-sig', newline='') as f:
    for row in csv.DictReader(f):
        key = row['Assignment'].upper()
        if row['Registry'] != 'MA-L' or not re.fullmatch('[0-9A-F]{6}', key) or int(key[:2], 16) & 3:
            continue
        for pattern, brand in brands.items():
            if pattern.lower() in row['Organization Name'].lower():
                rows[key] = brand
                break
assert len(rows) > 1000
Path(__file__).resolve().parents[1].joinpath('src/edge_oui.tsv').write_text(
    ''.join(f'{k}\t{rows[k]}\n' for k in sorted(rows)), encoding='utf-8')
