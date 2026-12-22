# Synex Worker — Документация по использованию

> English version: [README.md](README.md)

## 1. Общее описание

**Synex Worker** (`synex_worker.exe` / `synex_worker`) — Rust-бинарник, SSH/SFTP-ядро приложения Synex. Он запускается как дочерний процесс Python-бэкенда и общается с ним через IPC (межпроцессное взаимодействие).

**Ключевые особенности:**

- Бинарник **ничего не делает** при старте, кроме открытия IPC-канала.
- SSH-подключение происходит **только после команды `ssh_connect`** от Python.
- Одна SSH-сессия переиспользуется для всех команд (без повторной авторизации).
- Проверка ключа сервера по схеме **TOFU** (доверяем при первом подключении, дальше сверяем отпечаток), см. раздел 5.1.
- Код возврата команды (`exit_code`) берётся из SSH-протокола, а при убийстве сигналом равен `128 + номер сигнала`.
- Все ошибки возвращаются в ответе, бинарник не должен падать (no panic).

Действия Docker описаны в разделе 10. В Files 0.8.2 загрузка и перемещение перетаскиванием используют существующие `sftp_upload_file` и `sftp_move_file`. В выдаче `sftp_stat` размер ссылки относится к самой ссылке. Тип и размер цели требуют отдельной проверки. Задачи по SFTP перечислены в разделе 9.

## 2. Поддержка платформ и транспорт

Бинарник автоматически выбирает транспорт в зависимости от ОС:

| Платформа         | Основной транспорт | Переменная окружения   | Fallback                            |
| ----------------- | ------------------ | ---------------------- | ----------------------------------- |
| **Windows**       | Named Pipe         | `RUST_IPC_PIPE_NAME`   | TCP на `RUST_IPC_TCP_FALLBACK_PORT` |
| **Linux / macOS** | Unix Domain Socket | `RUST_IPC_SOCKET_PATH` | TCP на `RUST_IPC_TCP_FALLBACK_PORT` |

**Порядок инициализации:**

1. Бинарник читает переменные окружения.
2. Пытается открыть основной транспорт для текущей ОС.
3. Если не получилось — падает на TCP `127.0.0.1:<порт>`.

Unix-сокет создаётся с правами `0600`: к нему имеет доступ только владелец.

## 3. Переменные окружения

Все переменные **опциональны**. Если не заданы — используются значения по умолчанию.

| Переменная                   | Описание                       | По умолчанию                                 |
| ---------------------------- | ------------------------------ | -------------------------------------------- |
| `RUST_BRIDGE_MODE`           | Режим работы (всегда `ipc`)    | `ipc`                                        |
| `RUST_IPC_SOCKET_PATH`       | Путь к Unix-сокету (Linux/Mac) | `/tmp/synex_worker.sock`                     |
| `RUST_IPC_PIPE_NAME`         | Имя Named Pipe (Windows)       | `\\.\pipe\synex_worker`                      |
| `RUST_IPC_TCP_FALLBACK_PORT` | Порт для TCP fallback          | `9100`                                       |
| `RUST_EXECUTABLE_PATH_UNIX`  | Путь к бинарнику на Unix       | `./app/core/target/release/synex_worker`     |
| `RUST_EXECUTABLE_PATH_WIN32` | Путь к бинарнику на Windows    | `./app/core/target/release/synex_worker.exe` |

**Пример установки в Python:**

```python
import os

env = os.environ.copy()
env["RUST_IPC_PIPE_NAME"] = r"\\.\pipe\synex_worker"
env["RUST_IPC_TCP_FALLBACK_PORT"] = "9100"
env["RUST_EXECUTABLE_PATH_WIN32"] = "./app/core/target/release/synex_worker.exe"
```

## 4. Протокол IPC

### 4.1. Физический уровень: фрейминг

Все сообщения передаются в формате **Length-Prefixed**:

```
[4 байта: длина payload в Big-Endian] [N байт: MessagePack payload]
```

**Почему так:** MessagePack — бинарный формат, внутри него могут встречаться байты `0x0A` (перенос строки) и `0x00`. Делить сообщения по `\n` нельзя.

**Лимит размера кадра:** `16 MiB` (`MAX_FRAME_LEN` в `synex_worker/src/main.rs`). Если заголовок объявляет больший размер, воркер:

1. отвечает `{"id": "", "status": "error", "payload": {"stderr": "frame too large: N bytes", ...}}`;
2. закрывает IPC-соединение.

Тело кадра при этом не читается. После такого ответа соединение нужно открыть заново.

### 4.2. Формат данных: MessagePack

Используется **MessagePack в режиме map** (словарь):

- На стороне Rust: `rmp_serde::to_vec_named(&resp)` — словарь с именами полей.
- На стороне Python: `msgpack.unpackb(data, raw=False)` — `dict`, строки как `str`.

⚠️ **Если использовать `to_vec` (без `_named`)**, Python получит список вместо словаря, и `response["status"]` упадёт.

### 4.3. Схема запроса (Python → Rust)

```json
Request {
    id: String,           // ID запроса. Для ssh_connect становится ID сессии
    action: String,       // тип действия
    payload: { ... }      // зависит от action
}
```

Общие поля `payload` для всех действий: `command`, `connection`, `remote_path`, `local_path`, `destination_path`, `session_id` (PTY), `target_id` (только для `cancel`). Остальные поля конкретного действия — в разделе 5 и разделе 8.

### 4.4. Схема ответа (Rust → Python)

```json
Response {
    id: String,           // тот же ID, что в запросе
    status: String,       // "ok" или "error" (см. ниже)
    payload: {
        stdout: String,   // вывод действия
        stderr: String,   // текст ошибки; у ошибок начинается с кода (см. раздел 7)
        exit_code: i32    // код возврата команды (0 = успех)
    }
}
```

**Смысл `status`:**

- `"ok"` — действие выполнено. Для `ssh_exec` это значит, что SSH отработал; реальный результат команды — в `exit_code`. Ненулевой `exit_code` при `"ok"` — нормальная ситуация.
- `"error"` — действие не выполнено (нет сессии, неверный payload, ошибка SFTP, проблема с ключом сервера и т.д.). Причина — в `stderr`.
- `"cancelled"` — действие остановлено действием `cancel` (см. 5.5). Приходит только от того действия, которое отменяли, под его исходным `id`.

Единый статус успеха — `"ok"` во всех действиях (включая SFTP).

**Несколько ответов на одном соединении:** воркер читает IPC и выполняет действия независимо. Пока `ssh_exec` или SFTP-передача ещё работают, по тому же соединению уже можно отправить `cancel` (и любые другие быстрые действия). Ответы приходят по мере готовности и различаются по `id`, поэтому клиент должен уметь принимать кадры в любом порядке.

## 5. Действия (Actions)

### 5.1. `ssh_connect` — подключение к серверу

**Обязательно** отправляется первым. Без успешного `ssh_connect` остальные действия вернут ошибку «Session dont founded».

**Запрос:**

```json
{
  "id": "sess-1",
  "action": "ssh_connect",
  "payload": {
    "connection": {
      "host": "203.0.113.10",
      "port": 22,
      "username": "root",
      "password": null,
      "key_path": "C:/Users/user/.ssh/id_ed25519",
      "passphrase": null,
      "host_key_fingerprint": "SHA256:Qm9ndXNLZXlGb3JEb2NzQ29kZXhQbGFjZWhvbGRlcj0"
    }
  }
}
```

**Поля `connection`:**

| Поле                   | Тип         | Описание                                                                                           |
| ---------------------- | ----------- | -------------------------------------------------------------------------------------------------- |
| `host`                 | string      | IP или домен сервера                                                                               |
| `port`                 | int         | SSH-порт (обычно 22)                                                                               |
| `username`             | string      | Имя пользователя                                                                                   |
| `key_path`             | string/null | Путь к **приватному** ключу на машине, где запущен воркер. Если задан, используется вместо пароля  |
| `passphrase`           | string/null | Пароль от приватного ключа (только вместе с `key_path`)                                            |
| `password`             | string/null | Пароль пользователя. Используется, если `key_path` не задан. Не логируется                         |
| `host_key_fingerprint` | string/null | Доверенный отпечаток ключа сервера в формате `SHA256:<base64>`. Необязательное поле, см. TOFU ниже |

Если не задан ни `key_path`, ни `password`, возвращается `status: "error"`, а в `stderr` строка `Connection failed: SSH internal error: No authentication method provided`.

**Проверка ключа сервера (TOFU).** Воркер не хранит `known_hosts`, доверенные отпечатки хранит backend и передаёт их в `host_key_fingerprint`:

| Ситуация                          | Ответ                                                                                                                                                                              |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `host_key_fingerprint` не передан | `status: "error"`, `stderr: "host_key_unknown: unknown host key SHA256:..."`, в `payload` есть `fingerprint` и `key_type`. Подключение не продолжается                             |
| Передан и совпал с ключом сервера | Подключение продолжается, возвращается `status: "ok"`                                                                                                                              |
| Передан, но не совпал             | `status: "error"`, `stderr: "host_key_mismatch: expected X, got Y"`, в `payload` есть `fingerprint` (полученный) и `expected_fingerprint` (ожидаемый). Подключение не продолжается |

Схема для backend:

1. Первое подключение без отпечатка → получить `host_key_unknown` с `fingerprint` и `key_type`.
2. Показать отпечаток пользователю и после подтверждения сохранить его.
3. Повторить `ssh_connect` с `host_key_fingerprint`.
4. При `host_key_mismatch` подключение не продолжать, а предупредить пользователя: ключ сервера изменился (возможна атака «человек посередине» или сервер переустановлен).

**Успешный ответ:**

```json
{
  "id": "sess-1",
  "status": "ok",
  "payload": {
    "stdout": "Connected successfully, id: sess-1",
    "stderr": "",
    "exit_code": 0,
    "fingerprint": "SHA256:Qm9ndXNLZXlGb3JEb2NzQ29kZXhQbGFjZWhvbGRlcj0",
    "key_type": "ssh-ed25519"
  }
}
```

В успешном ответе `fingerprint` и `key_type` возвращаются всегда. В ответах об ошибке без проверки ключа эти поля отсутствуют.

**Ошибка аутентификации или сети:**

```json
{
  "id": "sess-1",
  "status": "error",
  "payload": {
    "stdout": "",
    "stderr": "Connection failed: SSH authentication failed: access denied",
    "exit_code": 1
  }
}
```

### 5.2. `ssh_exec` — выполнение команды

**Запрос:**

```json
{
  "id": "sess-1",
  "action": "ssh_exec",
  "payload": {
    "command": "ls -la /tmp"
  }
}
```

**Поле `command`:**

- Обычная строка с командой. Поддерживаются цепочки: `cd /tmp && ls -la`.
- Воркер не хранит `cwd` между командами. Если нужна рабочая папка, добавляйте `cd` в каждую команду или храните `cwd` на стороне Python.

**Код возврата (`exit_code`):**

- Обычный выход: `exit_code` равен коду процесса (`exit 3` → `3`, `false` → `1`).
- Процесс убит сигналом: `exit_code = 128 + номер сигнала` (`kill -9 $$` → `137`, `kill -TERM $$` → `143`). Сервер должен прислать `exit-signal`; это зависит от sshd.
- `stderr` приходит в `payload.stderr`, `stdout` — в `payload.stdout`.

**Успешный ответ:**

```json
{
  "id": "sess-1",
  "status": "ok",
  "payload": {
    "stdout": "file1.txt\nfile2.txt",
    "stderr": "",
    "exit_code": 0
  }
}
```

**Команда завершилась с ошибкой** (например, команда не найдена). Это `"ok"`, потому что SSH отработал:

```json
{
  "id": "sess-1",
  "status": "ok",
  "payload": {
    "stdout": "",
    "stderr": "bash: unknown_cmd: command not found",
    "exit_code": 127
  }
}
```

**Сессия не найдена** (нет `ssh_connect` с этим `id`):

```json
{
  "id": "sess-1",
  "status": "error",
  "payload": {
    "stdout": "",
    "stderr": "Session dont founded by key. Create session first!",
    "exit_code": 1
  }
}
```

Если `command` не передан: `stderr: "Missing 'command' in payload"`.

**Отмена:** команда выполняется в своей задаче, поэтому её можно остановить действием `cancel` (см. 5.5) с `target_id` = id этой сессии. Воркер пошлёт процессу `TERM`, через 3 с — `KILL`, и ответит по этому же `id` со `status: "cancelled"` и `exit_code: 143`.

### 5.3. `monitor_get_values` — метрики сервера

**Запрос:**

```json
{
  "id": "sess-1",
  "action": "monitor_get_values",
  "payload": {}
}
```

Воркер выполняет на сервере команду сбора метрик и разбирает её вывод. Метрики приходят **JSON-строкой** в `payload.stdout`:

```json
{
  "id": "sess-1",
  "status": "ok",
  "payload": {
    "stdout": "{\"ok\":true,\"cpu_usage_percent\":2.63,\"mem_total_kb\":2014404,\"mem_available_kb\":793976,\"mem_used_kb\":1220428,\"mem_usage_percent\":60.59,\"net_rx_bytes_total\":123456789,\"net_tx_bytes_total\":98765432,\"net_rx_bytes_per_sec\":null,\"net_tx_bytes_per_sec\":null,\"disk_total_kb\":41152736,\"disk_used_kb\":12345678,\"disk_available_kb\":26000000,\"disk_usage_percent\":32.2,\"error\":null}",
    "stderr": "",
    "exit_code": 0
  }
}
```

Поля JSON в `stdout`:

| Поле                   | Тип         | Описание                                                                                          |
| ---------------------- | ----------- | ------------------------------------------------------------------------------------------------- |
| `ok`                   | bool        | `true`, если метрики разобраны                                                                    |
| `cpu_usage_percent`    | float       | Загрузка CPU в процентах. При первом вызове в сессии `0.0`, потому что предыдущего замера ещё нет |
| `mem_total_kb`         | int         | Всего памяти, КБ                                                                                  |
| `mem_available_kb`     | int         | Доступно памяти, КБ                                                                               |
| `mem_used_kb`          | int         | Использовано памяти, КБ                                                                           |
| `mem_usage_percent`    | float       | Использование памяти в процентах                                                                  |
| `net_rx_bytes_total`   | int/null    | Принято байт по всем интерфейсам, кроме `lo` (счётчик из `/proc/net/dev`)                         |
| `net_tx_bytes_total`   | int/null    | Отправлено байт по всем интерфейсам, кроме `lo`                                                   |
| `net_rx_bytes_per_sec` | float/null  | Скорость приёма, байт/с. Дельта с прошлого вызова в этой сессии. `null` при первом вызове         |
| `net_tx_bytes_per_sec` | float/null  | Скорость отправки, байт/с. Так же, `null` при первом вызове                                       |
| `disk_total_kb`        | int/null    | Размер корневого раздела `/`, КБ (`df -P -k /`)                                                   |
| `disk_used_kb`         | int/null    | Занято на `/`, КБ                                                                                 |
| `disk_available_kb`    | int/null    | Доступно на `/`, КБ                                                                               |
| `disk_usage_percent`   | float/null  | Занятость `/` в процентах: `used / (used + available) * 100`, как колонка Capacity в `df`         |
| `error`                | string/null | Текст ошибки разбора, если `ok` = `false`                                                         |

Примечания:

- Диск считается командой `df -P -k /`, а не `df -h /`: вывод `-h` читается человеком, и размеры в нем округлены. `-P` фиксирует формат одной строкой на файловую систему.
- Сетевые счётчики суммируются по всем интерфейсам, кроме `lo`. В хосте с Docker трафик через мосты (`docker0`, `veth*`) подсчитывается дважды.
- Скорости считаются по разнице счётчиков между запросами в одной сессии. Если счётчик уменьшился (перезагрузка или сброс), скорость будет `0`.

Если метрики не удалось разобрать, `stdout` содержит JSON с `"ok": false` и `"error": "..."`. Сам `status` при этом остаётся `"ok"`.

**Сессия не найдена:** `status: "error"`, `stderr: "Session dont founded by key. Create session first!"`.

### 5.4. `ssh_disconnect` — закрытие сессии

```json
{
  "id": "sess-1",
  "action": "ssh_disconnect",
  "payload": {}
}
```

- Успех: `status: "ok"`, `stdout: "Disconnected id: sess-1"`.
- Сессии нет: `status: "error"`, `stderr: "Session not found"`.
- Если на сессии ещё идёт `ssh_exec`, SFTP-передача или открыт PTY, он сначала отменяется (как `cancel`), а закрытие ждёт завершения операции.

### 5.5. `cancel` — отмена текущей операции

Останавливает действие, которое сейчас выполняется на сессии: `ssh_exec`, `sftp_upload_file`, `sftp_download_file` или `ssh_pty_open`. Отменять больше нечего — остальные действия короткие и в очереди на отмену не попадают.

**Запрос:**

```json
{
  "id": "cancel-1",
  "action": "cancel",
  "payload": {
    "target_id": "sess-1"
  }
}
```

`target_id` — `id` сессии (тот же, что в `ssh_connect`). Для `ssh_exec`/SFTP на сессии одновременно идёт не больше одной такой операции; открытый PTY тоже адресуется `id` сессии.

**Ответ на сам `cancel`** (приходит сразу):

```json
{
  "id": "cancel-1",
  "status": "ok",
  "payload": {
    "stdout": "Cancel requested for sess-1",
    "stderr": "",
    "exit_code": 0
  }
}
```

- `target_id` не передан: `status: "error"`, `stderr: "Missing 'target_id' in payload"`.
- На этой сессии ничего не выполняется: `status: "error"`, `stderr: "No cancellable operation for id: sess-1"`. Это нормальная ситуация: операция могла успеть закончиться.

**Ответ отменённой операции** приходит отдельно, под её исходным `id`:

```json
{
  "id": "sess-1",
  "status": "cancelled",
  "payload": { "stdout": "", "stderr": "", "exit_code": 143 }
}
```

Что именно делает отмена:

| Действие                                  | Что происходит                                                               |
| ----------------------------------------- | ---------------------------------------------------------------------------- |
| `ssh_exec`                                | Удалённому процессу шлётся `TERM`, через 3 с — `KILL`. `exit_code: 143`      |
| `sftp_upload_file` / `sftp_download_file` | Копирование обрывается сразу, файлы закрываются. Частичный файл не удаляется |
| `ssh_pty_open`                            | Канал PTY закрывается; подписчики получают `closed` с `cause: "cancelled"`   |

Порядок важен: если отмена пришла до того, как команда начала выполняться (ждала очередь на сессию), она не запускается вовсе. Воркер обрабатывает IPC отдельно от действий, поэтому `cancel` доходит, пока команда/передача ещё идёт.

При закрытии IPC-соединения (клиент отключился) воркер отменяет все действия этого соединения, закрывает его PTY и сессии.

### 5.6. PTY — интерактивный терминал

Интерактивный терминал — отдельный долгоживущий SSH-канал внутри уже открытой сессии: воркер запрашивает псевдотерминал (`request_pty`) и запускает login shell или программу (`exec`). PTY не держит лок сессии, поэтому `ssh_exec`, мониторинг, SFTP и Docker продолжают работать на том же SSH-соединении.

На одну SSH-сессию — один PTY. Ключ — `id` сессии (тот же, что в `ssh_connect` и `ssh_exec`). Клиенты IPC могут передавать вывод одного PTY нескольким подписчикам. У запроса `ssh_pty_open` свой уникальный `id`, а SSH-сессия передаётся в `payload.session_id`. Не переиспользуйте id сессии как id запроса: `open` остаётся в полёте всё время жизни терминала и столкнётся с другими запросами к этой сессии на том же IPC-канале.

#### `ssh_pty_open`

```json
{
  "id": "pty-1",
  "action": "ssh_pty_open",
  "payload": {
    "session_id": "sess-1",
    "term": "xterm-256color",
    "cols": 120,
    "rows": 40,
    "command": "htop"
  }
}
```

| Поле           | Обязательно | Описание                                              |
| -------------- | ----------- | ----------------------------------------------------- |
| `session_id`   | да          | SSH-сессия, открытая через `ssh_connect`              |
| `term`         | нет         | `TERM`. Пустое или отсутствующее — `xterm-256color`   |
| `cols`, `rows` | нет         | Размер окна. По умолчанию 80×24, приводится к 1…10000 |
| `command`      | нет         | Программа в PTY; без неё сервер запускает login shell |

Запрос **остаётся в полёте всё время жизни терминала**. Пока он идёт, воркер шлёт промежуточные кадры `status: "progress"`; в `stdout` — готовый конверт терминального WebSocket `{"type", "ts", "data"}`:

```json
{"type": "started", "ts": 1729999999999, "data": {"channel": 3, "term": "xterm-256color", "cols": 120, "rows": 40}}
{"type": "output", "ts": 1730000000000, "data": {"stream": "stdout", "data": "total 24\r\n"}}
{"type": "closed", "ts": 1730000000123, "data": {"reason": "closed", "cause": "exited", "exit_code": 0, "signal": null, "message": null}}
```

- `started` — всегда первый кадр: терминал открыт и принимает ввод. `ssh_pty_input`/`ssh_pty_resize` шлите только после него (иначе PTY может ещё открываться).
- `output.data.data` — корректный UTF-8. Многобайтный символ, разрезанный между SSH-пакетами, придерживается до следующего пакета; битые байты заменяются на `U+FFFD`.
- `closed` — всегда последний progress-кадр. `cause`: `exited`, `closed`, `cancelled` или `connection_lost`. `reason` уже переведён в термины WS backend: `closed` или `worker_connection_lost`.
- Вывод не теряется молча. Если потребитель медленнее сервера, SSH-канал применяет backpressure, и удалённый процесс ждёт.
- После `closed` приходит финальный кадр `status: "ok"`, либо `status: "cancelled"`, если терминал остановили через `cancel`.

#### Ввод, ресайз, сигнал, закрытие

Эти действия используют **уникальный `id` запроса** и адресуют PTY через `payload.session_id`: запрос `ssh_pty_open` держит свой id всё время жизни терминала, переиспользовать его нельзя.

```json
{"id": "req-2", "action": "ssh_pty_input", "payload": {"session_id": "sess-1", "data": "ls -la\r"}}
{"id": "req-3", "action": "ssh_pty_resize", "payload": {"session_id": "sess-1", "cols": 100, "rows": 30}}
{"id": "req-4", "action": "ssh_pty_signal", "payload": {"session_id": "sess-1", "signal": "TERM"}}
{"id": "req-5", "action": "ssh_pty_close", "payload": {"session_id": "sess-1"}}
```

| Действие         | Payload                      | Что делает                                                                                             |
| ---------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------ |
| `ssh_pty_input`  | `session_id`, `data`         | Сырой ввод терминала: символы, escape-последовательности, `"\u0003"` для Ctrl+C                        |
| `ssh_pty_resize` | `session_id`, `cols`, `rows` | Шлёт серверу `window-change`                                                                           |
| `ssh_pty_signal` | `session_id`, `signal`       | Шлёт сигнал: `INT`, `TERM`, `KILL`, `HUP`, `USR1` и т. п. Для Ctrl+C обычно лучше `input` с `"\u0003"` |
| `ssh_pty_close`  | `session_id`                 | Шлёт EOF и закрывает канал; финальный `closed` всё равно придёт                                        |

Все четыре отвечают `status: "ok"` с пустым payload, когда операция дошла до SSH-канала.

#### Ошибки и жизненный цикл

- Нет SSH-сессии с таким id: `status: "error"`, `stderr: "Session dont founded by key. Create session first!"`.
- PTY уже открыт: `stderr: "PTY already open for session: <id>"`.
- PTY ещё открывается: `stderr: "PTY is opening for session: <id>"`. Повторите ввод/ресайз/сигнал после завершения `open`.
- PTY не найден: `stderr: "PTY not found for session: <id>"`.
- Нет полей: `stderr: "Missing 'session_id' in payload"`, `Missing 'data' in payload`, `Missing or non-positive 'cols'/'rows' in payload`, `Missing 'signal' in payload`.
- `cancel` с `target_id = <id сессии>` останавливает и PTY (в progress-кадре `closed` будет `cause: "cancelled"`).
- `ssh_disconnect` и обрыв IPC отменяют PTY до закрытия SSH-сессии.
- После `closed` PTY с тем же id сессии можно открыть заново.

### 5.7. Git — репозитории на сервере

Git-действия выполняют `git` внутри уже открытой SSH-сессии, как `sftp_*` и `ssh_exec`. SFTP-канал для этого не нужен. SSH-сессия адресуется **`id` запроса** (тем же id, что у `ssh_connect` и `ssh_exec`), а путь к репозиторию передаётся в `payload.remote_path`. Шлите одно git-действие на сессию за раз, как `ssh_exec` и `sftp_*`: id запроса — это id сессии, поэтому параллельные запросы делили бы одну очередь ответов. `cancel` с `target_id` = id сессии останавливает текущее git-действие. Все команды идут с `LC_ALL=C GIT_TERMINAL_PROMPT=0`: сообщения git остаются на английском для классификации ошибок, а логин и пароль не запрашиваются в неинтерактивном канале. Git на сервере использует собственные учётные данные сервера (SSH-агент, `~/.ssh`, credential helper); учётные данные SSH-сессии Synex в процесс git не передаются. Поэтому приватный remote должен быть доступен с самого сервера.

`payload.timeout` — лимит на одну команду git в секундах (`1`…`3600`, по умолчанию `120`). По таймауту удалённый процесс отменяется (TERM, затем KILL), а ответ приходит с кодом `git_timeout`. Долгие действия также поддерживают `cancel` с `target_id` = id SSH-сессии. В `git_deploy` поле `payload.timeout` задаёт лимит shell-команды после pull и по умолчанию равно `600` секундам. Внутренние Git-команды деплоя получают по `120` секунд.

Общие поля payload:

| Поле                                       | Где используется                                                                              | Описание                                                                          |
| ------------------------------------------ | --------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| `remote_path`                              | почти везде                                                                                   | Папка репозитория на сервере: абсолютный путь, `~/app` или путь от домашней папки |
| `local_path`                               | `git_clone`, `git_init`                                                                       | Папка назначения для clone/init                                                   |
| `url`                                      | `git_clone`                                                                                   | URL или путь к репозиторию                                                        |
| `branch`                                   | `git_push`, `git_checkout`, `git_branch_create`, `git_branch_delete`, `git_clone`, `git_init` | Имя ветки                                                                         |
| `remote`                                   | `git_push`                                                                                    | Имя remote, например `origin`                                                     |
| `message`                                  | `git_commit`, `git_stash_save`, `git_tag_create`                                              | Сообщение коммита, stash или тега                                                 |
| `paths`                                    | `git_add`, `git_diff`                                                                         | Пути относительно репозитория                                                     |
| `revision`                                 | `git_log`, `git_diff`, `git_reset`                                                            | Ревизия или диапазон, например `HEAD~3` или `origin/main..HEAD`                   |
| `start_point`                              | `git_checkout`, `git_branch_create`                                                           | Начальная точка новой ветки                                                       |
| `limit`                                    | `git_log`                                                                                     | Сколько коммитов вернуть, `1`…`500`, по умолчанию `20`                            |
| `depth`, `recursive`                       | `git_clone`                                                                                   | Глубина shallow clone и подмодули                                                 |
| `all`, `update`                            | `git_add`, `git_commit`                                                                       | `add -A` / `add -u`; для commit — `-a`                                            |
| `amend`, `allow_empty`, `no_verify`        | `git_commit`                                                                                  | Флаги коммита                                                                     |
| `create`, `force`                          | `git_checkout`, `git_branch_delete`, `git_tag_create`                                         | Создать ветку, принудительно удалить ветку/тег                                    |
| `staged`, `stat`                           | `git_diff`                                                                                    | Сравнить индекс; показать diffstat                                                |
| `hard`, `keep`                             | `git_reset`                                                                                   | Режим reset                                                                       |
| `include_untracked`                        | `git_stash_save`                                                                              | Включить неотслеживаемые файлы (`-u`)                                             |
| `index`                                    | `git_stash_pop`, `git_stash_apply`, `git_stash_drop`                                          | Номер stash, по умолчанию `0`                                                     |
| `tag`                                      | `git_tag_create`, `git_tag_delete`                                                            | Имя тега                                                                          |
| `set_upstream`, `force_with_lease`, `tags` | `git_push`                                                                                    | Флаги push; force использует `--force-with-lease`, а не `--force`                 |
| `only_if_updated`                          | `git_deploy`                                                                                  | Выполнять команду деплоя только если pull принёс коммиты                          |

Действия:

| Действие                                               | Обязательный payload                                | `stdout` (JSON)                                                                                           |
| ------------------------------------------------------ | --------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `git_status`                                           | `remote_path`                                       | `GitStatus`: `path`, ветка, upstream, ahead/behind, изменения и последний коммит                          |
| `git_log`                                              | `remote_path`                                       | массив коммитов (`hash`, `short_hash`, `author_name`, `author_email`, `date`, `subject`)                  |
| `git_diff`                                             | `remote_path`                                       | `{"has_changes": bool, "output": {exit_code, stdout, stderr}}`; код 1 означает «есть изменения»           |
| `git_fetch`                                            | `remote_path`                                       | `GitStatus` после `fetch --prune`                                                                         |
| `git_pull`                                             | `remote_path`                                       | `{"path", "before", "after", "updated", "commits", "output"}`; только `--ff-only`                         |
| `git_push`                                             | `remote_path`                                       | `{"output", "status"}`                                                                                    |
| `git_clone`                                            | `url`, `local_path`                                 | `{"url", "path", "output"}`                                                                               |
| `git_init`                                             | `local_path`                                        | `{"output", "status"}`                                                                                    |
| `git_add`                                              | `remote_path`, `paths` или `all`/`update`           | `{"output", "status"}`                                                                                    |
| `git_commit`                                           | `remote_path`, `message` (можно без него с `amend`) | `{"output", "status"}`                                                                                    |
| `git_checkout`                                         | `remote_path`, `branch`                             | `{"output", "status"}`                                                                                    |
| `git_branch_list`                                      | `remote_path`                                       | массив `{name, current, upstream}`                                                                        |
| `git_branch_create`                                    | `remote_path`, `branch`                             | `{exit_code, stdout, stderr}`                                                                             |
| `git_branch_delete`                                    | `remote_path`, `branch`                             | `{"output", "status"}`                                                                                    |
| `git_reset`                                            | `remote_path`                                       | `{"output", "status"}`                                                                                    |
| `git_stash_list`                                       | `remote_path`                                       | массив строк stash                                                                                        |
| `git_stash_save`                                       | `remote_path`                                       | `{"output", "status"}`                                                                                    |
| `git_stash_pop` / `git_stash_apply` / `git_stash_drop` | `remote_path`                                       | `{"output", "status"}`                                                                                    |
| `git_tag_list`                                         | `remote_path`                                       | массив имён тегов                                                                                         |
| `git_tag_create`                                       | `remote_path`, `tag`                                | `{exit_code, stdout, stderr}`                                                                             |
| `git_tag_delete`                                       | `remote_path`, `tag`                                | `{exit_code, stdout, stderr}`                                                                             |
| `git_remote_list`                                      | `remote_path`                                       | массив `{name, url, kind}`, `kind` — `fetch` или `push`                                                   |
| `git_deploy`                                           | `remote_path`                                       | `{"path", "ok", "pull", "command"}`; сначала pull, затем необязательная shell-команда в папке репозитория |

Примеры:

```json
{"id": "sess-1", "action": "git_status", "payload": {"remote_path": "~/app"}}
{"id": "sess-1", "action": "git_pull", "payload": {"remote_path": "~/app", "timeout": 180}}
{"id": "sess-1", "action": "git_commit", "payload": {"remote_path": "~/app", "message": "Deploy API", "all": true}}
{"id": "sess-1", "action": "git_push", "payload": {"remote_path": "~/app", "remote": "origin", "branch": "main", "set_upstream": true}}
{"id": "sess-1", "action": "git_clone", "payload": {"url": "git@example.com:team/app.git", "local_path": "~/app", "depth": 1, "recursive": true}}
{"id": "sess-1", "action": "git_deploy", "payload": {"remote_path": "~/app", "command": "docker compose up -d --build", "only_if_updated": true, "timeout": 600}}
```

`git_deploy` отвечает статусом воркера `"ok"` даже если команда после pull завершилась с ошибкой: смотрите `ok`, `command.exit_code` и `command.timed_out`. У команды по таймауту `exit_code: 124` и пустой вывод. Команда деплоя передаётся в shell сервера как есть; используйте её только с доверенным вводом.

#### Ошибки Git

Ответ с ошибкой имеет `status: "error"`, а `stderr` начинается с кода:

| Код                                           | Значение                                                          |
| --------------------------------------------- | ----------------------------------------------------------------- |
| `git_not_installed`                           | На сервере нет `git`                                              |
| `git_path_not_found`                          | Папки репозитория не существует                                   |
| `git_not_a_repository`                        | Папка не является git-репозиторием                                |
| `git_timeout`                                 | Команда не уложилась в лимит                                      |
| `git_remote_unavailable`                      | Remote недоступен или нет доступа (SSH-ключ, логин, DNS, сеть)    |
| `git_local_changes`                           | Локальные изменения будут перезаписаны; сначала commit или stash  |
| `git_not_fast_forward`                        | `pull --ff-only` не может перемотать ветку на сервере             |
| `git_no_upstream`                             | У ветки нет upstream для pull или push                            |
| `git_detached_head`                           | Репозиторий в состоянии detached HEAD                             |
| `git_conflict`                                | Merge или stash apply дал конфликты                               |
| `git_nothing_to_commit`                       | Коммитить нечего                                                  |
| `git_identity_unknown`                        | На сервере не настроены `user.name` / `user.email`                |
| `git_branch_exists` / `git_branch_not_merged` | Конфликт при создании или удалении ветки                          |
| `git_tag_exists`                              | Тег уже существует (используйте `force`, чтобы заменить)          |
| `git_push_rejected`                           | Remote отклонил push (non-fast-forward, protected branch, hook)   |
| `git_no_commits`                              | В репозитории ещё нет коммитов                                    |
| `git_stash_empty`                             | Записей stash нет                                                 |
| `git_path_exists`                             | Папка назначения для clone уже существует и не пуста              |
| `git_ref_not_found`                           | Ревизия, ветка или путь не разрешились                            |
| `git_invalid_argument`                        | Обязательный путь/ветка/тег пуст или содержит управляющие символы |
| `git_message_required`                        | Для коммита нужно сообщение, кроме `amend` с `--no-edit`          |

Пример: `stderr: "git_not_a_repository: ~/app is not a git repository: fatal: not a git repository (or any of the parent directories): .git"`.

## 6. Примеры на Python

Полный рабочий клиент с тестами лежит в `core/rust_tests.py`. Ниже — минимум, которого достаточно для вызова воркера.

### 6.1. Клиент (рекомендуемый)

Кадр: 4 байта длины (Big-Endian) + MessagePack. Запись и чтение идут под одной блокировкой, потому что сокет общий для потоков.

```python
import socket
import struct
import threading

import msgpack

MAX_FRAME_LEN = 16 * 1024 * 1024


class SynexClient:
    def __init__(self, sock_path="/tmp/synex_worker.sock"):
        self.lock = threading.Lock()
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(sock_path)

    def _recv_exact(self, n):
        data = b""
        while len(data) < n:
            chunk = self.sock.recv(n - len(data))
            if not chunk:
                return b""
            data += chunk
        return data

    def send(self, request):
        packed = msgpack.packb(request, use_bin_type=True)
        with self.lock:
            self.sock.sendall(struct.pack(">I", len(packed)) + packed)
            header = self._recv_exact(4)
            if len(header) < 4:
                raise RuntimeError("Worker закрыл соединение")
            payload = self._recv_exact(struct.unpack(">I", header)[0])
        return msgpack.unpackb(payload, raw=False)

    def connect_ssh(self, session_id, host, username, password=None, key_path=None,
                    passphrase=None, host_key_fingerprint=None):
        return self.send({
            "id": session_id,
            "action": "ssh_connect",
            "payload": {"connection": {
                "host": host,
                "port": 22,
                "username": username,
                "password": password,
                "key_path": key_path,
                "passphrase": passphrase,
                "host_key_fingerprint": host_key_fingerprint,
            }},
        })

    def ssh_exec(self, session_id, command):
        return self.send({"id": session_id, "action": "ssh_exec", "payload": {"command": command}})

    def disconnect_ssh(self, session_id):
        return self.send({"id": session_id, "action": "ssh_disconnect", "payload": {}})
```

### 6.2. Использование с TOFU

```python
import os

client = SynexClient()
host = os.environ["SSH_TEST_HOST"]
user = os.environ.get("SSH_TEST_USER", "root")
password = os.environ["SSH_TEST_PASS"]

# 1. Первое подключение: отпечатка ещё нет
resp = client.connect_ssh("sess-1", host, user, password=password)
if resp["status"] == "error" and resp["payload"]["stderr"].startswith("host_key_unknown"):
    fingerprint = resp["payload"]["fingerprint"]
    # Показать fingerprint пользователю и дождаться подтверждения.
    # Сохранить его в своём хранилище (в backend).
    resp = client.connect_ssh("sess-1", host, user, password=password,
                              host_key_fingerprint=fingerprint)

if resp["status"] == "ok":
    print(client.ssh_exec("sess-1", "uname -a")["payload"]["stdout"])
    client.disconnect_ssh("sess-1")
```

### 6.3. Транспорт Windows (Named Pipe)

На Windows вместо `AF_UNIX` открывается файл `\\.\pipe\synex_worker`, и `send` работает так же, но через `read`/`write` файлового объекта. В `rust_tests.py` для этого есть ветка `transport == "pipe"`.

## 7. Обработка ошибок

Все ошибки приходят в ответе с `status: "error"`, причина — в `payload.stderr`. Если у ошибки есть код, он стоит в начале строки и отделён `: `.

### Ошибки на уровне IPC

| Сообщение                         | Причина                                                      | Что делать                                 |
| --------------------------------- | ------------------------------------------------------------ | ------------------------------------------ |
| `frame too large: N bytes`        | Заголовок кадра больше `16 MiB`. Воркер закрывает соединение | Переподключиться, уменьшить размер запроса |
| `Unknown action: <name>`          | Неизвестное значение `action`                                | Проверить имя действия по разделу 5 и 8.4  |
| `Missing 'connection' in payload` | В `ssh_connect` нет `connection`                             | Передать `connection`                      |

Если кадр не распаковался в MessagePack, воркер отвечает с `id: "bad_msgpack"` и `stderr: "Failed to unpack: ..."`, соединение остаётся открытым, воркер продолжает работать со следующим кадром.

### Ошибки SSH

| Сообщение (stderr)                                                         | Причина                                                          | Что делать                                                     |
| -------------------------------------------------------------------------- | ---------------------------------------------------------------- | -------------------------------------------------------------- |
| `Session dont founded by key. Create session first!`                       | Нет сессии с таким `id` (не было `ssh_connect` или он не прошёл) | Выполнить `ssh_connect` с этим `id`                            |
| `host_key_unknown: unknown host key SHA256:...`                            | `host_key_fingerprint` не передан                                | Показать отпечаток пользователю, повторить с ним               |
| `host_key_mismatch: expected X, got Y`                                     | Ключ сервера не совпал с сохранённым                             | Не подключаться. Проверить, не сменился ли сервер или не атака |
| `Connection failed: SSH authentication failed: access denied`              | Сервер отказал в ключе или пароле                                | Проверить логин, пароль, ключ и `passphrase`                   |
| `Connection failed: SSH internal error: No authentication method provided` | Не передан ни `key_path`, ни `password`                          | Передать один из них                                           |
| `Connection failed: ...`                                                   | Сеть, порт, таймаут SSH                                          | Проверить `host`, `port`, доступность сервера                  |
| `Session not found`                                                        | `ssh_disconnect` для неизвестного `id`                           | Ничего, сессия уже закрыта                                     |

Ошибки `ssh_connect`, которых нет в таблице, приходят с префиксом `Connection failed: ` (сеть, порт, таймаут). Ошибки `ssh_exec` и SFTP приходят как `SSH protocol error: ...` (ошибка russh) или `SSH internal error: ...`. SFTP-ошибки дополнительно начинаются с кода `sftp_*`.

### Ошибки выполнения команд

- Команда завершилась с ненулевым кодом: `status: "ok"`, `exit_code` = код процесса. Это не ошибка воркера.
- Процесс убит сигналом: `exit_code = 128 + номер сигнала` (137 для `SIGKILL`, 143 для `SIGTERM`). Сервер должен прислать `exit-signal`; если sshd его не присылает, код будет `0`.
- Ошибки `ssh_exec` без сессии и без `command` описаны выше.

## 8. SFTP: структура payload и примеры

### 8.1. Структура RequestPayload

Все SFTP-действия читают поля из общего `payload`:

```rust
struct RequestPayload {
    command: Option<String>,
    connection: Option<ConnectPayload>,
    remote_path: Option<String>,
    local_path: Option<String>,
    destination_path: Option<String>,
    target_id: Option<String>, // только для cancel
}
```

`ConnectPayload` содержит `host`, `port`, `username`, `key_path`, `passphrase`, `password`, `host_key_fingerprint`. Поле `target_id` добавлено для действия `cancel` и в остальных действиях не используется.

### 8.2. Сессия = ID запроса

SFTP-действия используют ту же SSH-сессию, что и `ssh_exec`. `id` в запросе SFTP — это `id` сессии, полученный из `ssh_connect`.

Если сессии нет, ответ: `status: "error"`, `stderr: "Session dont founded by key. Create session first!"`.

Каждое SFTP-действие открывает свой SFTP-канал и закрывает его после выполнения. Переиспользование канала пока не реализовано (см. раздел 9).

### 8.3. SFTP-действия и примеры

**Список директории** (`sftp_list_dir`, payload `remote_path`):

```json
{
  "id": "sess-1",
  "action": "sftp_list_dir",
  "payload": { "remote_path": "/root/app" }
}
```

Ответ: `stdout` — JSON-массив записей (см. 8.4).

**Информация об одном пути** (`sftp_stat`, payload `remote_path`). Путь проверяется через `lstat`, симлинк не переходится. `stdout` — JSON одной записи:

```json
{
  "id": "sess-1",
  "action": "sftp_stat",
  "payload": { "remote_path": "/root/app/link" }
}
```

**Загрузка файла** (`sftp_upload_file`, payload `local_path`, `remote_path`). Если `remote_path` заканчивается на `/` или указывает на существующую папку, файл кладётся в неё под своим именем:

```json
{
  "id": "sess-1",
  "action": "sftp_upload_file",
  "payload": { "local_path": "C:/data/report.txt", "remote_path": "/root/app/" }
}
```

**Скачивание файла** (`sftp_download_file`, payload `remote_path`, `local_path`). Аналогично: если `local_path` — существующая папка, файл сохраняется в неё под своим именем.

**Перемещение** (`sftp_move_file`, payload `remote_path` как источник, `destination_path` как цель). Если цель уже существует, возвращается `sftp_exists`.

**Перемещение папки** (`sftp_move_dir`, payload `remote_path` как исходная папка, `destination_path` как новый путь). В отличие от `sftp_move_file`, источник обязан быть папкой: файл или симлинк (даже на папку) возвращают `sftp_not_a_directory`. Несуществующий источник — `sftp_not_found`, существующая цель — `sftp_exists`. Содержимое папки переносится целиком, `rename` на сервере.

Пример:

```json
{
  "id": "sess-1234",
  "action": "sftp_move_dir",
  "payload": {
    "remote_path": "/root/app/releases/tmp",
    "destination_path": "/root/app/releases/v2"
  }
}
```

**Копирование** (`sftp_copy_file`, payload `remote_path`, `destination_path`). SFTP не умеет копировать напрямую, поэтому воркер выполняет `cp -- SRC DST` на сервере. Ненулевой код `cp` возвращается как ошибка с текстом stderr.

**Создание и удаление:** `sftp_create_dir`, `sftp_remove_file`, `sftp_remove_dir` (payload `remote_path`). `sftp_remove_dir` удаляет только пустую папку.

### 8.4. Таблица SFTP-действий

| Действие             | Payload                                            | Успешный `stdout`   |
| -------------------- | -------------------------------------------------- | ------------------- |
| `sftp_list_dir`      | `remote_path`                                      | JSON-массив записей |
| `sftp_stat`          | `remote_path`                                      | JSON одной записи   |
| `sftp_create_dir`    | `remote_path`                                      | пусто               |
| `sftp_remove_file`   | `remote_path`                                      | пусто               |
| `sftp_remove_dir`    | `remote_path` (только пустая папка)                | пусто               |
| `sftp_upload_file`   | `local_path`, `remote_path`                        | пусто               |
| `sftp_download_file` | `remote_path`, `local_path`                        | пусто               |
| `sftp_move_file`     | `remote_path` (источник), `destination_path`       | пусто               |
| `sftp_move_dir`      | `remote_path` (исходная папка), `destination_path` | пусто               |
| `sftp_copy_file`     | `remote_path` (источник), `destination_path`       | пусто               |

Поля записи в `sftp_list_dir` и `sftp_stat`:

| Поле          | Тип         | Описание                                             |
| ------------- | ----------- | ---------------------------------------------------- |
| `Type`        | string      | `folder`, `file` или `symlink`                       |
| `name`        | string      | Имя файла или папки                                  |
| `size`        | int         | Размер в байтах                                      |
| `rights`      | string      | Права в формате `rwxr-xr-x` (9 символов)             |
| `mtime`       | int/null    | Время изменения, Unix-время в секундах               |
| `uid`         | int/null    | Владелец (числовой ID)                               |
| `gid`         | int/null    | Группа (числовой ID)                                 |
| `link_target` | string/null | Куда указывает симлинк, для остальных записей `null` |

Все поля присутствуют всегда, отсутствующие значения — `null`. Успешный статус у всех SFTP-действий — `"ok"`.

### 8.5. Ошибки SFTP и решения

Ошибки SFTP начинаются с кода из `SftpErrorKind`:

| Код                      | Когда возникает                                                  | Что делать                              |
| ------------------------ | ---------------------------------------------------------------- | --------------------------------------- |
| `sftp_unavailable`       | Сервер отказал в подсистеме `sftp` или не ответил на её открытие | Проверить, включён ли SFTP на сервере   |
| `sftp_not_found`         | Путь не существует                                               | Проверить путь                          |
| `sftp_permission_denied` | Нет прав на чтение, запись или удаление                          | Проверить права пользователя на сервере |
| `sftp_exists`            | Цель уже существует (`create_dir`, `move`)                       | Выбрать другое имя или удалить цель     |
| `sftp_not_a_directory`   | Ожидалась папка, а путь — файл                                   | Проверить тип пути                      |
| `sftp_failed`            | Прочие ошибки SFTP-сервера                                       | Смотреть текст после кода               |

Пример: `stderr: "sftp_not_found: Failed to read remote directory: No such file"`.

Ошибки, которые возникают до SFTP (например, не открылся локальный файл при загрузке), идут с префиксом `SSH internal error:` без кода. Сообщение `Missing file path in payload` (и подобные `Missing ... in payload`) означает, что в payload нет нужного поля.

### 8.6. Клиент из `rust_tests.py`

`core/rust_tests.py` содержит класс `SynexClient` с методами: `connect_ssh` (с `host_key_fingerprint`), `ssh_exec`, `monitor`, `cancel`, `send_only`/`recv_frame` (для параллельной отмены), `docker_info`, `docker_containers`, `docker_images`, `docker_stats`, `docker_logs`, `docker_container_action`, `docker_container_remove`, `list_dir`, `sftp_stat`, `sftp_create_dir`, `sftp_remove_file`, `sftp_remove_dir`, `sftp_download_file`, `sftp_upload_file`, `sftp_move_file`, `sftp_move_dir`, `sftp_copy_file`, `disconnect_ssh`, `close_ssh`. Клиент поддерживает Named Pipe, Unix-сокет и TCP fallback. Документация протокола: [README.ru.md](README.ru.md) (рус.), [README.md](README.md) (англ.).

Наборы проверок:

- `run_tofu_tests`: `host_key_unknown` без отпечатка, успешное подключение с отпечатком, `host_key_mismatch` с чужим отпечатком;
- `run_exec_tests`: `exit_code` (`exit 3` → 3, `false` → 1, `kill -9 $$` → 137, `kill -TERM $$` → 143), stderr, неизвестная сессия;
- `run_monitor_tests` (вызвается из `run_exec_tests`): `monitor_get_values` дважды в одной сессии. На первом вызове скорости сети `null`, на втором числа; счетчики rx не уменьшаются; диск `/` заполнен, `disk_usage_percent` в 0..100;
- `run_sftp_tests`: создание, загрузка, скачивание, перемещение файлов, перемещение папки (`sftp_move_dir`: содержимое едет вместе с папкой, коды `sftp_not_found`, `sftp_not_a_directory`, `sftp_exists`), копирование, удаление;
- `run_sftp_error_tests`: коды ошибок SFTP, `sftp_stat` (файл, папка, симлинк), поля `list_dir`;
- `run_cancel_tests`: `cancel` без `target_id` и по несуществующей цели — ошибки; `sleep 100` отменяется (`status: "cancelled"`, ответ за секунды); загрузка файла отменяется, ответ `cancelled`;
- `run_docker_tests`: `docker_info` (конверт `ok`, статус из допустимых), `docker_images` (массив, поля `ImageInfo`, `id` без `sha256:`), `docker_containers` (`all=true`/`false`, поля `ContainerInfo`), `docker_logs` (`tail`, `since`/`next_since`, follow + `cancel`), `docker_stats` (по контейнеру и по всем), все `docker_container_action` (`pause`/`unpause`/`restart`/`stop`/`start`/`kill`), `docker_container_remove` (`force`, `volumes`), коды ошибок (`docker_container_conflict`, `docker_container_not_found`, `docker_command_failed`) и проверка обязательных полей payload. Контейнеры создаются из busybox/alpine (при отсутствии — `docker pull busybox`) и удаляются в конце; остатки прошлых прогонов (`synex-test-*`) убираются перед началом. Если Docker на сервере недоступен — проверки пропускаются;
- `run_socket_permission_test`: права `0600` у Unix-сокета (только unix);
- `run_frame_limit_test`: кадр сверх `16 MiB`.

Все удалённые пути лежат внутри `/root/synex_test_<random>`. Удаление проверяет префикс, чтобы не выйти за тестовую папку.

### 8.7. Запуск тестов

1. Собрать воркер: `cargo build -p synex_worker --release` (из папки `core`).
2. Запустить воркер отдельно. В `__main__` стоит `SynexClient(spawn_worker=False)`, поэтому тесты сами его не запускают.
3. Задать переменные окружения:

| Переменная                | Обязательна  | По умолчанию | Описание                                    |
| ------------------------- | ------------ | ------------ | ------------------------------------------- |
| `SSH_TEST_HOST`           | —            | —            | Не читается: адрес зашит в `load_config()`  |
| `SSH_TEST_PORT`           | нет          | `22`         | SSH-порт                                    |
| `SSH_TEST_USER`           | нет          | `root`       | Пользователь                                |
| `SSH_TEST_PASS`           | —            | —            | Не читается: пароль зашит в `load_config()` |
| `SSH_TEST_KEY`            | одна из двух | —            | Путь к приватному ключу                     |
| `SSH_TEST_KEY_PASSPHRASE` | нет          | —            | Пароль от ключа                             |

Если в `load_config()` не задан ни пароль, ни ключ, скрипт выходит с кодом `2`.

4. Запустить из папки `core`: `python rust_tests.py`. Код выхода `0` — все проверки прошли, `1` — есть провалы.

Фильтр групп: `SYNEX_TEST_ONLY=docker python rust_tests.py` — только Docker; несколько групп — через запятую (`exec,sftp`); пусто или `all` — всё подряд. Группы: `exec`, `sftp`, `cancel`, `docker`.

Порядок: TOFU → exec → SFTP → SFTP-ошибки → отмена → Docker → disconnect → права сокета → лимит кадра. Проверка лимита кадра последняя, потому что после неё соединение уже закрыто.

**Важно:** тесты работают на реальном сервере и создают/удаляют файлы в `/root/synex_test_*`. Запускайте их только на тестовом сервере.

**Ручной сценарий смены host key** (на тестовом сервере, не на боевом):

1. Подключиться с отпечатком, он сохраняется.
2. На сервере заменить `/etc/ssh/ssh_host_ed25519_key` и `.pub`, перезапустить sshd.
3. Повторить подключение с тем же отпечатком: ожидается `host_key_mismatch`.

Автоматически этот сценарий тесты не проверяют.

**Что не проверено на рантайме** (зависит от сервера): `exit_code` 137/143 для `kill -9 $$` и `kill -TERM $$` (нужен `exit-signal` от sshd); `cpu_usage_percent` при первом вызове `monitor_get_values` всегда `0.0`.

## 9. Статус реализации

**Сделано:**

- `exit_code` из `ExitStatus`, сигнал → `128 + N`;
- мониторинг: сеть (`net_*`, скорости как дельта с прошлого вызова в сессии) и диск `/` (`disk_*`, из `df -P -k /`);
- TOFU для `ssh_connect` (`host_key_unknown`, `host_key_mismatch`, поля `fingerprint` и `key_type`);
- ограничение размера кадра (16 MiB);
- права `0600` у Unix-сокета;
- коды ошибок SFTP, `sftp_stat`, поля записей `list_dir`, единый статус `ok`;
- перемещение папки (`sftp_move_dir`);
- отмена действий: `cancel` с `target_id`, `status: "cancelled"`, `ssh_exec` — TERM → KILL через 3 с, SFTP-передачи обрываются сразу; IPC читается параллельно с выполнением действий (запись ответов под общим `Mutex`); при обрыве IPC все действия отменяются;
- интерактивный PTY: `ssh_pty_open` стримит вывод терминала кадрами `status: "progress"`, `ssh_pty_input`, `ssh_pty_resize`, `ssh_pty_signal`, `ssh_pty_close`, один PTY на SSH-сессию, backpressure и UTF-8 на границах пакетов; отмена через `cancel`/`ssh_disconnect`;
- Git-действия (`git_status`, `git_log`, `git_diff`, `git_fetch`, `git_pull`, `git_push`, `git_clone`, `git_init`, `git_add`, `git_commit`, `git_checkout`, `git_branch_*`, `git_reset`, `git_stash_*`, `git_tag_*`, `git_remote_list`, `git_deploy`) с JSON-ответами, кодами `git_*`, таймаутами и отменой;
- Docker через SSH-туннель к `/var/run/docker.sock` (bollard, `direct-streamlocal@openssh.com`), действия `docker_*`, коды `docker_*`, живой лог через `docker_logs` с `follow`.

**Не сделано:**

- **Прогресс SFTP** (промежуточные кадры `status: "progress"`).
- **Переиспользование SFTP-канала** в рамках сессии.
- **Передача папок** (`sftp_upload_dir`, `sftp_download_dir`).
- **musl в релизных пакетах**. CI собирает `x86_64-unknown-linux-musl` в `rust.yml`; релиз по-прежнему поставляет Linux-воркер на glibc.

### Интеграция с Synex

Готовые воркеры Windows x64, Linux x64, macOS Intel и Apple Silicon поставляются с Synex. Backend передаёт подтверждённый `host_key_fingerprint` и вызывает `docker_*` через IPC. В Synex 0.8.4 мастер Docker обращается к Backend API. Backend отправляет временный Compose-манифест по SFTP, вызывает `docker_deploy` и удаляет манифест. Git REST API использует `git_status`, `git_log`, `git_fetch`, `git_pull` и `git_deploy`. Остальные действия из раздела 5.7 доступны через IPC.

Начиная с Synex 0.8.6 экран Terminal использует [WebSocket для PTY](../RUNNING.ru.md#api-интерактивного-ssh-терминала). Backend открывает служебную SSH-сессию через отдельное IPC-подключение. Коды стрелок и интерактивные программы, включая `sudo`, обрабатываются на сервере. Если после подтверждения отмены нет финального события `closed`, Backend завершает ожидание по тайм-ауту и освобождает служебную сессию. В Core остаются потоковые ответы обычного SSH, отдельный `synex_plugin_host`, переиспользование SFTP-канала, метаданные цели ссылок и восстановление UTF-8 на границах чанков Docker.

## 10. Docker

Docker работает на удалённом сервере. Для операций с Engine воркер открывает канал `direct-streamlocal@openssh.com` к `/var/run/docker.sock` внутри SSH-сессии. Клиент `bollard` передаёт по нему HTTP. Деплой и остальные CLI-действия из раздела 10.1 запускают команды Docker через SSH exec.

Как устроено:

- На каждый HTTP-запрос открывается свой канал к сокету: сессия занята только на время открытия, а не на всё действие. Поэтому долгий `docker_logs -f` не блокирует `monitor` и `ssh_exec`.
- `id` запроса — тот же `id` сессии, что в `ssh_connect`.
- Успешный `stdout` — JSON по форме backend (`backend/app/plugins/docker/schemas.py`).
- Ошибки: конверт `status: "error"`, в начале `stderr` — код `docker_*` (см. 10.5).
- Путь сокета — `/var/run/docker.sock` (константа `DEFAULT_SOCKET`).

### 10.1. Действия

| Действие                  | Payload                                                                                                                          | Успешный `stdout`                                                                                        |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| `docker_info`             | —                                                                                                                                | объект `DockerInfo`: `status`, `detail`, `client_version`, `server_version`, `api_version`, `os`, `arch` |
| `docker_containers`       | `all` (bool)                                                                                                                     | массив `ContainerInfo`                                                                                   |
| `docker_container_action` | `container`, `action`, `timeout`                                                                                                 | объект `{container, action, output}` — `container` это состояние после действия                          |
| `docker_container_remove` | `container`, `force`, `volumes`                                                                                                  | пусто                                                                                                    |
| `docker_logs`             | `container`, `tail`, `since`, `follow`                                                                                           | объект `{lines, next_since}`                                                                             |
| `docker_stats`            | `container` (опционально)                                                                                                        | массив `ContainerStatsInfo`                                                                              |
| `docker_images`           | —                                                                                                                                | массив `ImageInfo`                                                                                       |
| `docker_pull`             | `image`, `timeout`                                                                                                               | `{image, command, ok, exit_code, stdout, stderr, timed_out, duration_ms}`                                |
| `docker_build`            | `remote_path`, `tag`, `dockerfile`, `build_args`, `no_cache`, `pull`, `target`, `timeout`                                        | `{path, tag, command, ok, exit_code, stdout, stderr, timed_out, duration_ms}`                            |
| `docker_compose_pull`     | `remote_path`, `files`, `project_name`, `services`, `timeout`                                                                    | `{path, action, services, command, ok, exit_code, stdout, stderr, timed_out, duration_ms}`               |
| `docker_compose_build`    | `remote_path`, `files`, `project_name`, `services`, `no_cache`, `pull`, `timeout`                                                | то же, `action: "build"`                                                                                 |
| `docker_compose_up`       | `remote_path`, `files`, `project_name`, `services`, `build`, `no_build`, `detach`, `remove_orphans`, `force_recreate`, `timeout` | то же, `action: "up"`                                                                                    |
| `docker_compose_down`     | `remote_path`, `files`, `project_name`, `remove_orphans`, `volumes`, `timeout`                                                   | то же, `action: "down"`                                                                                  |
| `docker_deploy`           | `remote_path`, `files`, `project_name`, `services`, `build`, `detach`, `remove_orphans`, `pull`, `timeout`                       | `{path, services, ok, steps}`                                                                            |

`action` у `docker_container_action`: `start`, `stop`, `restart`, `pause`, `unpause`, `kill`. `timeout` — это grace-период Docker для `stop`/`restart` (секунды), а не таймаут запроса: сам запрос ограничен сверху (60 с, а `docker_timeout` — когда превышен).

`docker_stats` без `container` берёт все запущенные контейнеры.

CLI-действия (`docker_pull`, `docker_build`, `docker_compose_pull/build/up/down`, `docker_deploy`) выполняют `docker`/`docker compose` через SSH exec, а не bollard. Они занимают SSH-сессию на всё время команды (как `git_deploy`, для длинных сборок UI лучше открывать отдельную сессию) и поддерживают отмену через `cancel` с `target_id` = id SSH-сессии и `timeout` в секундах (`1`…`3600`, по умолчанию `600`). Ненулевой код выхода — не ошибка конверта, а результат с `ok: false` (исключение — известные сбои инфраструктуры с кодами `docker_*`). По таймауту возвращается `exit_code: 124`, `timed_out: true`. `docker_deploy` при `pull: true` сначала выполняет `docker compose pull`, затем `docker compose up -d --build` (если `build` не выключен); каждый шаг попадает в `steps`, при провале pull шаг up не запускается.

### 10.2. Поля ответов

`ContainerInfo` (как в backend):

| Поле              | Тип         | Описание                                                                   |
| ----------------- | ----------- | -------------------------------------------------------------------------- |
| `id`              | string      | Полный ID контейнера (64 символа)                                          |
| `name`            | string      | Имя без ведущего `/`                                                       |
| `names`           | string[]    | Все имена                                                                  |
| `image`           | string      | Образ                                                                      |
| `command`         | string      | Команда запуска                                                            |
| `created_at`      | string/null | RFC3339, UTC                                                               |
| `state`           | string      | `created`, `running`, `paused`, `restarting`, `removing`, `exited`, `dead` |
| `status`          | string      | Как в `docker ps`: `Up 5 minutes (healthy)`                                |
| `health`          | string/null | `healthy`, `unhealthy`, `starting`                                         |
| `exit_code`       | int/null    | Код выхода остановленного контейнера                                       |
| `ports`           | object[]    | `{container_port, protocol, host_ip, host_port}`, все строки               |
| `labels`          | object      | Метки контейнера                                                           |
| `networks`        | string[]    | Имена сетей                                                                |
| `compose_project` | string/null | Метка `com.docker.compose.project`                                         |
| `compose_service` | string/null | Метка `com.docker.compose.service`                                         |

`LogLineInfo`: `{time, stream, text}`, где `time` — RFC3339 с наносекундами (UTC), `stream` — `stdout` или `stderr`. `next_since` — время последней строки, его передают в `since` следующего запроса.

`since` принимает unix-секунды (`1700000000`), RFC3339 (`2026-11-06T12:00:00Z`) и длительность (`30s`, `10m`, `1h30m`). `tail` — число строк (по умолчанию все). Если `since` задан временем, воркер отбрасывает строки не новее него: Docker API принимает только целые секунды и вернул бы граничную строку повторно.

`ContainerStatsInfo`: `id`, `name`, `cpu_percent` (100 = одно ядро), `memory_used`, `memory_limit`, `memory_percent`, `net_rx`, `net_tx`, `block_read`, `block_write`, `pids`. Байты — числа.

CPU считается по двум замерам Docker подряд (около секунды): если второй замер не пришёл, `cpu_percent` будет `null`.

`ImageInfo`: `id` (без `sha256:`), `repository`, `tag`, `digest`, `created_at`, `size` (байты).

### 10.3. `docker_info` и его статусы

Это ответ на вопрос, а не сбой, поэтому конверт всегда `status: "ok"`, а результат — в `status` внутри JSON:

| `status`             | Когда                                                     |
| -------------------- | --------------------------------------------------------- |
| `ok`                 | Демон ответил, `server_version`/`api_version` заполнены   |
| `not_installed`      | Нет `/var/run/docker.sock` и нет `docker` на сервере      |
| `permission_denied`  | Сокет есть, но у пользователя SSH нет прав (`test -w`)    |
| `daemon_unavailable` | Сокет есть (или `docker` установлен), но демон не ответил |

Проверка делается через `ssh_exec` (`test -S`, `test -w`, `command -v docker`), потому что ошибка открытия канала SSH не несёт текста с errno.

### 10.4. Живой лог (`docker_logs` с `follow: true`)

- Промежуточные кадры: `status: "progress"`, `stdout` — JSON `{lines, next_since}` (только новые строки).

Docker может присвоить строкам stdout и stderr одинаковое время. `next_since` — временная граница, а для различения таких строк нужен курсор с позицией внутри одной временной метки.

- Финал: `status: "cancelled"` (если остановили через `cancel` с `target_id` = id сессии) или `status: "ok"` (поток закрыл сам демон, например контейнер остановился).
- Заказчик должен уметь принимать кадры с одинаковым `id` много раз.

### 10.5. Коды ошибок

| Код                            | Когда                                                                      |
| ------------------------------ | -------------------------------------------------------------------------- |
| `docker_not_installed`         | Docker не установлен                                                       |
| `docker_permission_denied`     | Нет доступа к сокету/демону                                                |
| `docker_daemon_unavailable`    | Демон недоступен                                                           |
| `docker_container_not_found`   | Нет такого контейнера                                                      |
| `docker_container_conflict`    | Действие не подходит к состоянию (`is not running`, `already paused`...)   |
| `docker_timeout`               | Действие не уложилось в лимит                                              |
| `docker_command_failed`        | Прочие ошибки демона                                                       |
| `docker_invalid_argument`      | Аргумент payload пустой, содержит управляющие символы или начинается с `-` |
| `docker_path_not_found`        | Рабочей папки для build/compose нет на сервере                             |
| `docker_compose_not_installed` | На сервере недоступна команда `docker compose`                             |

Пример: `stderr: "docker_container_not_found: No such container: web"`.

### 10.6. Сокращения

Пока не сделано (задача не требует): `docker_logs` с `follow` не переживает переподключение SSH-сессии, а `docker_stats` опрашивает контейнеры по одному (у Docker API нет массового `stats`).
