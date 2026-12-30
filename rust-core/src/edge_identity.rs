// Presentation only. Hints never select an address, grant access or change a registry key.
use serde_json::{json, Value};
use std::sync::OnceLock;

fn vendor(mac: &str) -> Option<&'static str> {
    let key = mac.replace(':', "").to_ascii_uppercase();
    if key.len() != 12
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
        || u8::from_str_radix(&key[..2], 16).ok()? & 3 != 0
    {
        return None;
    }
    static TABLE: OnceLock<Vec<(&str, &str)>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        include_str!("edge_oui.tsv")
            .lines()
            .filter_map(|s| s.split_once('\t'))
            .collect()
    });
    table
        .binary_search_by(|(k, _)| k.cmp(&&key[..6]))
        .ok()
        .map(|i| table[i].1)
}

fn hostname(name: &str) -> Option<&'static str> {
    let n = name.to_ascii_lowercase().replace(['_', '.', ' '], "-");
    let starts = |p: &str| n == p || n.strip_prefix(p).is_some_and(|s| s.starts_with('-'));
    Some(if starts("yandex-station-midi") {
        "Умная колонка Яндекс Станция Миди"
    } else if starts("yandex-station-mini") {
        "Умная колонка Яндекс Станция Мини"
    } else if starts("yandex-station") {
        "Умная колонка Яндекс Станция"
    } else if starts("capsula") {
        "Умная колонка VK Капсула"
    } else if n.starts_with("lg-smart-laundry") {
        "LG · техника для стирки или сушки"
    } else if starts("galaxy-tab") {
        "Планшет Samsung Galaxy Tab"
    } else if starts("z-fold6") || starts("galaxy-z-fold6") {
        "Смартфон Samsung Galaxy Z Fold6"
    } else if starts("galaxy-s21") || starts("s21-pol-zovatela") {
        "Смартфон Samsung Galaxy S21"
    } else if starts("iphone") {
        "Смартфон Apple iPhone"
    } else if starts("ipad") {
        "Планшет Apple iPad"
    } else if starts("macbook") {
        "Ноутбук Apple MacBook"
    } else if starts("android-tv") || starts("androidtv") {
        "Телевизор или приставка Android TV"
    } else if starts("roborock") {
        "Робот-пылесос Roborock"
    } else if starts("esphome") {
        "Устройство ESPHome"
    } else if starts("shelly") {
        "Устройство Shelly"
    } else if starts("tasmota") {
        "Устройство Tasmota"
    } else {
        return None;
    })
}

pub(super) fn annotate(row: &mut Value) {
    let Some(mac) = row["mac"].as_str() else {
        return;
    };
    let name = row["name"].as_str().unwrap_or_default();
    let oui = vendor(mac);
    let local = mac
        .get(..2)
        .and_then(|v| u8::from_str_radix(v, 16).ok())
        .is_some_and(|b| b & 2 != 0);
    let (hint, source) = if let Some(model) = row["model"].as_str().filter(|s| !s.is_empty()) {
        (model, "Модель от Edge")
    } else if let Some(kind) = hostname(name) {
        (kind, "По имени устройства")
    } else if let Some(label) = row["vendor"].as_str().filter(|s| !s.is_empty()) {
        (label, "Производитель от Edge")
    } else if let Some(brand) = oui {
        (
            match brand {
                "Tuya" => "Устройство с модулем Tuya",
                "EZVIZ" | "Hikvision" | "Dahua" => "Возможно, камера или видеорегистратор",
                "TP Vision" => "Возможно, телевизор",
                "Espressif" => "Устройство с модулем ESP",
                _ => "Тип не определён",
            },
            "По префиксу MAC",
        )
    } else if local {
        ("Тип не определён", "Локальный MAC")
    } else {
        ("Тип не определён", "Недостаточно данных")
    };
    row["identity"] = json!({"hint":hint,"source":source,"network_vendor":oui.unwrap_or_default()});
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hints_are_not_identities() {
        let mut r = json!({"mac":"02:00:00:00:00:01","name":"Galaxy_Tab-demo"});
        annotate(&mut r);
        assert_eq!(r["identity"]["hint"], "Планшет Samsung Galaxy Tab");
        assert_eq!(r["identity"]["network_vendor"], "");
        r["name"] = json!("wlan0");
        annotate(&mut r);
        assert_eq!(r["identity"]["source"], "Локальный MAC");
        let key = include_str!("edge_oui.tsv")
            .lines()
            .find(|s| s.ends_with("\tTuya"))
            .unwrap();
        let mac = format!("{}:{}:{}:00:00:01", &key[..2], &key[2..4], &key[4..6]);
        r["mac"] = json!(mac.to_lowercase());
        annotate(&mut r);
        assert_eq!(r["identity"]["network_vendor"], "Tuya");
        assert_eq!(r["identity"]["hint"], "Устройство с модулем Tuya");
        assert_eq!(r["name"], "wlan0");
        r["model"] = json!("Example");
        annotate(&mut r);
        assert_eq!(r["identity"]["hint"], "Example");
        assert_eq!(hostname("iphonebogus"), None);
        assert_eq!(vendor("invalid"), None);
    }
}
