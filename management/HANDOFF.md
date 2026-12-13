# Передача работ

Срез 11.12.2026, исходная база 7603338f581a78483c9d09ea8a64e47edfc81d24.

- Core 1.1.32 active, health ok; Noise 1.1.31 active; порт 8443 закрыт; один видеопоток в Frigate. Новые функции архива/транспортов присутствуют в HTML.
- Android 0.5.29 опубликован. Владелец подтвердил отпечаток. Перенос плиток не подтверждён.
- Первое назначение: video TS-11, android исследование TS-20, security read-only TS-30. Первая волна проведена в ограниченном scope; результаты и подтверждённая база ниже.
- В следующем отчёте для каждой задачи указывай: ID, роль, base SHA, статус, изменённые файлы, локальный SHA/патч, тест-команды и результаты, ограничения, следующую зависимость. Запись только координатором.

## Первая волна: 11.12.2026

База чистого checkout: `9635160bddacb2e70739520cad779ea0db6259c1`. Исходный каталог с неотслеживаемыми файлами сохранён.

- TS-11, video: исследование, патча и тестов нет. ONVIF probe не подтверждает кадры; TS-09 частично готова. Требуются изоляция пробника и безопасная передача секретов.
- TS-20, android: проект контракта `docs/android-video-contract.md`; производственной интеграции и исполняемых тестов нет. Нужны согласование core/video/security и отдельные fixtures.
- TS-30, security: ограниченное статическое ревью видео/авторизации, не полный аудит. Путь камеры с нестандартным параметром секрета сохраняется открыто и возвращается администраторам; требуется исправление с миграцией и независимой проверкой. Обход ACL не установлен.
- Рабочие службы, устройства и архив не проверялись и не изменялись. Физической приёмки и выпуска не было.

## Следующая волна: 11.12.2026

База `a1bae879ea3ddd55393d41412a99dd836cb3186b`. TS-21/23: подготовлен проект `docs/event-queue-contract.md`; текущая очередь исполняет только симуляции, реальные события Zigbee идут отдельно. Результат не является реализацией физического исполнения.

TS-31: полное исправление путей камер требует совместимого нового формата, изменения редактора, обработки vault и контролируемой миграции; старые данные в SQLite/WAL и резервных копиях не очищены. Патча нет. Независимая security-проверка подтвердила ограничения.

`cargo test --offline --lib event_queue::tests` не запустился: отсутствует `anyhow` в локальном кеше. WSL внутри sandbox вернул Wsl/E_ACCESSDENIED; при расширенных правах Ubuntu-24.04 доступна, но cargo и rustc в ней не найдены. Production и физические устройства не затрагивались.

## Core: TS-29 — 11.12.2026

База `cace487a6e91b1a7e544a75e7966f5d696c35820`. Ограниченный независимый scope: серверный контракт порядка устройств и персональных настроек. Изменён `rust-core/tests/device_order_smoke.py`: реальный Web cookie и Mobile bearer одного viewer, перепаковка токенов между аудиториями, двусторонний конфликт ревизий, no-op, изоляция аккаунтов, отзыв ACL через API и проверка обеих сессий. Проверки используют только временную SQLite и loopback preview. Исполнение Rust/HTTPS smoke не подтверждено; не переводить TS-29 в tested/accepted. Не изменены производственный код, маршруты, релиз и службы.

Открытый разрыв: `web_settings::order_write` использует `mobile::source_valid`/`known_local`, не принимающие ESPHome, хотя personal preferences имеют отдельную проверку ESPHome. Требуется согласование с Devices (TS-26), включая удаление узлов и ACL. TS-20/24/25/26 остаются зависимостями полной приёмки TS-29.

## Web: 11.12.2026 — TS-13, ограниченный scope

База `5069c154a0c5e62f7262eca0e1534cb70c102f14`, предыдущая база cace487a6e91b1a7e544a75e7966f5d696c35820 обновлена после проверки параллельного коммита Core: Web HTML не изменён. Изменены `app/index.html`, `rust-core/tests/archive_seek_smoke.js` и реестр управления. Исправлены seek в пустой хвост дня, отмена активной и предварительной загрузки, сброс намерения воспроизведения, фильтрация устаревшего ended и перехода за границу дня.

Проверка: извлечённые из фактического HTML функции выполнены в изолированном V8 с синтетическим media/DOM; исходная версия не проходит, исправленная проходит. Синтаксис всех inline script проверен компиляцией в V8. Воспроизводимая команда для Node: `node rust-core/tests/archive_seek_smoke.js app/index.html` (сам Node в текущей сессии не запускался). Реальный браузер, измерения разрывов, Rust-сборка и `python3 management/check_plan.py` не запускались; статус TS-13 остаётся partial. TS-12, TS-17, TS-24 без смены статуса. Службы, версии, теги, архив и оборудование не изменялись.

## Web: 11.12.2026 — TS-12, TS-17, TS-24

База `178475babf723e7c1c9a4c2150d581a3536e6a22`. TS-12: исправлены обновление подписи курсора при навигации/масштабе, сброс подписей и блокировка курсора при пустой шкале. Синтетический тест `rust-core/tests/archive_timeline_smoke.js` воспроизводит исходную ошибку и проходит после исправления; сутки Europe/Kyiv при DST 23/25 ч, масштаб 24 ч, границы и сброс. Повторный TS-13 smoke PASS. Тестовые функции из фактического HTML выполнены в изолированном V8, inline script скомпилирован. Команды для воспроизведения: `node rust-core/tests/archive_timeline_smoke.js app/index.html` и `node rust-core/tests/archive_seek_smoke.js app/index.html`; Node, браузер, Rust-сборка, check_plan.py в этой сессии не запускались. Статус installed относится к прежнему релизу, новые изменения ещё не установлены.

TS-17: статический просмотр `app/index.html` и `rust-core/src/web_settings_site.rs`: геометрия camera хранится, но device валидируется только как источник mobile/ESPHome; site_write и mobile_plan фильтруют по этим источникам. Не добавлять фиктивный camera ID в device. Для реестровых камер нужны отдельная согласованная связь, валидация существования, ACL и тесты Core/Video; production не трогать. TS-24: зависит от TS-22, TS-21 и TS-23; полный редактор графа нельзя считать принятым до контракта исполнительного цикла. Статусы не повышены. Версии, устройства, службы и архив не изменялись.

## TS-31: исправление путей камер

База `cace487a6e91b1a7e544a75e7966f5d696c35820`. Новые и пересохранённые пути шифруются; Web/Mobile API не выдаёт сохранённые пути. Маркер сохранённого пути разрешён только для прежнего адреса/порта; при смене требуется новый ввод. ONVIF и перенос между vault сохранены, перенос шифрует legacy в целевой БД.

Baseline на синтетических данных воспроизвёл раскрытие в API и SQLite. В изолированном Linux прошли целевые camera tests 6/6, migration tests 3/3 и synthetic Web/Mobile smoke. Независимое статическое ревью критических замечаний не выявило. Production не проверялся. Существующие открытые пути, WAL и резервные копии не мигрированы и не очищены; отдельный owner-operated перенос, резервная копия и rehearsal остаются необходимыми. Физическая приёмка отсутствует.

Полный release-набор Rust остановлен по просьбе владельца не компилировать на ноутбуке; успешное завершение не подтверждено. Полная проверка будет выполнена на GitHub Actions; до положительного результата исправление и выпуск не считать проверенными.

GitHub Actions run 48786316099 для `c69e412445f59d5883ac69e8abba32a2b06ae287`: Native Linux packages PASS на x86_64 и aarch64, включая Rust test/build, synthetic camera_path_smoke и тестовую установку/откат на GitHub runner. На ноутбуке больше не компилировать. Результат CI не является релизом или физической приёмкой; существующая production БД не мигрирована.

## Video: итерации 11.12.2026 — все 10 назначений рассмотрены

База новой волны e3a57cc437962e26f4812449086c641066c363df. Предыдущий 3ee9549 (TS-06/07/19) Native Linux packages PASS. 670aba0 (TS-14/19): web_video.rs, video_api_smoke.py, docs/FRIGATE.md; bounded range MP4 и fail-closed mount. GitHub run 48788296213 PASS. 88c7c64 (TS-11): web_cameras.rs, web_cameras/verify.rs, docs; HTTP MJPEG до сохранения, два кадра, локальный FFmpeg; изолированный вызов FFmpeg на синтетическом JPEG exit 0, размер raw 1 байт. Run 48788900184 cancelled; не считать тесты Rust выполненными. 3c2c67c (TS-08/10): onvif.rs, onvif_mdns.rs, streams.rs, docs; DNS-SD PTR-кандидаты и минимальная проекция модели. 10bc52a (TS-09/15/16): frigate.rs, web_cameras.rs, streams.rs, docs; статические RTSP-шаблоны, диагностика детекции, read-only PTZ capabilities. Интегрированный CI, security review и физическая приёмка ожидаются. TS-11/16 partial, не accepted. Web/Android: новые API/поля в FRIGATE.md требуют согласования; существующий UI не изменён. Программная реализация RTSP/RTMP/FLV probe, реальных SDK, точного экспорта и PTZ movement/STOP не завершена. Production, сеть, HDD_02, камеры, версии, теги, резервные копии не изменялись; ноутбук не использовался для компиляции.
## Волна TS-21/28/29

База e3a57cc437962e26f4812449086c641066c363df. TS-21: ограниченная защита транзакции simulation-only и тест отката; TS-28: валидация страниц и проверка актуальности сессии с тестами курсора. Проверка GitHub Actions ожидается; работа с физическими устройствами не проводилась.

TS-26/29: серверный патч ESPHome не интегрирован. Старые Web/Android клиенты при сохранении порядка могут стереть позиции ESPHome; требуется согласованный обратно совместимый контракт и тесты смешанных клиентов.

## Web: TS-08 и TS-14 — 11.12.2026

База `b8d07cabcc85d2f8fd10c0243af888f5f5843e7f`. Web показывает способы обнаружения mDNS, SSDP и ONVIF отдельно. В архиве добавлено скачивание диапазона от отметки шкалы (1–60 секунд, в выбранном дне, в прошлом, начало в доступной записи); исходный фрагмент остаётся отдельной кнопкой. Переключение контекста отменяет запрос. Дыры в записи могут сократить итоговый файл.

Проверки: `node rust-core/tests/web_camera_tools_smoke.js`, `node rust-core/tests/archive_seek_smoke.js`, `node rust-core/tests/archive_timeline_smoke.js`, `python3 management/check_plan.py` — PASS. Первый тест использует синтетический DOM и HTTP без подключения к камерам. Сборка пакета, реальный браузер/архив и установка изменений на рабочий сервер не подтверждены.

## Web: TS-11 — 11.12.2026

База `97e0ebfecaddf6fa2a08c38edc5e1fd21b5f221e`. В редакторе камеры появился отдельный пробник для HTTP MJPEG. Использует только введённые значения, не извлекает сохранённые пароли и пути, не сохраняет камеру. Изменение полей или закрытие диалога отменяет запрос. Для других транспортов кнопку не показываем.

Проверки: `node rust-core/tests/web_mjpeg_verify_smoke.js`, регрессии Web из предыдущего раздела и `python3 management/check_plan.py` — PASS. Камера, рабочий браузер и новая установка не проверялись.

## Web: TS-15, TS-16 и TS-21 — 11.12.2026

База `af342eb337ec3de5f01431ec1ed313fca4abaaf9`. Показаны состояние и метрики детекции (отсутствующие значения не заменяются нулём), заявленные ONVIF-возможности панорамы/наклона и зума (без элементов управления). Повтор того же запроса симуляции после неопределённого ответа сохраняет ID в пределах страницы и сессии, без автоматической отправки. Устаревший или относящийся к другому пользователю ответ списка игнорируется.

Проверки: `node rust-core/tests/web_diagnostics_queue_smoke.js`, прежние тесты Web и `python3 management/check_plan.py` на синтетических данных. Не подключает физическую очередь и не подтверждает работу на устройстве или установку.

## Automation: TS-21/23, границы очереди симуляций

База `dd1c0882e9810b6eb66e6fc4222ef6d398609b52`. В `rust-core/src/event_queue.rs` именованы существующие ограничения, не меняя их значений и SQL-схемы. Добавлены синтетические проверки: возраст 300/301 секунду и дата из будущего, FIFO с лимитом четырёх за цикл, перегрузка и повтор прежнего ключа без создания новых задач, отказ при конфликте параметров. Сохранились проверки отката и повторного открытия SQLite. Физический транспорт не вызывается; этот этап не реализует журнал физических команд.

Команда: `cargo test --offline --locked --jobs 1 --lib event_queue::tests` в отдельной копии на Debian. Проверка реестра: `python3 management/check_plan.py`. Установка, рабочая база и оборудование не затрагивались.

## 12.12.2026 — Release / Automation / Devices

Core 1.1.32 уже установлен. Noise обновлён с 1.1.31 до опубликованного 1.1.32: SHA-256 и Ed25519 проверены прежним доверенным ключом Noise; предыдущий установленный бинарник совпал с проверенной копией. Резервная задача завершилась успешно ранее этой ночью; сохранён бинарник для отката. После перезапуска Noise: active, TCP 8181 доступен, хэши идентичности и списка клиентов неизменны, Core PID не менялся, /api/health OK, SQLite quick_check OK. Проверка с настоящим телефоном и отдельная rehearsal текущего Noise после обновления не проводились.

TS-21/22/23: новый изолированный модуль command_ledger.rs — atomic ingress + immutable plan, дедуп по source/stable_id, bounded intake, rule revision, claim до I/O, terminal unknown после сбоя. 5/5 Rust tests PASS; существующая очередь симуляций 5/5 PASS в чистой копии main на Debian. Нет runtime call sites, production migration, реальной ACL/transport integration, автоматических действий. Не считать полноценным движком или exactly-once физическим исполнением. До подключения требуются согласованная схема, FULL synchronous SQLite, эксклюзивность контроллера, проверка ACL, обработка просроченных/заблокированных команд, проверенные ID событий и независимое ревью.

TS-25: read-only SQLite: 15/15 Zigbee online по сохранённым данным, 1 шлюз result=ok. Никакого pairing или физического управления.

TS-24: в текущем визуальном редакторе черновиков добавлены перестановка действий (стрелки, номера, aria-label), локальная валидация каталога, кнопки, событий, уникальности целей, названия и 1–20 действий. Запрос отправляет снимок списка, сохранение только admin. Node scenario_editor_smoke, web_diagnostics_queue_smoke и zigbee_diagnostics_smoke PASS. Добавлены CI gates. Не включён физический исполнитель; UI реального браузера не проверялся, изменения не установлены.

TS-29/25: device_order_smoke.py PASS с установленным Core 1.1.32 в изолированном preview и синтетической БД. Проверены Web/mobile порядок, ACL, отзыв сессии, настройки, тариф, история, restart, очередь, Zigbee diagnostic-only. Телефон, ESPHome mixed clients и реальное сопряжение не проверены.

## 12.12.2026 — TS-08/09, камеры без ONVIF

База e973c7041e4e7df83e647a9e8256f33b2830d895. Rust: ограниченный активный TCP-поиск, RTSP OPTIONS, HTTP признаки, отдельно open-port hints и ARP cache unknown; существующие ONVIF/SSDP/mDNS сохраняются. Только private IPv4 из TUYA_NETWORKS, max 512 hosts, 64 workers, 9 s, no redirects/credentials, 4096 bytes; камеры не добавляются. Web и Android отображают способы обнаружения и неполное покрытие, Web подставляет найденный порт/возможный транспорт. Android теперь использует /cameras/discover вместо /onvif/discover. 12 Rust unit tests PASS, Node web_camera_tools_smoke и web_diagnostics_queue_smoke PASS; web camera test добавлен в native CI.

По запросу владельца на Debian выполнен отдельный authorized_lan_smoke с действующей allowlist без вывода адресов: 254 адреса, 3048/3048 TCP-проб, 4 кандидата (3 ONVIF, 1 только RTSP), 17 других записей ARP. Видео не проверялось, рабочая БД/службы не изменены, health Core 1.1.32 OK. Android не собран локально, полный CI и установка нового подписанного выпуска не подтверждены. Не гарантирует обнаружение закрытых P2P, других VLAN, произвольных портов и HTTPS-only камер.

## 12.12.2026 — выпуск 1.1.33

Native Linux CI 48939256845 и Android CI 48939256832 завершены success для c81f5fc. Номер Core/Noise увеличен до 1.1.33 (Cargo.toml и lock); публикация только штатным CI после проверки обеих архитектур и подписания. Production остаётся 1.1.32 до подтверждения установки. Изолированный ledger не подключён к физическому исполнению; Android APK отдельного нового выпуска не опубликован.

## 12.12.2026 — SADP + группировка камер

База afba881525116bbcf4e1f10571ab8d8eae32342e. Отдельный read-only SADP адаптер, корреляция UUID, source-bound private IP, bounded XML, только inquiry; тип модели IPC/recorder/intercom/unknown эвристический. Web/Android разделяют камеры, возможные потоки и другие устройства. Реальный тест LAN: 7 SADP, 5 IPC, 1 регистратор, 1 домофон; 4 SADP без ONVIF (3 видео); итог 6 video, 0 stream candidates, 18 other, 3048/3048 TCP. Rust 15 unit PASS, Web smoke PASS. HCNetSDK 6.1.9.4 официальный URL HTTP 403; SDK и другие vendor adapters не установлены, логин/кадры не проверялись. Core 1.1.33, Noise 1.1.32, службы active. Подготовка подписанных выпусков 1.1.34 и Android 0.5.30 через CI, установка не выполнена.

## 12.12.2026 — отметки реестра и go2rtc

База 945220c073459d1fd913b9af3e78c9906582a79d. TS-08: admin-only scan аннотирует devices/stream_candidates/other_hosts по IPv4, минимальная проекция реестра, состояния added/archived/new, несколько каналов не схлопываются. Web обновляет отметки после cameraList, редактирование/восстановление вместо повторного добавления IPC; отдельный канал/поток требует подтверждения. Android отображает состояние при новом поиске. 8 registry unit PASS, Web camera mock renderer PASS. Смена IP/MAC не решена. TS-09: включены ранее подготовленные go2rtc diagnostics и re-auth; 6 frigate unit PASS, Node diagnostics PASS, standalone go2rtc v1.10.0 verified download/isolated H264 5 frames PASS, без установки в production. SDK недоступны, сторонние архивы остаются только в локальной закрытой рабочей копии. Core 1.1.34 и Noise 1.1.32 active; 1.1.35 / Android 0.5.31 готовятся штатным CI. Реальный браузер/телефон и установка ещё не проверены.

## 12.12.2026 — исправление camera save 409

База bc3faba36f9b35550131f8669a1a94c51d036af8. Пользователь получил «Контроллер занят; повторите изменение». Только camera save/archive теперь ждут освобождения общего контроллера до 8 секунд; priority explicit command/update, frozen/poison/timeout deny, single metadata reservation. ACL/transaction/revision сохранены; автоповторов и физических действий нет. 7 lock tests, 8 camera tests и Web smoke PASS. Версия 1.1.36 подготовлена; signed CI, установка и пользовательская приёмка ожидаются.

## 12.12.2026 — универсальная pre-save проверка

База 00c19f1cab77b60583082446c842d8d208a25df3. Новый Web /api/cameras/verify-streams, оба потока независимо; stored/onvif binding, admin/revision recheck, no writes. HTTP MJPEG strict multipart; RTSP TCP/UDP, HTTP FLV, RTMP — embedded Python + FFmpeg in user/network namespace, single selected IP/port TCP relay, bounded unicast receive-only RTP/RTCP UDP, fail closed, no secret argv/log/output. Rust 5 verify tests, Web mock, 4 synthetic transports and HTTPS isolated API smoke PASS. Реальная проверка 5 зарегистрированных камер: 3/5 (6/10 потоков H265), 2 камеры auth_error, 1 из работающих pending Frigate. Без изменения камер/Frigate. Android UI и независимый аудит остаются. Core 1.1.36/Noise 1.1.32 active; signed 1.1.37 candidate not installed.

## 12.12.2026 — Android проверка видеопотоков

База fca5a18c296af46b73f408723dcdf1e5417003ec; v1.1.37 published и установлен. TS-11: добавлен mobile bearer endpoint /api/v1/cameras/verify-streams (общие Web semaphore/VERIFY/cooldown, admin/production/CSRF/revision, no writes). Android 0.5.32: две read-only формы для зарегистрированной и новой камеры, независимые результаты всех пяти транспортов, без показа сохранённых секретов, увеличенный HTTPS timeout только для проверки, lifecycle guard. Rust unit 5 PASS, build 1.1.38 PASS, relay TCP/UDP/FLV/RTMP PASS, Web mock PASS, HTTPS synthetic API Web + mobile PASS (bearer, no auth, CSRF, cooldown, unchanged revision). В первом тесте проверка cooldown была после медленного login и ожидание 429 не выполнялось, login перенесён перед пробой, повторный тест PASS. Не считать APK/phone/Noise actual acceptance выполненной. Не реализованы preview до сохранения, автоматический подбор альтернативных путей и независимый аудит. Production не изменялся.

## 12.12.2026 — компактные карточки камер

База b47bef321aa8faa97613e03133e4ef6437302546. Web-only: компактный онлайн-заголовок, настройки/диагностика со свёрнутыми деталями, сохранены кнопки и предупреждение pending. Имя вместо ID в диагностике, повторная проверка текущей сессии в действиях. Кандидат 1.1.39; Web camera/diagnostics/verify smoke PASS; реальные браузер и установка ожидаются. API, Android, production и Frigate не менялись.

## 12.12.2026 — 1.1.40 camera preview

Base 869d712adfa54b7506d694e6389b83e6012b2073. TS-11: optional preview=true, 2 decoded frames / stream, fixed server BMP 320×180, isolated bounded raw BGR output, concurrent pipe drain, no-store, preview reset. Web vendor/channel hints 1–64, no automatic guesses or credentials retry. Camera save rejects implicit credential reuse at changed endpoint/transport; path tests include this regression. Live MSE stall watchdog/backoff/jitter. Rust 6 unit PASS, debug build 1.1.40 PASS, relay four transports preview PASS, HTTPS fixture and camera path PASS, three Web tests PASS. Combined API/path test exceeded 115s timeout; separate reruns PASS. Actual browser/real camera acceptance pending; no production changes, MAC tracking/automatic enumeration still pending. Candidate signed CI pending.

## 12.12.2026 — интегрированный кандидат Core 1.1.41 / Android 0.5.33

Base d58927fb7d9bc6ccdf214e196df7ed091836f022. MAC optional, same-IP confirmation hint and changed-IP advisory; no automatic endpoint or credential change. ONVIF source-first bounded channel candidates; vendor template selection and pre-save check. TS-17 shared camera marker contract (admin, registry ID, nonarchived, revision), Web selected stream, status freshness and independent grid/single quality; Android map inventory/revision and last frame (not live). Migration preserves MAC. TestRunner integrated into native CI with two workers and existing release gates; no notebook compilation. Local Rust camera 20 + site 1 + migration 3 PASS, build 1.1.41 PASS, Web/runner 13 PASS. Parallel camera_path+verify_streams_api PASS in 74.41s, sum 135.26s. Parallel relay/video API/update/backup 6 PASS in 40.43s. device_order_smoke FAIL on debug HTTPS login read timeout 20s; do not mark passed, leave full CI gate intact. No actual Android compilation, real Web/camera acceptance or production modification. Remember-browser LAN authentication deferred (tool blocked previous attempted implementation; auth unchanged). Full signed CI and release/owner acceptance pending.

## Android 0.5.34 — отдельная вкладка «Камеры»

Core 1.1.41 / Android 0.5.33 CI completed success (48987134779 / 48987134826). В 0.5.33 существовали только кнопки Frigate в интеграциях, не отдельная вкладка. 0.5.34/code 41 добавляет самостоятельную вкладку и пункт меню для admin, список активных записей реестра, имена и состояние из Frigate, просмотр последнего кадра, проверку сохранённых/новых потоков, поиск и диагностику. Запросы вкладки ограничены /cameras и /frigate/status; обновление каждые 20 секунд при открытой вкладке без диалога. Не выдаёт доступ без admin, закрывает диалог при смене вкладки и блокировке. Сохранён прежний API Core, сервер не меняется. Прямой эфир и архив Android по-прежнему не реализованы. Static source/navigation/version checks PASS; Android CI и реальное устройство ещё не проверены.

## 12.12.2026 — пакет 02, Core 1.1.42

Production уже 1.1.41, health ok; краткая read-only диагностика: пять TCP-портов доступны, Frigate четыре камеры (одна 5 FPS, три 0 FPS), одна pending; Docker logs/stats недоступны. Отчёт management/STABILITY-PACKAGE-2026-12-12.md. Оптимизация фоновой диагностики, скрытых Web-вкладок, видимых video tiles, выбора конкретной камеры, MSE play/retry и одновременных запросов хранилища; bounded SQL joins списка/поиска камер с legacy defaults и без извлечения путей. 21 Rust camera unit PASS, debug build PASS, 14 Web PASS, четыре API/relay fixtures PASS. Новые обязательные Web regression в TestRunner. LAN remember-browser, реальная Android/Web приёмка, причины отсутствия видео, применение pending и проверка ресурсов Frigate остаются; не ослаблять авторизацию, не менять камеры без отдельного подтверждения. CI/публикация кандидата пока не подтверждены.

## 12.12 — TS-11: явный выбор учётных данных видео

База `05fc0e32a21db7f7c13a9c2329d9cc296d97d9ec`. Редактор ещё до запроса просит выбрать: применить введённые учётные данные для видео или очистить поля и оставить сохранённые. Проверка и сохранение больше не могут молча проигнорировать введённые данные. ONVIF-пробник по-прежнему может использовать свои введённые данные без их сохранения. Новый JS smoke и пять прежних Web-проверок прошли на Debian.

В рабочем Frigate за окном 15 мин: 1 камера с кадрами и записями, 3 без кадров и с повторяющимся 401 в журнале, ещё 1 активная запись реестра не применена. Причина отказа 401 не сведена к неверному паролю: также возможны пользователь/право RTSP или настройки, которые фактически применены. Подписанный пакет 1.1.42 сверён по закреплённому ключу, проверка целостности и vault на временной копии SQLite прошла. Рабочий Core 1.1.41, ничего не устанавливалось и настройки камер не менялись.

## 13.12.2026 — TS-18, TS-30, TS-32, TS-34

База 4d4dcf886ab607cf6c4a5420928bfdf9de0c02e7. Кандидат 1.1.43. В правилах оповещения выберите включённую камеру с сохранённой актуальной ревизией. Для потери видео задайте «Нет кадров» больше 0,5 и выдержку 60 секунд. Для низкой частоты задайте «Частота кадров» ниже нужного порога. Проверка выполняется каждые 30 секунд при включённых оповещениях и наличии активного правила камеры. Нулевой FPS и неизвестное состояние различаются. Отсутствие статистики не означает восстановление. Правила только уведомляют. Обнаружение объектов и физические действия не проверялись.

В автоматический прогон включён web_camera_credentials_smoke. Исправлен сценарий MJPEG с сохранёнными данными. Все 15 Web-проверок прошли. Тест camera_alerts_only_applied_and_known проверяет фильтрацию реестра, отсутствие повторов и восстановление. Подписанный 1.1.42 проверен отдельно и предшествует исправлению выбора пароля. Перед внедрением кандидата проверить подпись и восстановление, после установки проверить телефон, все потоки и суточную работу. Доверенный вход из LAN пока отсутствует.

## 13.12.2026 — TS-11, восстановление видео

База bb87325. Для RTSP TCP с цифровыми путями /Streaming/Channels/ в 1.1.44 FFmpeg использует локальные потоки go2rtc на loopback внутри Frigate. Основной поток служит для записи, дополнительный для обработки. Без дополнительного потока первый выполняет обе роли. Другие пути и транспорты оставлены без изменений. Проверять отдельно прямое декодирование и фактический FPS после перезапуска. Успешный прямой тест не подтверждает приём NVR. Пароли, адреса и изображения не публиковать. На сервере применена ранее ожидавшая камера. Две камеры из пяти с кадрами, три требуют дальнейшей проверки авторизации.

## 13.12.2026 — Core 1.1.45 и Android 0.5.35

База c19b3ebfc6cbeb181b3b31b420e39bab0c78cb69. На рабочем Core 1.1.41 подтверждены пять камер с кадрами и новыми фрагментами архива, из них одна с записью по движению. Версии приложений в этом разделе относятся к исходникам. Публикацию, установку и приёмку проверять отдельно.

Вход Web с флажком «Запомнить этот браузер» действует до 30 дней. Доступен при прямом подключении из разрешённой частной IPv4-сети. Использовать только на личном устройстве. Смена IP, выход, перезапуск Core или отзыв прав требуют повторного входа. Данные сессии хранятся в памяти. При обратном прокси передавайте Forwarded или X-Forwarded-For, чтобы отключить длительные сессии для таких подключений. Обычный срок 12 часов. Мобильные токены отдельные.

Кадр доступен администратору только для включённой камеры в реестре. Проверка повторяется перед выдачей. В Android откройте снимок на карте или в камерах и включите обновление раз в три секунды. Для проверки остановите обновление и сверните приложение. Эфир и архив в Android остаются открытыми.

Для установки на рабочем узле нужны подтверждение владельца, подписанный пакет, проверка резервной копии и восстановления. После установки запустите от пользователя сервиса в отдельном закрытом каталоге с новым именем отчёта:

    python3 management/soak.py report.jsonl 1.1.45

Проверка идёт 24 часа с интервалом в минуту. Для одного замера добавьте --once. В конце проверьте событие finish и число failed_samples. Отсутствие finish означает незавершённый прогон.

## 13.12.2026 — установка 1.1.45 и публикация Android 0.5.35

Релиз 0a13491ea11366d472c0888e2d87e94ef97abb84. После подтверждения владельца установлены Core и Noise. Проверены подписи, SHA-256, репетиция 38 файлов и совпадение UI. Ключи Noise и перечень клиентов остались прежними. Результаты — 176 тестов Rust, один аппаратный тест пропущен. На опубликованной сборке x86_64 локально прошли 24 из 24 проверок. В изолированной сети на тестовой БД прошла проверка HTTPS сессии на 30 дней, привязки к адресу и отзыва при выходе. В рабочем Web проверена видимость опции в LAN и её отсутствие при пересылке через прокси с X-Forwarded-For.

Все пять камер принимают кадры, за последние 15 минут есть записи всех пяти. Суточный прогон 1.1.45 начат 13.12 в 05:25:54 UTC. Служба пользователя tuyaserver-observe-145-1213. Проверить finish в ~/ts-verify145.*/observe145.jsonl. До этого TS-35 остаётся в работе. Установка APK, реальный вход с телефона, перемещение плиток и работа автообновления на телефоне не подтверждены.

## 13.12.2026 — видеопакет 1.1.46 / Android 0.5.36

Base 000b27b6d. Подготовлены мобильные bearer video endpoints (live HTTPS fMP4, bounded archive MP4 HTTPS/Noise, events); Web prefetch original/compatible и bounded export, opt-in безопасный ONVIF RelativeMove PTZ, список событий объектов. 52 Rust Web unit PASS, debug build PASS, 15 Web PASS, camera_path/video_api/ptz_api PASS; Android/физическая приёмка не подтверждены. Noise live отсутствует, PTZ default off и только mock, лимит mobile MP4 4 MiB. Подробно management/VIDEO-PACKAGE-2026-12-13.md. Рабочий Core 1.1.45 и soak остаются без изменения.

## 13.12.2026 — исправление Android и видеопакет 1.1.47 / 0.5.37

0.5.36 не компилировался: имя параметра lambda конфликтовало с Calendar d в CameraVideo.java:144. Коммит 2c50bb897, Android CI 49078866810 success, APK 0.5.36 опубликован. Кандидат 1.1.47 / 0.5.37: Noise bounded MP4 bursts (не непрерывный поток), mobile PTZ с прежним opt-in и ACL, Web черновик одной прямоугольной зоны и чувствительности, сохранение revision и offline migration. 4 Rust migration tests, 15 Web, 3 combined API fixtures PASS; Core debug build PASS. Java Noise binary interop и APK candidate требуют CI. Реальные PTZ/детекция не включались. Отчёт management/VIDEO-FOLLOWUP-2026-12-13.md.

## TS-20 — Android 0.5.38, 13.12.2026

Коммит a65842b6091a9d5fe06694e4dd72c3d2aa825eea. Подписанный APK опубликован, CI 49085677835 прошёл, SHA-256 совпал. Для проверки откройте «Камеры» под администратором и по очереди включите основной и дополнительный эфир. HTTPS поддерживает поток, Noise использует короткие MP4 с предварительной загрузкой следующего. Возможны задержки. В архиве проверьте выбор даты и времени, ползунок, переходы и паузу. При сворачивании воспроизведение закрывается.

На сервере независимо декодированы H.264 с обоих потоков каждой из пяти камер и по одному архивному MP4 с каждой. Содержимое камер не сохранялось в репозитории. Подписи Core и Noise 1.1.47 проверены, репетиция восстановления 38 файлов прошла, опубликованный Linux x86_64 прошёл 25 проверок. Эти проверки не заменяют проверку на Android. На момент проверки сервер 1.1.46 и Noise 1.1.45, для Noise live-clip требуется Core 1.1.47.
