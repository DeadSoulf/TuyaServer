# Mobile API v1 — first native client contract

The existing browser API and cookie sessions remain unchanged. The same server process and database serve both interfaces; never start a second worker instance on the same database. All v1 routes require HTTPS, including health/login. Native POST requests use JSON and X-Tuya-Request: 1. Authenticated requests send Authorization: Bearer <access_token>. Never put credentials in URLs or logs. Access tokens last 12 hours, are random and stored as digests in RAM, and do not authenticate browser routes. Restart, logout, password/role change, account disabling and administrative revocation invalidate them. No refresh token yet; reauthenticate after expiry. A future APK must use Android Keystore-backed storage and validate TLS normally.

| Method | Path relative to /api/v1 | Purpose |
| --- | --- | --- |
| GET | /health | API version |
| POST | /auth/login | username/password → access_token, expires_in, user |
| GET | /auth/session | current account, timezone, control status |
| POST | /auth/logout | revoke this token (empty JSON object) |
| GET | /devices | typed device list, interpreted readings, fresh flag, actions |
| GET / POST | /favorites | per-account favorites; POST source/enabled |
| POST | /devices/switch | source, expected, value (strict booleans) |
| GET | /energy, /energy/consumption, /energy/history | energy data, history parameters did/metric/period |
| GET | /climate, /climate/history | climate data, history parameters did/metric/period |

IDs use wifi:<id>, zigbee:<gateway>/<cid>, yandex:<id>. These are current source identifiers, not permanent migration IDs. No raw DP, keys, tokens, IP addresses or factory settings in mobile device list. Yandex records are read-only and only selected devices are shown. No unverified commands. Mobile control off by default (TUYA_MOBILE_CONTROL=1 only after secure ingress validation); current hardware allowlists still apply. No granular room permissions yet, all family accounts can see the existing selected inventory. Do not grant access to outsiders until granular permissions are implemented.

Admin web POST /api/mobile-sessions/revoke (normal cookie+CSRF rules, empty JSON) revokes all mobile sessions. It is not exposed in v1. Remote ingress sample in deploy/mobile-api.nginx.example: separate VPN TLS listener, only v1 paths, deny everything else, overwrite ingress marker, strip cookies. Existing network binding is unchanged for now. Marker only narrows routing; it is not an access credential. Production must bind the backend to loopback, restrict listeners/firewall, configure trusted proxy, and test from LAN/VPN/outside before closing existing web access. No APK, actual VPN/TLS, refresh tokens or per-device family permissions in this release.

## Access policy since v0.8.2.26
Non-admins see only explicitly granted sources, including favorites and direct history endpoints. Control additionally requires operator role, a control grant, enabled mobile control and existing hardware allowlists. Newly discovered devices are hidden by default. Permission updates revoke the account's sessions. No administrative ACL editing through v1; use LAN web settings.

## Расширения v1.1.2

- GET /modules — версионированный перечень встроенных возможностей с фильтрацией по роли.
- GET /esphome/nodes — только admin: узлы и компоненты без сетевых адресов, прошивок и ключей; устаревшие значения null.
- GET /esphome/history?id=esphome:MAC&key=device_id-key&hours=24 — только admin; периоды 1/24/168/720 часов.
- GET /devices — включает ESPHome у администраторов, transport=esphome, действия управления отключены.
- GET /energy/cost — потребление и оценка стоимости по сохранённому персональному тарифу,
  estimate_only, covered_seconds, elapsed_seconds, coverage_percent; root_id только если доступен пользователю.
  Тариф применяется ко всему выбранному периоду, это не расчёт исторического тарифа или счёт поставщика.
  Основной ввод и дочерние счётчики не складываются.
- Мобильный интерфейс браузера использует существующий PWA и HTTPS-сессию; отдельный Android APK не создаётся.

## 1.1.3
GET /site-plans, GET /site-plans/{id}, GET /automation, GET /events, GET /diagnostics — только admin с bearer, транзакционный снимок. Карты используют тот же фильтр привязок, что веб; автоматизации и планы только чтение. Не добавляют прав управления. Существующий web API не меняет контракт. Mobile 0.3.0 отображает эти разделы и графики по v1 history.

## 1.1.4
Мобильные bearer-маршруты GET/POST /personal-preferences, POST /site-plans/save, /site-plans/remove, /device-label; GET /automation/catalog; POST /alerts/{save,toggle,remove,ack}, /compound-alerts/{save,toggle,remove}, /scenario-preview/{save,test,remove}, /action-schedules/{save,remove}. Все мутации требуют X-Tuya-Request: 1, повторную проверку сессии/роли, admin_write, общий lock и SQLite-транзакцию. Персональные настройки — только текущего аккаунта с ACL; планы и остальные метаданные — admin, расписания — owner и только симуляция, физические защищены. Cookie web не заменяет bearer. Существующие web-форматы DTO и ревизии сохраняются.

## 1.1.5 — валюта RUB
Personal preferences тариф принимает только currency="RUB"; /energy/cost возвращает RUB. При чтении существующего UAH/EUR/USD тарифа значение считается null, группы, лимиты, виджеты и ревизия сохраняются; старая запись не изменяется при чтении. Новый тариф должен быть задан в рублях, конвертации нет. Новые записи других валют отклоняются с 400.

## 1.1.6 — Яндекс
GET /yandex/status возвращает account (отфильтрованный по ACL), sync и диагностику конфигурации станции только для admin. POST /yandex/sync и /yandex/station-check требуют admin bearer и X-Tuya-Request: 1. Production sync с явным TUYA_RUST_COMBINED_YANDEX=1, интервал 120с и backoff; TUYA_RUST_YANDEX_REFRESH=1 допустим только под исключительным владением production OAuth. Маркер yandex_refresh_pending.enc запрещает повтор неоднозначного refresh после сбоя. Не удалять его без повторной авторизации. Свежесть кэша 300с не равна свежести отдельного показания; не выдаёт online без подтверждения провайдера. Управление остаётся выключено до отдельного iot:control; Станция без capabilities не поддерживает команды через официальный API.

## 1.1.7 — Яндекс OAuth и ограниченное управление
Владелец может POST /yandex/authorize/start, /yandex/authorize/finish (официальный device code, ручное согласие, секретный device code остаётся в зашифрованном хранилище); POST /yandex/device {id}, /yandex/permit {id,enabled}, /yandex/action {id,instance,expected,value}. Управление требует iot:control, выбранное не связанное с локальным устройством оборудование, явное разрешение владельца, текущую способность и состояние, подтверждение команды и повторное чтение. Только on_off света/розеток/выключателей, абсолютная яркость света, громкость и pause/mute медиаустройств при заявленных возможностях. Без произвольных команд, сценариев, дверей, термостатов, обхода локальных профилей. Колонка с пустыми capabilities не управляется. Запросы OAuth и команд сериализованы. Новая авторизация не заменяет токен, если выбранные устройства полностью отсутствуют в новом аккаунте. Приватный файл yandex-live.enabled (0600, содержание 1) активирует чтение, refresh и диагностику в production; создавать только на единственном владельце OAuth записи. 

## 1.1.8
Web и Android UI авторизации и ограниченных команд Яндекса; снятие выбора устройства или связывание с другим оборудованием отзывает отдельный допуск. 
