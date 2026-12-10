# Полная локальная копия пользовательской установки TuyaServer

Для текущей схемы user-systemd используйте `deploy/full-backup-user.py`. Скрипт запускается от владельца службы, не root; необходимы Python 3, OpenSSL и установленное доверенное ядро. Для системной установки /opt и /var/lib используйте отдельную инструкцию: этот скрипт не является заменой native-maintenance.

```sh
umask 077
mkdir -m 700 "$HOME/tuya-private-backups"
python3 deploy/full-backup-user.py capture "$HOME/tuya-private-backups"
python3 deploy/full-backup-user.py verify "$HOME/tuya-private-backups/tuya-full-ИМЯ"
python3 deploy/full-backup-user.py rehearse "$HOME/tuya-private-backups/tuya-full-ИМЯ" "$HOME/tuya-private-backups"
```

Копия включает SQLite через backup API, остальные постоянные файлы каталога данных (включая master.key, OAuth и кэш), TLS, Noise-идентичность и допущенные клиенты, ядро и UI, пользовательские systemd units/drop-ins, действующие ключи доверия и скрипты обновления. WAL/SHM, controller lock и запрос установки не архивируются. Проверяются SHA-256, права, SQLite, vault, аутентификация известных Fernet-файлов, соответствие TLS и Noise-ключей. При изменении источника во время копирования операция отклоняется. Для согласованного снимка всех файлов остановите службы в согласованное окно обслуживания; при работающих службах SQLite согласована отдельно, а остальные файлы не образуют общей транзакции.

`rehearse` восстанавливает файлы во временный отдельный каталог, валидирует их и удаляет тестовую копию; никогда не подменяет рабочую БД, не запускает сохранённые бинарники и не подключается к оборудованию. Полный аварийный перенос на другой хост, внешние файлы конфигурации вне указанных путей, системная установка и запуск восстановленного сервиса требуют отдельной проверки. Копии содержат секреты и не шифруются автоматически; хранить только в приватном каталоге/зашифрованном носителе, не помещать в GitHub, облако или общедоступные каталоги. SHA-256 обеспечивает проверку повреждений, не заменяет аутентификацию копии от противника с доступом на запись.

## Ежедневное резервирование user-systemd
Установить оба Python-скрипта из deploy в приватный каталог ~/.local/share/tuyaserver-backup-tools с правами 0700 на каталог и 0600 на файлы. Установить tuyaserver-backup.service и tuyaserver-backup.timer в ~/.config/systemd/user, затем выполнить systemctl --user daemon-reload, systemctl --user start tuyaserver-backup.service, systemctl --user enable --now tuyaserver-backup.timer. Проверка: systemctl --user show tuyaserver-backup.service -p Result -p ExecMainStatus; systemctl --user list-timers tuyaserver-backup.timer. Таймер daily persistent, задержка до 15 минут; при работе user manager пропущенный запуск догоняется. Хранится до семи успешно проверенных снимков в отдельном закрытом каталоге ~/.local/share/tuyaserver-daily-backups; старые ручные копии и невалидные снимки не удаляются. Каждый запуск создаёт копию, проверяет контрольные суммы и восстанавливает в отдельный каталог; при ошибке не сокращает набор копий. Скрипты и units также архивируются. Перенос на другой хост и внешнее зашифрованное хранилище остаются отдельными задачами.
