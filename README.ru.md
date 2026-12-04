<div align="center">

# Synex

**Все ваши серверы в одном окне.**<br>
SSH-терминал, мониторинг в реальном времени, Docker, SFTP и git-деплой в одном desktop-приложении.

[English](README.md) | **Русский**

[![backend](https://github.com/ZeroDDP/Synex/actions/workflows/backend.yml/badge.svg)](https://github.com/ZeroDDP/Synex/actions/workflows/backend.yml)
[![core](https://github.com/ZeroDDP/Synex/actions/workflows/rust.yml/badge.svg)](https://github.com/ZeroDDP/Synex/actions/workflows/rust.yml)
![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Platforms](https://img.shields.io/badge/platforms-Windows%20·%20Linux%20·%20macOS-lightgrey)

<p align="center">
  <a href="https://github.com/ZeroDDP/Synex/releases">
    <img src="https://img.shields.io/github/v/release/ZeroDDP/Synex?include_prereleases&amp;sort=semver&amp;label=Скачать_Synex&amp;color=D35400&amp;style=for-the-badge&amp;logo=github&amp;logoColor=white" alt="Скачать Synex">
  </a>
  <br>
  <sub>Windows · Linux · macOS</sub>
</p>

<!-- TODO(screenshots): главный скриншот или GIF (10–15 с: подключение → живые графики), до 5 МБ
<img src="docs/screenshots/hero.gif" alt="Synex: подключение к серверу и живые метрики" width="100%">
-->

[Возможности](#возможности) · [Архитектура](#архитектура) · [Быстрый старт](#быстрый-старт) · [Настройки](#настройки) · [Разработка](#разработка) · [План](#план) · [Команда](#команда)

</div>

<p align="center">
  <img src="https://raw.githubusercontent.com/ZeroDDP/Synex/main/packaging/assets/synex.webp" alt="Synex demo" width="640">
</p>

---

## Зачем

Чтобы управлять несколькими серверами, обычно держат открытыми терминал, SFTP-клиент,
Docker UI, дашборд мониторинга и папку shell-скриптов. Synex собирает всё это в одно
минималистичное рабочее пространство, и каждая его часть — плагин, который включается и
выключается прямо на работающем приложении.

## Возможности

| | Модуль | Что делает | Backend | UI |
|---|---|---|:---:|:---:|
| 🔐 | **SSH** | Несколько сессий одновременно, у каждой свой терминал; зашифрованное хранилище ключей, сохранённые подключения. Ключ сервера проверяется при первом подключении (TOFU); ключи, которые уже есть в `~/.ssh/known_hosts`, принимаются сами | ✅ | ✅ |
| 📈 | **Мониторинг** | CPU, RAM, диски, сеть и GPU каждого подключённого сервера, в UI дважды в секунду, со средним, минимумом и максимумом за окно | ✅ | ✅ |
| 🔔 | **Алерты** | Пороги CPU, памяти, дисков, температуры GPU и «сервер не отвечает» для каждого подключённого сервера, с историей и отметкой «увидел» | ✅ | 🚧 |
| 📜 | **Логи** | Журнал systemd с фильтрами по юниту, уровню, времени и тексту, файлы логов из `/var/log`, всё вживую | ✅ | 🚧 |
| 🐳 | **Docker** | Контейнеры на сервере: список, запуск, остановка, перезапуск, удаление, логи и live-лог | ✅ | ✅ |
| 📁 | **Файлы** | Двухпанельный SFTP-менеджер: просмотр, загрузка и скачивание файлов и целых папок, сверка SHA-256, прогресс и отмена | ✅ | ✅ |
| 🚀 | **Git** | Репозитории на сервере: статус, история, fetch, pull только перемоткой вперёд и деплой своей командой | ✅ | 🚧 |
| 🧩 | **Плагины** | Каждый модуль — плагин: включается и выключается на ходу, выбор сохраняется после перезапуска | ✅ | — |

✅ готово · 🚧 в работе

<!-- TODO(screenshots): когда экраны будут готовы, по два в ряд
<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/dashboard.png" alt="Dashboard"><p align="center"><sub>Dashboard: живые метрики</sub></p></td>
    <td width="50%"><img src="docs/screenshots/terminal.png" alt="Терминал"><p align="center"><sub>Терминал: несколько сессий</sub></p></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/files.png" alt="Файлы"><p align="center"><sub>Файлы: двухпанельный SFTP</sub></p></td>
    <td width="50%"><img src="docs/screenshots/docker.png" alt="Docker"><p align="center"><sub>Docker: контейнеры и логи</sub></p></td>
  </tr>
</table>
-->

## Архитектура

Микроядро: ядро даёт только платформу, оболочку UI и шину данных. Функции живут в
независимых плагинах, поэтому система растёт, не ломая основу.

```mermaid
flowchart LR
    UI["🖥️ UI<br/>Svelte 5 + Vite"] <-- "REST + WebSocket /ws" --> API["⚙️ Backend<br/>FastAPI · менеджер плагинов · шина данных"]
    API <-- "IPC · MessagePack<br/>named pipe / unix socket" --> W["🦀 Воркер<br/>Rust · tokio · russh"]
    W <-- "SSH / SFTP" --> S[("☁️ Серверы")]
```

| Слой | Папка | Стек | Роль |
|---|---|---|---|
| UI | [`frontend/`](frontend) | Svelte 5, Vite | Экраны, живые графики, терминал |
| Backend | [`backend/`](backend) | Python 3.12, FastAPI, WebSockets, uv | API для UI, плагины, шина данных; запускает воркер и следит за ним |
| Ядро | [`core/`](core) | Rust, tokio, russh, russh-sftp | SSH-сессии, SFTP, метрики серверов |

**Плагины** (`backend/app/plugins/`):

| Плагин | Версия | Зависит от | API |
|---|---|---|---|
| `ssh` | 0.6.0 | — | `/api/ssh` — сессии, команды, командный WebSocket с Ctrl+C, историей и дополнением, интерактивный PTY WebSocket, доверенные ключи серверов |
| `keys` | 0.1.0 | — | `/api/keys` — зашифрованное хранилище SSH-ключей |
| `connections` | 0.1.0 | `ssh` | `/api/connections` — сохранённые серверы |
| `monitor` | 0.2.0 | `ssh` | `/api/monitor` и поток `metrics` в `/ws` |
| `alerts` | 0.1.0 | `monitor` | `/api/alerts` — алерты всех серверов по порогам метрик, события `alert` в `/ws` |
| `logs` | 0.1.0 | `ssh` | `/api/logs` — журнал systemd и файлы логов сервера, WebSocket живого лога |
| `docker` | 0.2.0 | `ssh` | `/api/docker` — контейнеры, логи, WebSocket live-лога |
| `git` | 0.1.0 | `ssh` | `/api/git` — status, log, fetch, pull, deploy |
| `sftp` | 0.1.0 | `ssh` | `/api/sftp` — файлы и папки, передачи с прогрессом в `/ws` |

Любой из них включается и выключается на ходу: `POST /api/plugins/{name}/enable` и `/disable`.

**Безопасность заложена в устройство:** API слушает только `127.0.0.1` и отклоняет
запросы с чужих веб-страниц; SSH-ключи хранятся зашифрованными (мастер-ключ в хранилище
паролей ОС); ключ сервера проверяется перед каждым подключением; пароли не попадают в логи.

Подробнее: [backend/README.ru.md](backend/README.ru.md) (API, плагины, ошибки, тесты) ·
[core/README.md](core/README.md) (протокол воркера).

## Быстрый старт

Нужны **Python 3.12 + [uv](https://docs.astral.sh/uv/)** и **Node.js 22**. Готовый воркер
лежит в репозитории для Windows x64, Linux x64, macOS Intel и Apple Silicon.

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

Запуск в двух терминалах, оба из корня репозитория:

**PowerShell** (Windows):

```powershell
cd backend; uv run python -m app.main     # терминал 1: API на http://127.0.0.1:8000
cd frontend; npm run dev                  # терминал 2: UI на http://localhost:5173
```

**bash** (Linux, macOS):

```bash
cd backend && uv run python -m app.main   # терминал 1: API на http://127.0.0.1:8000
cd frontend && npm run dev                # терминал 2: UI на http://localhost:5173
```

Нет сервера под рукой? Поставьте `WS_FAKE_METRICS=true` в `backend/.env`, и на Dashboard
появится демо-сервер. Проверка: http://127.0.0.1:8000/api/health. Пошаговая инструкция и
решение проблем: **[RUNNING.ru.md](RUNNING.ru.md)**.

### Скачать

Готовые сборки — на [странице выпусков](https://github.com/ZeroDDP/Synex/releases):

| ОС | Файл |
|---|---|
| Windows 10/11 x64 | `Synex-<версия>-windows-x64-setup.exe` (установщик) или `…-windows-x64.zip` |
| Linux x86_64 | `Synex-<версия>-linux-x64.tar.gz`: распаковать, запустить `Synex` (`sh install.sh` добавит в меню) |
| macOS (Apple Silicon / Intel) | `Synex-<версия>-macos-arm64.zip` / `…-macos-x64.zip` с `Synex.app` |

Запуск скачанной сборки, включая проверку подписи и снятие quarantine на macOS, описан в [RUNNING.ru.md](RUNNING.ru.md#запуск-готовой-сборки). Лицензия MIT входит в архив.

## Настройки

Все настройки лежат в `backend/.env`; каждая описана в
[`backend/.env.example`](backend/.env.example). Чаще всего нужны эти:

| Настройка | По умолчанию | Что делает |
|---|---|---|
| `PLUGINS_ENABLED` | `*` | Какие плагины загружать (`*` — все) |
| `WS_FAKE_METRICS` | `false` | Демо-метрики без SSH-сервера |
| `OPENSSH_KNOWN_HOSTS` | `true` | Доверять серверам, ключи которых уже есть в `~/.ssh/known_hosts` |
| `PLUGINS_REMEMBER` | `true` | Плагины, переключённые на ходу, остаются такими после перезапуска |
| `SFTP_FOLDER_LIMIT` | `100000` | Сколько файлов и папок может быть в одной передаче папки |
| `DEBUG` | `false` | Swagger UI на http://127.0.0.1:8000/api/docs |

## Разработка

```text
Synex/
├── backend/        FastAPI-приложение, плагины, тесты (unit и интеграционные с настоящим SSH-сервером)
├── core/           Rust workspace: synex_core (SSH, SFTP, метрики) и synex_worker (IPC-сервер)
├── frontend/       Svelte UI
├── packaging/      Сборщики приложения для Windows, Linux и macOS, иконки, замер памяти
└── .github/        CI workflows
```

**Тесты**

**PowerShell** (Windows):

```powershell
cd backend
uv run ruff check .
uv run ruff format --check .
uv run pytest                       # unit-тесты, идут где угодно
uv run pytest -m integration        # полный цикл: настоящий воркер + SSH-сервер из SYNEX_TEST_SSH_*
cd ..\core
cargo test
```

**bash** (Linux, macOS):

```bash
cd backend
uv run ruff check . && uv run ruff format --check .
uv run pytest                       # unit-тесты, идут где угодно
uv run pytest -m integration        # полный цикл: настоящий воркер + локальный sshd
cd ../core
cargo test
```

**CI** на каждый pull request: lint, тесты backend на Linux, Windows и macOS (и ещё раз с
эмулятором shell), интеграционные тесты с воркером из репозитория и с воркером, собранным
из `core/`, сборка Rust под Linux и Windows.

**Как участвовать:** одна задача — одна ветка (`backend/…`, `core/…`, `frontend/…`),
pull request в `main` с зелёными проверками. Подробнее: [CONTRIBUTING.ru.md](CONTRIBUTING.ru.md).

## План

- [x] SSH-сессии, хранилище ключей, сохранённые подключения, проверка ключа сервера
- [x] Мониторинг в реальном времени: CPU, RAM, диски, сеть, GPU
- [x] Docker: контейнеры и live-логи
- [x] SFTP: файлы и целые папки со сверкой
- [x] Git: pull и деплой
- [x] Менеджер плагинов: модули переключаются на ходу
- [x] UI: терминал, файловый менеджер и экран Docker
- [ ] UI: экран Git и установка внешних плагинов
- [x] Desktop-сборки для Windows, Linux и macOS (v0.1.0)
- [ ] Release Candidate v1.0.0-rc1
- [x] Отмена SSH-команд и SFTP-передач в служебной сессии воркера
- [ ] Сборки воркера под Linux musl
- [ ] Интеграция с AI-ассистентом (v2.0)

<!-- TODO(release): ссылка на CHANGELOG или страницу релизов после v1.0.0-rc1 -->

### Статус команды для 0.7.0

Frontend добавил переходы при навигации, открытии меню и смене состояний. Интерфейс учитывает системную настройку уменьшенного движения. Экран Terminal работает в командном режиме. [PR #78](https://github.com/ZeroDDP/Synex/pull/78)

Все изменения выпуска перечислены в [CHANGELOG](CHANGELOG.ru.md).

| Направление | Сделано | Осталось |
|---|---|---|
| Backend | WebSocket PTY, API нативного выбора ключа и внешних плагинов с тестовым хостом, закрытие PTY, восстановление Docker-логов по курсору, опциональная упаковка хоста и примеры OpenAPI | Принять PTY с интерфейсом, добавить поток системных и файловых логов после поддержки в Core, проверить настоящий хост плагинов |
| Core | Интерактивный PTY и поток событий, Docker Engine через SSH, SFTP и отмена операций | Поток вывода обычных SSH-команд, хост плагинов, переиспользование SFTP-канала и метаданные целей ссылок, UTF-8 на границах чанков Docker, сборка musl |
| Frontend | Отдельные SSH-профили по логину, обновлённые карточки Dashboard и переходы с поддержкой уменьшенного движения | Подключить xterm к PTY и Browse к нативному выбору ключа. Добавить живые Docker-логи, экран Git и установку внешних плагинов |
| Design | В интерфейс вошли визуальные изменения Dashboard и переходы | Проверить переходы с включённым и выключенным уменьшенным движением, описать состояния и управление PTY, уточнить разрешения плагинов, пустые состояния и ошибки |
| Release | 0.6.5 опубликован для четырёх платформ. При обновлении Windows-сборки до 0.7.0 сохранились настройки, ключ и SSH-профиль | Проверить матрицу 0.7.0, нативные диалоги и обновление на Linux и macOS. Подключить Developer ID и нотаризацию |

## Команда

**ZeroDDP** — студенческая команда разработки ПО, Томский политехнический университет (ИШИТР).

| | Роль |
|---|---|
| [Тюстин Данил](https://github.com/Rinneway) | Backend и логика |
| [Блинников Иван](https://github.com/MAGVANCHiK) | Ядро (Rust) |
| [Колесников Илья](https://github.com/Prefifix) | Frontend |
| [Смирных Полина](https://github.com/appolsmirnykh-ship-it) | Дизайн |

## Лицензия

[MIT](LICENSE) © 2026 ZeroDDP
