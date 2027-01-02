# HomeAiServer — переход с TuyaServer

## Подтверждённое состояние

02.01 17:45 UTC+3: Core/Web/Noise 1.1.92 (commit 7bacded4a5fde01c4fc3a5f3a988cfd955d2e4f7, Native CI 53310957851 PASS) установлен штатным обновителем; подписанный stage SHA-256 5d2180fe83dba52e4e46068a62809863facd31cb6b9f01688d2ec0ca37821adb проверен. Пользователь подтвердил новое компактное Web-меню («Во нормально»). HTTPS фактически отдаёт 7 разделов и контекстные вкладки; Core/Noise/Edge active, NRestarts=0, health 1.1.92, SQLite schema 22 quick_check OK, vault OK, API без входа 401/чужой Host 403, 27 view-only grants, 6/6 камер с положительным FPS. Свежий полный backup 47/47, rehearsal SQLite/vault/TLS/Noise/Edge PASS, 1 backup и 1 rollback; новый отдельный cold-start кандидата не проведён до уже состоявшейся штатной установки. Физических команд 0. Скрипт GitHub fetch с numeric API установлен после проверки исходника SHA-256 3b9f710d24b96e9791d4d9e13332ed23fb810389d5da23a92c2f5c65d049bf4d, 2 retention-теста PASS, API 100 релизов/1 556 560 байт, штатный fetch Result=success; сохранена одна предыдущая копия. Android 0.5.101 (108), commit 0a1334a8aff26a242cc98a2fd92b6d003416ae3a, CI 53309229678 PASS, два идентичных APK alias SHA-256 2a462b61886fbb25b617f5583670254a4d46525f2efd82ad6613b918d4b8c159, ZIP и v2/v3 подпись подтверждены, ссылка владельцу передана. Реальная проверка Android ожидается; GitHub пока не переименован.

На изолированной копии AI-Server: API по ID HTTP 200 (100 выпусков, включая текущие серверный и Android); Web 19/19 PASS, Android source/map lifecycle PASS, JVM UpdatePolicyTest PASS (оба пути репозитория и оба имени APK, отклонение посторонних URL), build.py --check, check_plan.py, py_compile и git diff --check PASS. Полный Native/Android CI ожидается.


Владелец выбрал новое название 02.01.2027. Это продолжение того же проекта, а не новый репозиторий, новая учётная запись или другой умный дом.

## Этап 1: совместимый выпуск до переименования GitHub
- Android 0.5.99 (106) и Core/Web/Noise 1.1.90 меняют отображаемое имя на HomeAiServer. Прежняя версия Android отвергает HTTP redirect API и допускает только прежний URL релиза; старый Core также не следует redirect API.
- Проверенный стабильный API: https://api.github.com/repositories/1475212160/releases?per_page=100 . Android допускает только два точных пути репозитория одного владельца и два фиксированных имени APK. SHA-256, размер, номер версии, applicationId и подпись проверяются как раньше.
- Один подписанный APK публикуется под двумя именами: HomeAiServer.apk и TuyaServer.apk (побайтно совпадают). Старые Linux-пакеты и их имена сохранены для существующего обновителя.
- Независимый скрипт fetch обновить после проверки встроенного обновителя и перед сменой имени GitHub; он не входит в tar-пакет Core.

## Этап 2: смена имени GitHub
- Только после CI, подписанных релизов, cold-restore и проверки обновления установленных Android/серверов. Старым телефонам, пропустившим переходный APK, потребуется ручная установка подписанного файла. Не переиспользовать имя TuyaServer для другого репозитория, иначе GitHub redirect перестанет работать.
- Переименовать тот же ID 1475212160, не создавать новый репозиторий и ветки. Проверить новый и старый URLs, history/tags/releases, workflow secrets без просмотра значений, новую публикацию и обновление. Обновить актуальные ссылки и origin; исторические ссылки будут перенаправлены. Проверить что автоматизированные инструменты обращаются к тому же repository ID.
- Переименовать видимые названия сервера, установочные инструкции, ярлыки и бренд Edge, не разрывая mTLS; идентификаторы технического протокола сохраняют обратную совместимость.

## Не изменять при смене бренда
Android applicationId/namespace org.tuyaserver.mobile, signing keys, provider, PIN/Noise AAD, keystore aliases и Noise prologue; серверную БД, schema 22, master key, TLS, mTLS CA/CN, ACL, адреса, порты, службы systemd, пути существующих данных и резервных копий. Имена внутренних файлов остаются контрактами совместимости; при необходимости отдельная проверенная миграция с откатом. Интеграция Tuya и протоколы сохраняют свои названия.

Логотип утверждён владельцем. Утверждённый владельцем логотип: золотой контур дома, два ряда сервера и индикаторы на графитовом фоне. Core/Web/Noise 1.1.91 и Android 0.5.100 (107): Web, favicon/PWA 192/512, Android legacy/adaptive и экран входа. SVG: assets/branding/HomeAiServer-icon.svg. Сохранены applicationId, подпись, адреса обновления, данные и протоколы; CI и установка кандидатов ожидаются. Не заменять неподтверждёнными сборками работающий сервер.

Источники: [GitHub — Rename repository](https://docs.github.com/en/repositories/creating-and-managing-repositories/renaming-a-repository), [Android — applicationId](https://developer.android.com/build/configure-app-module).
