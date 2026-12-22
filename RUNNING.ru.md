# Запуск Synex

[English](RUNNING.md) | **Русский**

Как поставить и запустить приложение на своей машине: backend и UI вместе. Подробности
по backend: [backend/README.ru.md](backend/README.ru.md).

## Из чего состоит

| Часть | Папка | Адрес | Что делает |
|---|---|---|---|
| backend | `backend/` | http://127.0.0.1:8000 | FastAPI: API, WebSocket `/ws`, плагины (SSH, ключи, подключения, мониторинг, файлы SFTP, Docker, Git) |
| воркер | `core/` | — | Rust-программа `synex_worker`: SSH, SFTP и метрики серверов. Backend запускает её сам |
| UI | `frontend/` | http://localhost:5173 | Svelte + Vite. Ходит в backend по WebSocket `/ws` и HTTP |

Готовый воркер лежит в репозитории для Windows x64 и Linux x86_64. На macOS, ARM и
старом Linux его нужно собрать (см.
[Воркер на macOS, ARM и старом Linux](#воркер-на-macos-arm-и-старом-linux)).

## Запуск готовой сборки

Скачайте архив своей ОС и архитектуры со страницы [GitHub Releases](https://github.com/ZeroDDP/Synex/releases). Сверьте SHA-256 с `SHA256SUMS.txt` из того же релиза. Лицензия Synex MIT включена в сборку и не требует активации.

- **Windows 10/11 x64.** Имя файла заканчивается на `windows-x64.zip` или `windows-x64-setup.exe`, если выпущен установщик. Распакуйте ZIP целиком и запустите `Synex.exe` либо установите приложение. Для окна нужен WebView2. Вариант с браузером запускается командой `& .\Synex.exe --browser`. Windows может показать предупреждение SmartScreen для сборки без Authenticode.
- **Linux x86_64.** На Ubuntu 22.04, Debian 12 и совместимых системах распакуйте `linux-x64.tar.gz`. Установите GTK и WebKitGTK из пакетов дистрибутива, затем запустите `./Synex` из распакованной папки. Откроется отдельное окно. Команда `sh install.sh` добавляет ярлык в меню. Для ARM или другой libc соберите воркер на целевой системе и запустите Synex из исходников.
- **macOS.** `macos-arm64.zip` предназначен для Apple Silicon, `macos-x64.zip` — для Intel. CI собирает и проверяет обе версии на macOS 15. Распакуйте ZIP. При обновлении закройте Synex и переместите старый `Synex.app` из Applications. Данные приложения хранятся отдельно.

На Debian и Ubuntu выполните один раз:

```bash
sudo apt install libgirepository-1.0-1 gir1.2-gtk-3.0 gir1.2-webkit2-4.1
```

В графической сессии запускайте `./Synex` без параметров. Для браузера укажите `./Synex --browser`. Если графическая среда или WebKitGTK недоступны, откройте `http://127.0.0.1:8000` вручную, пока Synex запущен.

Для официальной macOS-сборки, контрольную сумму которой вы сверили, выполните от своего пользователя:

```bash
mv "$HOME/Downloads/Synex.app" /Applications/
codesign --verify --deep --strict --verbose=2 /Applications/Synex.app
xattr -dr com.apple.quarantine /Applications/Synex.app
open /Applications/Synex.app
```

Выполняйте команды по очереди и продолжайте после успешной проверки подписи. Если у пользователя нет прав записи в `/Applications`, можно использовать `~/Applications`, заменив путь во всех командах. Запускайте GUI из пользовательской сессии без `sudo`.

При сбое запустите внутренний бинарник и проверьте сборку:

```bash
app=/Applications/Synex.app
"$app/Contents/MacOS/Synex" --version
file "$app/Contents/MacOS/Synex"
lipo -info "$app/Contents/MacOS/Synex"
codesign -dv --verbose=4 "$app"
codesign --verify --deep --strict --verbose=2 "$app"
spctl -a -vvv -t exec "$app"
xattr -l "$app"
```

Если версия печатается, бинарник запускается: проверьте LaunchServices, Gatekeeper и журнал `~/Library/Application Support/Synex/logs/synex.log`. Если появляется `Killed: 9`, первым делом проверьте подпись. `dyld` с `incompatible architecture` указывает на архитектуру приложения или библиотеки. Для сборки с ad-hoc-подписью `spctl` может отклонить приложение даже при успешной проверке `codesign`; доверенный запуск для дистрибуции требует Developer ID и нотаризации.

## Что установить

| Программа | Зачем | Проверка |
|---|---|---|
| Python 3.12 и [uv](https://docs.astral.sh/uv/getting-started/installation/) | backend | `uv --version` |
| [Node.js](https://nodejs.org/) 22.12+ с npm | UI | `node --version` |
| Git | код | `git --version` |
| [Rust](https://rustup.rs/) (cargo) | только если готовый воркер не подходит | `cargo --version` |

Python 3.12 uv поставит сам при первом `uv sync`, если его нет.

## Первый запуск (один раз)

**PowerShell** (Windows):

```powershell
git clone https://github.com/ZeroDDP/Synex.git
cd Synex\backend
uv sync
Copy-Item .env.example .env
cd ..\frontend
npm ci
cd ..
```

**bash** (Linux, macOS):

```bash
git clone https://github.com/ZeroDDP/Synex.git
cd Synex/backend
uv sync
cp .env.example .env
cd ../frontend
npm ci
cd ..
```

`uv sync` ставит зависимости backend в `backend/.venv`, `npm ci` ставит зависимости UI
в `frontend/node_modules` строго по `package-lock.json`. Обе папки в git не попадают.

## Запуск

Нужны два терминала, оба из корня репозитория.

Терминал 1, backend:

**PowerShell** (Windows):

```powershell
cd backend
uv run python -m app.main
```

**bash** (Linux, macOS):

```bash
cd backend
uv run python -m app.main
```

Backend готов, когда в логе появилось `Application startup complete` и
`Uvicorn running on http://127.0.0.1:8000`. Проверка: откройте
http://127.0.0.1:8000/api/health, там `"status": "ok"` и `"connected": true` у воркера.

Терминал 2, UI:

**PowerShell** (Windows):

```powershell
cd frontend
npm run dev
```

**bash** (Linux, macOS):

```bash
cd frontend
npm run dev
```

Откройте http://localhost:5173. Dev-сервер должен работать именно на порту 5173:
backend пускает страницы UI только с http://localhost:5173 и http://127.0.0.1:5173.

Остановка: Ctrl+C в обоих терминалах. Backend при остановке закрывает SSH-сессии и
останавливает воркер.

### Как приложение (одно окно, без dev-сервера)

Соберите UI один раз и запустите лаунчер: он запускает backend, backend отдаёт собранный
UI, и тот открывается в окне (с pywebview) или в браузере.

**PowerShell** (Windows):

```powershell
cd frontend
npm run build
cd ..\backend
uv run python -m app.desktop             # --browser: всегда браузер; --headless: без UI
```

**bash** (Linux, macOS):

```bash
cd frontend
npm run build
cd ../backend
uv run python -m app.desktop             # --browser: всегда браузер; --headless: без UI
```

Готовые сборки для Windows, Linux и macOS и как их собрать:
[packaging/README.ru.md](packaging/README.ru.md).

## Что уже работает

UI подключается к потоку `/ws` и показывает на Dashboard метрики серверов с открытой
SSH-сессией. Terminal и Files работают с активным SSH-подключением; Files запрашивает только текущий каталог.

В Files выберите активную SSH-сессию. Используйте строку пути или `..`, чтобы перейти выше. Через **+ → Upload file** можно выбрать файлы на компьютере. Перетащите их на таблицу для загрузки в открытый каталог или на строку папки для загрузки туда. Чтобы переместить удалённый файл или папку, перетащите строку на целевой каталог в дереве, таблице или строке пути. Если имя занято, операция вернёт конфликт (HTTP 409).

Кнопка скачивания в строке файла открывает системный диалог сохранения в desktop-окне. После выбора пути ход загрузки показывается в Files. Отмена закрывает диалог без запуска передачи. Если имя занято, выберите другое. При запуске с `--browser` файл сохраняет браузер.

Backend проверяется и без UI:

- http://127.0.0.1:8000/api/health: состояние backend и воркера;
- http://127.0.0.1:8000/api/plugins: какие плагины загружены. Плагин выключается и
  включается без перезапуска backend: `POST /api/plugins/docker/disable` и
  `POST /api/plugins/docker/enable` (из Swagger; в PowerShell
  `Invoke-RestMethod -Method Post http://127.0.0.1:8000/api/plugins/docker/disable`, в bash
  `curl -X POST http://127.0.0.1:8000/api/plugins/docker/disable`). Выбор запоминается:
  после перезапуска backend выключенный плагин остаётся выключенным;
- с `DEBUG=true` в `backend/.env` на http://127.0.0.1:8000/api/docs есть Swagger: там
  можно сохранить подключение (`POST /api/connections`), открыть SSH-сессию
  (`POST /api/connections/{id}/connect`; первый раз ответ 409 с отпечатком ключа
  сервера: подтвердите его через `POST /api/ssh/known-hosts` и подключитесь снова),
  выполнить команду
  (`POST /api/ssh/sessions/{id}/exec`), посмотреть файлы сервера
  (`GET /api/sftp/sessions/{id}/list`) и контейнеры
  (`GET /api/docker/sessions/{id}/containers`);
- поток для UI: в консоли браузера на странице http://127.0.0.1:8000/api/health

  ```js
  const ws = new WebSocket("ws://127.0.0.1:8000/ws");
  ws.onmessage = (e) => console.log(JSON.parse(e.data));
  ```

  Метрики (`metrics`) идут каждые 500 мс; серверы в них появляются, когда к ним
  открыта SSH-сессия. Без SSH-сервера: `WS_FAKE_METRICS=true` в `backend/.env`,
  тогда в потоке есть тестовый сервер `demo.synex.local`.

### Приватный SSH-ключ

В форме SSH можно указать абсолютный путь к ключу в поле **SSH Key** и при необходимости ввести **Passphrase**. В браузере **Browse** использует выбор файла. При выборе из браузера ключ импортируется в хранилище, если браузер не возвращает локальный путь. Desktop предоставляет [нативный JS API](packaging/README.ru.md#нативный-выбор-ssh-ключа) для подключения кнопки Browse.

Чтобы открыть приложение на другом loopback-порту, передайте `--port 8123`. Явный аргумент имеет приоритет над `PORT` в окружении и `synex.env`.

### Git на удалённом сервере

Включите плагин Git и откройте SSH-сессию. Маршруты находятся под `/api/git/sessions/{id}`. Git выполняется на сервере, поэтому на нём нужен установленный Git и доступ к remote. Ключ, которым Synex подключился к SSH-серверу, не передаётся процессу Git. При `DEBUG=true` маршруты status, log, fetch, pull и deploy доступны в Swagger по адресу `/api/docs`.

Например, `/api/git/sessions/{id}/status?path=%7E%2Fapp` вернёт статус `~/app`. Fetch обновляет сведения о ветках remote. Pull и deploy выполняют `git pull --ff-only`. После pull деплой может исполнить доверенную команду в каталоге репозитория. Смотрите `ok`, `command.exit_code` и `command.timed_out`, в том числе при HTTP 200.

`GIT_TIMEOUT` задаёт лимит каждой Git-команды в status, log, fetch и pull. Воркер принимает целые секунды от 1 до 3600. Для Git-команд внутри deploy действует лимит воркера в 120 секунд. Поле `timeout` запроса deploy относится к дополнительной команде.

### Деплой Docker

Установите на сервере Docker Engine и Docker Compose v2. Пользователю SSH нужен доступ к Docker, а серверу — доступ к реестру образов или Git-репозиторию. Учётные данные для приватного источника настраиваются на сервере.

В Synex откройте SSH-сессию и перейдите в **Docker → Deploy**. Выберите образ из реестра или Git-репозиторий с веткой и Dockerfile. Укажите имя контейнера и при необходимости порты, переменные окружения, точки монтирования и политику перезапуска. Проверьте настройки и нажмите **Start deploy**. Мастер покажет результат каждого шага после завершения запроса. После успешного деплоя проверьте контейнер и его логи на экране Docker.

Чтобы развернуть существующий Compose-проект из каталога на сервере, вызовите `POST /api/docker/sessions/{id}/deploy`. Мастер использует `POST /api/docker/sessions/{id}/deploy/container`. В обоих ответах проверяйте `ok` и каждый элемент `steps`, в том числе при HTTP 200. При `DEBUG=true` и включённом плагине Docker маршруты доступны в `/api/docs`, а схема — в `/api/openapi.json` на порту backend.

### API интерактивного SSH-терминала

Откройте SSH-сессию и выберите её в **Terminal**. Во вкладке запустится оболочка сервера. В Bash стрелки ↑ и ↓ листают историю, а ← и → перемещают курсор. Чтобы проверить ввод пароля, выполните `sudo -v` на тестовой учётной записи с правом sudo. Права и запрос пароля определяет сервер. Ctrl+C прерывает запущенную программу.

В v0.8.6 при возврате на другую вкладку терминал запускает оболочку заново. После закрытия последней вкладки PTY может остаться подключённым. Чтобы закрыть PTY, введите `exit` перед закрытием вкладки.

Для прямого доступа через WebSocket запустите Synex с комплектным или актуальным воркером Core, откройте SSH-сессию и подключитесь к `/api/ssh/sessions/{id}/pty?cols=80&rows=24`. Старый воркер вернёт `ssh_pty_unsupported`. По умолчанию мастер-ключ хранилища SSH берётся из Windows Credential Manager, macOS Keychain или Linux Secret Service.

После события `started` отправляйте `{"type":"input","data":{"data":"ls\r"}}` или `{"type":"resize","data":{"cols":100,"rows":30}}`. Передавайте `output.data.data` напрямую в терминал. Ctrl+C передаётся строкой `"\u0003"` в сообщении ввода. `{"type":"close"}` закрывает терминал. Причина приходит в финальном событии `closed`. Отключение WebSocket освобождает терминал и оставляет исходную SSH-сессию открытой. На одну SSH-сессию допускается одно подключение к интерактивному терминалу. Командный WebSocket `/api/ssh/sessions/{id}/ws` сохраняет историю и повтор вывода.

При ошибке `worker_timeout` на закрытии PTY его служебное подключение освобождается. Терминал можно открыть заново, пока исходная SSH-сессия активна. Интерфейс учитывает системную настройку уменьшенного движения. При запуске в браузере настройка передаётся браузером.

### Внешние плагины

API пакетов доступен в Swagger по адресу `/api/docs` при `DEBUG=true`. Если совместимый хост настроен, отправьте локальный пакет полем `file` в `POST /api/external-plugins/inspect`. Используйте полученный `preview_id` для установки или обновления. Перед включением плагина или выдачей прав для сервера прочитайте его карточку.

В `/ws` событие `external_plugin.status` содержит `id` и `state`. Событие `external_plugin.call` передаёт `id`, `call_id` и `status`. После переподключения обновите карточку и запросите состояние активного вызова через `GET /api/external-plugins/{plugin}/calls/{call_id}`. REST возвращает результат или ошибку.

Клиент Docker-логов восстанавливает поток с `since=next_since`. При восстановлении курсор имеет приоритет над `tail`. Поле `truncated` означает, что выдача достигла лимита истории.

## Настройки

`backend/.env` (образец и описание всех настроек: `backend/.env.example`). Пустое
значение означает значение по умолчанию. Главное:

| Настройка | По умолчанию | Что делает |
|---|---|---|
| `PORT` | `8000` | Порт backend |
| `PLUGINS_ENABLED` | `*` | Плагины; `*` значит все. Если в старом `.env` осталось `ssh,keys,monitor`, замените на `*` |
| `UI_DEV_SERVER` | `true` | Пускать UI с http://localhost:5173 и http://127.0.0.1:5173 |
| `ALLOWED_ORIGINS` | пусто | Другие адреса, с которых UI ходит в backend |
| `WS_FAKE_METRICS` | `false` | Тестовые метрики без SSH-сервера |
| `DEBUG` | `false` | Подробные логи и Swagger на http://127.0.0.1:8000/api/docs |
| `KEYSTORE_MASTER_KEY` | пусто | Только где нет системного хранилища паролей (headless Linux, CI) |

После изменения `.env` перезапустите backend.

## Воркер на macOS, ARM и старом Linux

Backend выбирает бинарник из `backend/app/core/target/release/` (Windows x64, Linux x64, macOS Intel и Apple Silicon). Для других платформ соберите воркер из исходников.

**PowerShell** (Windows):

```powershell
cd core
cargo build --release
```

**bash** (Linux, macOS):

```bash
cd core
cargo build --release
```

Backend сам находит `core/target/release/synex_worker` и берёт самую свежую сборку.
Какой файл запущен, видно в логе backend (`Rust worker started`, `path`).

## Проверки перед коммитом

**PowerShell** (Windows):

```powershell
cd backend
uv run ruff check .
uv run ruff format --check .
uv run pytest
cd ..\frontend
npm run build
```

**bash** (Linux, macOS):

```bash
cd backend
uv run ruff check . && uv run ruff format --check . && uv run pytest
cd ../frontend
npm run build
```

Интеграционные тесты backend: `uv run pytest -m integration` (на Linux и macOS тесты сами
запускают локальный OpenSSH-сервер `sshd`; на Windows нужен SSH-сервер в
`SYNEX_TEST_SSH_*`, см. [backend/README.ru.md](backend/README.ru.md#тесты)). Проверки
backend в GitHub Actions идут сами на каждый PR.

## Если что-то не работает

| Что видно | Причина и что делать |
|---|---|
| http://127.0.0.1:8000/api/health не открывается | Backend не запущен или упал при старте: смотрите его терминал |
| `npm run dev` запустился на 5174 или другом порту | Порт 5173 занят другим dev-сервером. Закройте его: backend пускает UI только с 5173 (или добавьте адрес в `ALLOWED_ORIGINS`) |
| Backend: `Invalid settings in backend/.env` | В `.env` неверное значение; в сообщении названа настройка. Исправьте или очистите её |
| В логе backend `forbidden_origin` | UI открыт не с http://localhost:5173 (или http://127.0.0.1:5173). Откройте этот адрес или добавьте свой в `ALLOWED_ORIGINS` |
| В `/api/plugins` нет `connections`, `docker`, `git`, `sftp` | В `backend/.env` старый `PLUGINS_ENABLED`: поставьте `*` |
| Плагин есть в `PLUGINS_ENABLED`, но в `/api/plugins` он `disabled` | Его выключили через `POST /api/plugins/<имя>/disable` в один из прошлых запусков. Включите его (`/enable`) или удалите `plugins.json` (где он лежит, см. строку про `plugin_disabled`) |
| Подключение отвечает 409 `ssh_host_key_unknown` | Так и должно быть при первом подключении к серверу: воркер подключается только к серверу с подтверждённым ключом. Серверы, к которым вы уже подключались через `ssh` (их ключ есть в `~/.ssh/known_hosts`), подключаются без подтверждения. Сверьте отпечаток из ответа (на сервере: `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`) и подтвердите его: `POST /api/ssh/known-hosts`, затем подключитесь снова |
| Подключение отвечает 409 `ssh_host_key_mismatch` | Ключ сервера сменился: сервер переустановили или это подмена. Не подключайтесь, пока не выясните причину. Если смена ожидаемая, подтвердите новый ключ: `POST /api/ssh/known-hosts` с `replace: true` |
| Подключение отвечает 409 `ssh_host_key_revoked` | Ключ сервера помечен как отозванный (`@revoked`) в `known_hosts` OpenSSH на этом компьютере (файл и строка названы в `detail`). Не подключайтесь: выясните, почему ключ отозван |
| Модуль отвечает 404 `plugin_disabled` | Его выключили на ходу, и backend это помнит после перезапуска: `POST /api/plugins/<имя>/enable`. Вернуть набор из `PLUGINS_ENABLED` целиком: удалите `%LOCALAPPDATA%\Synex\plugins.json` (Linux: `~/.local/share/synex/plugins.json`, macOS: `~/Library/Application Support/Synex/plugins.json`) и перезапустите backend |
| Файлы: 502 `sftp_unavailable` и в тексте `synex_worker build has no SFTP` | Старая сборка воркера без SFTP. Обновите репозиторий (`git pull`) или соберите воркер (`cargo build --release` в папке `core/`, см. [Воркер на macOS, ARM и старом Linux](#воркер-на-macos-arm-и-старом-linux)), затем перезапустите backend |
| Файлы: 502 `sftp_unavailable` и в тексте `Subsystem sftp` | На сервере выключен SFTP: добавьте в `/etc/ssh/sshd_config` строку `Subsystem sftp internal-sftp` и перезапустите sshd |
| Git: 503 `git_worker_unsupported` | Проверьте путь воркера в логе запуска. Обновите бинарник из репозитория или укажите актуальную сборку через `RUST_EXECUTABLE_PATH_WIN32` либо `RUST_EXECUTABLE_PATH_UNIX`. Перезапустите Synex. |
| Linux: `GLIBC_… not found` | Готовый воркер не подходит: соберите его (`cargo build --release` в папке `core/`, см. [Воркер на macOS, ARM и старом Linux](#воркер-на-macos-arm-и-старом-linux)) |
| macOS: воркер сразу завершается с кодом -9 | Карантин macOS: `xattr -d com.apple.quarantine <путь к synex_worker>` или соберите воркер сами |
| `keystore_unavailable` | Нет системного хранилища паролей: задайте `KEYSTORE_MASTER_KEY` (как сгенерировать, написано в `backend/.env.example`) |
| Windows: backend не подключается к воркеру после запуска через `uvicorn --reload` | Запускайте только `uv run python -m app.main`: с `--reload` и `--workers` Named Pipe к воркеру не работает |
