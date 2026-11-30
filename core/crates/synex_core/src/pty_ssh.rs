//! Интерактивный PTY поверх уже открытого SSH-соединения.
//!
//! Модуль открывает внутри [`SshSession`] отдельный канал, просит у сервера
//! псевдотерминал (`request_pty`) и запускает либо login shell, либо программу
//! (`exec`). Дальше канал живёт сам по себе: сессию блокировать не нужно, рядом
//! на том же SSH-соединении можно выполнять `ssh_exec`, метрики и SFTP.
//!
//! Вывод терминала идёт в ограниченную очередь [`PtyEvent`]. Ограниченная она
//! намеренно: если потребитель (воркер → backend → WebSocket) не успевает,
//! чтение из SSH притормаживает и удалённый процесс ждёт, а не теряет байты.
//! Это совпадает с правилом терминала backend: «вывод нельзя молча терять».
//!
//! # Как это связано с WebSocket
//!
//! Сам модуль с WebSocket не разговаривает: в архитектуре Synex WS держит
//! backend. Воркер отдаёт события терминала в IPC кадрами `status: "progress"`,
//! а backend пересылает их в `/api/ssh/sessions/{id}/ws`. Чтобы не дублировать
//! формат конверта, у [`PtyEvent`] есть [`PtyEvent::to_ws_json`] — он собирает
//! ровно `{"type", "ts", "data"}`, как в `backend/app/plugins/ssh/ws.py`.
//!
//! # Пример
//!
//! ```no_run
//! use synex_core::pty_ssh::{PtyOptions, PtySession};
//! use synex_core::ssh::SshSession;
//!
//! # async fn example(session: &SshSession) -> synex_core::errors::Result<()> {
//! let (pty, mut events) = PtySession::open(session, PtyOptions::default()).await?;
//!
//! // Ввод с клавиатуры (сырые байты, включая escape-последовательности).
//! pty.write(b"ls -la\n").await?;
//! // Изменение размера окна при ресайзе во фронтенде.
//! pty.resize(120, 40).await?;
//!
//! while let Some(event) = events.recv().await {
//!     // Воркер отправляет это в IPC как progress-кадр.
//!     println!("{}", event.to_ws_json());
//! }
//! # Ok(())
//! # }
//! ```
//!
//! После `drop` у [`PtySession`] чтение останавливается и канал закрывается.
//! Если терминал нужно закрыть явно — [`PtySession::close`] (EOF + close) или
//! [`PtySession::cancel`] (аналог принудительного закрытия).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use russh::{ChannelMsg, ChannelWriteHalf, Pty, Sig, client};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::errors::{Result, SynexError};
use crate::ssh::SshSession;

/// Имя терминала по умолчанию. Его понимает и xterm.js во фронтенде,
/// и подавляющее большинство серверов.
pub const DEFAULT_TERM: &str = "xterm-256color";

/// Размер окна по умолчанию: классические 80×24.
pub const DEFAULT_COLS: u32 = 80;
pub const DEFAULT_ROWS: u32 = 24;

/// Сколько событий держим в очереди до применения backpressure.
/// Один `output` — это пакет данных SSH (обычно до 32 КиБ), так что запас
/// получается в несколько мегабайт: достаточно, чтобы сгладить сетевые
/// всплески, и мало, чтобы не съесть память при зависшем потребителе.
const EVENT_BUFFER: usize = 64;

/// Верхняя граница размера терминала. Защита от случайных/враждебных значений:
/// `request_pty` уходит на сервер как u32, но 4 миллиарда столбцов бессмысленны.
const MAX_DIMENSION: u32 = 10_000;

/// Параметры открытия PTY.
#[derive(Debug, Clone)]
pub struct PtyOptions {
    /// Значение `TERM`. Пустая строка заменяется на [`DEFAULT_TERM`].
    pub term: String,
    /// Ширина в символах, минимум 1.
    pub cols: u32,
    /// Высота в символах, минимум 1.
    pub rows: u32,
    /// Размер в пикселях (0, если не известен). Нужен лишь некоторым программам.
    pub pixel_width: u32,
    pub pixel_height: u32,
    /// `None` — запустить login shell (`request_shell`).
    /// `Some(cmd)` — выполнить `cmd` в PTY (`exec`), например `htop` или `vim file`.
    pub command: Option<String>,
    /// Переменные окружения, которые нужно выставить до запуска shell.
    /// Сервер вправе их проигнорировать (это нормально для `sshd` с `AcceptEnv`).
    pub env: Vec<(String, String)>,
    /// Режимы терминала из RFC 4254. По умолчанию — sane-набор для интерактивной
    /// работы: UTF-8, эхо, канонический режим, сигналы и перевод строки.
    pub modes: Vec<(Pty, u32)>,
}

impl Default for PtyOptions {
    fn default() -> Self {
        Self {
            term: DEFAULT_TERM.to_string(),
            cols: DEFAULT_COLS,
            rows: DEFAULT_ROWS,
            pixel_width: 0,
            pixel_height: 0,
            command: None,
            env: Vec::new(),
            modes: default_modes(),
        }
    }
}

impl PtyOptions {
    /// Размер окна, приведённый к допустимому диапазону.
    pub fn dimensions(&self) -> (u32, u32) {
        (
            self.cols.clamp(1, MAX_DIMENSION),
            self.rows.clamp(1, MAX_DIMENSION),
        )
    }

    /// Запустить конкретную программу вместо login shell.
    pub fn command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }

    /// Задать размер терминала.
    pub fn size(mut self, cols: u32, rows: u32) -> Self {
        self.cols = cols;
        self.rows = rows;
        self
    }
}

/// Откуда пришла порция вывода.
///
/// В PTY stdout и stderr обычно слиты в один поток, но некоторые серверы и
/// программы всё же шлют extended data. Поле сохраняет разницу, чтобы backend
/// мог подсветить stderr так же, как в обычном `exec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputStream {
    Stdout,
    Stderr,
}

/// Почему терминал перестал существовать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PtyCloseReason {
    /// Shell/программа завершилась сама (пришёл exit status).
    Exited,
    /// Клиент попросил закрыть терминал.
    Closed,
    /// Терминал отменили через [`PtySession::cancel`].
    Cancelled,
    /// Канал или SSH-соединение пропали без exit status.
    ConnectionLost,
}

impl PtyCloseReason {
    /// Причина в терминах терминального WebSocket backend
    /// (`backend/app/plugins/ssh/ws.py`): `closed` или `worker_connection_lost`.
    /// Точная причина при этом остаётся в поле `cause`.
    pub fn ws_reason(self) -> &'static str {
        match self {
            PtyCloseReason::Exited | PtyCloseReason::Closed | PtyCloseReason::Cancelled => "closed",
            PtyCloseReason::ConnectionLost => "worker_connection_lost",
        }
    }
}

/// События интерактивного терминала. После [`PtyEvent::Closed`] событий больше
/// не будет, канал [`mpsc::Receiver`] закрывается.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum PtyEvent {
    /// Терминал открыт и готов принимать ввод. Это всегда первое событие.
    Started {
        channel: u32,
        term: String,
        cols: u32,
        rows: u32,
    },
    /// Порция вывода. `data` — уже корректный UTF-8: неполный символ на границе
    /// SSH-пакетов придерживается до следующей порции, а битые байты заменяются
    /// на `U+FFFD`.
    Output { stream: OutputStream, data: String },
    /// Канал закрыт. Это последнее событие. Если сервер прислал exit status или
    /// сигнал, они лежат здесь же: отдельного события `exit` нет, чтобы не
    /// расходиться с типами терминального WebSocket backend.
    Closed {
        reason: PtyCloseReason,
        exit_code: Option<i32>,
        signal: Option<String>,
        message: Option<String>,
    },
}

impl PtyEvent {
    /// Тип сообщения для WebSocket backend.
    pub fn ws_type(&self) -> &'static str {
        match self {
            PtyEvent::Started { .. } => "started",
            PtyEvent::Output { .. } => "output",
            PtyEvent::Closed { .. } => "closed",
        }
    }

    /// `data` сообщения для WebSocket backend.
    pub fn ws_data(&self) -> serde_json::Value {
        match self {
            PtyEvent::Started {
                channel,
                term,
                cols,
                rows,
            } => serde_json::json!({
                "channel": channel,
                "term": term,
                "cols": cols,
                "rows": rows,
            }),
            PtyEvent::Output { stream, data } => serde_json::json!({
                "stream": stream,
                "data": data,
            }),
            PtyEvent::Closed {
                reason,
                exit_code,
                signal,
                message,
            } => serde_json::json!({
                "reason": reason.ws_reason(),
                "cause": reason,
                "exit_code": exit_code,
                "signal": signal,
                "message": message,
            }),
        }
    }

    /// Конверт `{"type", "ts", "data"}`, как у остальных WS backend
    /// (`backend/app/plugins/ssh/ws.py`). `ts` — Unix-время в миллисекундах.
    ///
    /// Воркер кладёт эту строку в `stdout` IPC-кадра `status: "progress"`,
    /// backend пересылает её в терминальный WebSocket без переупаковки.
    pub fn to_ws_json(&self) -> String {
        self.to_ws_value().to_string()
    }

    /// То же, что [`PtyEvent::to_ws_json`], но готовым JSON-значением.
    pub fn to_ws_value(&self) -> serde_json::Value {
        serde_json::json!({
            "type": self.ws_type(),
            "ts": chrono::Utc::now().timestamp_millis(),
            "data": self.ws_data(),
        })
    }
}

/// Интерактивный терминал на отдельном канале SSH.
///
/// Создаётся через [`PtySession::open`]. Методы ввода/ресайза берут `&self`,
/// поэтому экземпляр можно положить в `Arc` и писать в него из разных задач.
pub struct PtySession {
    writer: Arc<ChannelWriteHalf<client::Msg>>,
    control: CancellationToken,
    closed: Arc<AtomicBool>,
    close_requested: Arc<AtomicBool>,
    channel: u32,
}

impl PtySession {
    /// Открыть PTY в существующей SSH-сессии.
    ///
    /// Возвращает управляющую половину и поток событий. `SshSession` должен жить
    /// всё время работы терминала: его `disconnect`/`close` закроет канал.
    pub async fn open(
        session: &SshSession,
        options: PtyOptions,
    ) -> Result<(Self, mpsc::Receiver<PtyEvent>)> {
        let PtyOptions {
            term,
            cols,
            rows,
            pixel_width,
            pixel_height,
            command,
            env,
            modes,
        } = options;

        let term = normalize_term(&term);
        let cols = cols.clamp(1, MAX_DIMENSION);
        let rows = rows.clamp(1, MAX_DIMENSION);

        let channel = session.open_session_channel().await?;

        // want_reply=false: ответ сервера на pty-req не несёт полезной информации,
        // а ждать его здесь значило бы задерживать открытие терминала.
        channel
            .request_pty(false, &term, cols, rows, pixel_width, pixel_height, &modes)
            .await?;

        // Переменные окружения выставляем до запуска shell, иначе они не попадут
        // в его окружение.
        for (name, value) in &env {
            if name.is_empty() {
                continue;
            }
            channel.set_env(false, name.clone(), value.clone()).await?;
        }

        match command
            .as_deref()
            .map(str::trim)
            .filter(|cmd| !cmd.is_empty())
        {
            Some(command) => channel.exec(true, command).await?,
            None => channel.request_shell(true).await?,
        }

        let channel_number = channel.id().number();
        let (reader, write_half) = channel.split();
        let writer = Arc::new(write_half);
        let closed = Arc::new(AtomicBool::new(false));
        let close_requested = Arc::new(AtomicBool::new(false));
        let control = CancellationToken::new();

        let (tx, rx) = mpsc::channel(EVENT_BUFFER);

        // Первое событие — готовность терминала: потребитель не гадает, когда можно
        // присылать ввод, а ждёт `started`. Очередь пустая, try_send гарантированно успешен.
        let _ = tx.try_send(PtyEvent::Started {
            channel: channel_number,
            term: term.clone(),
            cols,
            rows,
        });

        {
            let writer = Arc::clone(&writer);
            let closed = Arc::clone(&closed);
            let close_requested = Arc::clone(&close_requested);
            let control = control.clone();

            tokio::spawn(async move {
                pump_events(reader, writer, tx, control, closed, close_requested).await;
            });
        }

        Ok((
            Self {
                writer,
                control,
                closed,
                close_requested,
                channel: channel_number,
            },
            rx,
        ))
    }

    /// Номер SSH-канала. Удобно для логов и диагностики.
    pub fn channel_id(&self) -> u32 {
        self.channel
    }

    /// Закрыт ли канал (чтение из SSH уже завершилось).
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Отправить сырые байты в терминал. Это и обычные символы, и escape-коды
    /// стрелок, и `\x03` (Ctrl+C), и вставка из буфера обмена — всё как есть.
    pub async fn write(&self, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        if self.is_closed() {
            return Err(SynexError::Internal("terminal channel is closed".into()));
        }
        self.writer.data_bytes(data.to_vec()).await?;
        Ok(())
    }

    /// Отправить текст в терминал.
    pub async fn write_str(&self, data: &str) -> Result<()> {
        self.write(data.as_bytes()).await
    }

    /// Ctrl+C. Для PTY надёжнее послать сам байт `0x03`, чем отдельный сигнал:
    /// терминал сам сгенерирует `SIGINT` для foreground-группы процессов.
    pub async fn interrupt(&self) -> Result<()> {
        self.write(b"\x03").await
    }

    /// Послать сигнал удалённому процессу (RFC 4254, `signal`).
    pub async fn signal(&self, signal: Sig) -> Result<()> {
        self.writer.signal(signal).await?;
        Ok(())
    }

    /// Послать сигнал по имени: `INT`, `TERM`, `KILL`, `HUP`, `USR1` и т. п.
    /// Неизвестное имя — ошибка, а не молча проигнорированный запрос.
    pub async fn signal_name(&self, name: &str) -> Result<()> {
        let signal = signal_from_name(name)?;
        self.signal(signal).await
    }

    /// Сообщить серверу новый размер окна. Вызывать при ресайзе терминала.
    pub async fn resize(&self, cols: u32, rows: u32) -> Result<()> {
        let cols = cols.clamp(1, MAX_DIMENSION);
        let rows = rows.clamp(1, MAX_DIMENSION);
        self.writer.window_change(cols, rows, 0, 0).await?;
        Ok(())
    }

    /// Послать EOF (как Ctrl+D на пустой строке): shell завершится сам,
    /// а уже отправленный вывод успеет дойти.
    pub async fn eof(&self) -> Result<()> {
        self.close_requested.store(true, Ordering::SeqCst);
        self.writer.eof().await?;
        Ok(())
    }

    /// Закрыть канал: EOF и `close`. Последние события всё равно будут доставлены
    /// в очередь, если потребитель её читает.
    pub async fn close(&self) -> Result<()> {
        self.close_requested.store(true, Ordering::SeqCst);
        self.writer.eof().await?;
        self.writer.close().await?;
        Ok(())
    }

    /// Немедленно остановить чтение и закрыть канал. В очередь придёт
    /// [`PtyEvent::Closed`] с причиной [`PtyCloseReason::Cancelled`].
    pub fn cancel(&self) {
        self.control.cancel();
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        // Без явного close терминал не должен оставаться висеть: токен
        // останавливает задачу чтения, она закрывает канал.
        self.control.cancel();
    }
}

/// Цикл чтения SSH-канала. Живёт в отдельной задаче: `PtySession` не держит
/// ни `&mut SshSession`, ни лок сессии.
async fn pump_events(
    mut reader: russh::ChannelReadHalf,
    writer: Arc<ChannelWriteHalf<client::Msg>>,
    tx: mpsc::Sender<PtyEvent>,
    control: CancellationToken,
    closed: Arc<AtomicBool>,
    close_requested: Arc<AtomicBool>,
) {
    let mut decoder = Utf8Decoder::default();
    let mut exit_code: Option<i32> = None;
    let mut signal: Option<String> = None;
    let mut message: Option<String> = None;
    let mut cancelled = false;
    let mut receiver_gone = false;

    loop {
        tokio::select! {
            biased;

            _ = control.cancelled() => {
                cancelled = true;
                break;
            }

            msg = reader.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) => {
                        let text = decoder.push(&data);
                        match emit(&tx, PtyEvent::Output {
                            stream: OutputStream::Stdout,
                            data: text,
                        }, &control).await {
                            EmitOutcome::Sent => {}
                            EmitOutcome::ReceiverGone => {
                                receiver_gone = true;
                                break;
                            }
                            EmitOutcome::Cancelled => {
                                cancelled = true;
                                break;
                            }
                        }
                    }
                    Some(ChannelMsg::ExtendedData { data, ext }) => {
                        let text = decoder.push(&data);
                        let stream = if ext == 1 {
                            OutputStream::Stderr
                        } else {
                            OutputStream::Stdout
                        };
                        match emit(&tx, PtyEvent::Output { stream, data: text }, &control).await {
                            EmitOutcome::Sent => {}
                            EmitOutcome::ReceiverGone => {
                                receiver_gone = true;
                                break;
                            }
                            EmitOutcome::Cancelled => {
                                cancelled = true;
                                break;
                            }
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        exit_code = Some(i32::try_from(exit_status).unwrap_or(i32::MAX));
                    }
                    Some(ChannelMsg::ExitSignal {
                        signal_name,
                        error_message,
                        ..
                    }) => {
                        signal = Some(signal_name_string(&signal_name));
                        if !error_message.is_empty() {
                            message = Some(error_message);
                        }
                    }
                    // Eof означает только конец данных; exit status и Close
                    // обычно приходят следом, поэтому не выходим сразу.
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Success) | Some(ChannelMsg::WindowAdjusted { .. }) => {}
                    Some(ChannelMsg::Close) | Some(ChannelMsg::Failure) | None => break,
                    Some(_) => {}
                }
            }
        }
    }

    if cancelled || receiver_gone {
        let _ = writer.eof().await;
        let _ = writer.close().await;
    }

    // Хвост неполного UTF-8 символа: терять его молча нельзя.
    let tail = decoder.finish();
    if !tail.is_empty() {
        let _ = tx
            .send(PtyEvent::Output {
                stream: OutputStream::Stdout,
                data: tail,
            })
            .await;
    }

    let finished = exit_code.is_some() || signal.is_some();

    let reason = if cancelled {
        PtyCloseReason::Cancelled
    } else if receiver_gone {
        PtyCloseReason::Closed
    } else if close_requested.load(Ordering::SeqCst) {
        PtyCloseReason::Closed
    } else if finished {
        PtyCloseReason::Exited
    } else {
        PtyCloseReason::ConnectionLost
    };

    closed.store(true, Ordering::SeqCst);
    let _ = tx
        .send(PtyEvent::Closed {
            reason,
            exit_code,
            signal,
            message,
        })
        .await;
}

enum EmitOutcome {
    Sent,
    ReceiverGone,
    Cancelled,
}

/// Отправить событие, если потребитель ещё слушает. Ожидание места в очереди
/// прерывается отменой: иначе `drop`/`cancel` могли бы зависнуть за зависшим
/// потребителем, который не читает очередь.
async fn emit(
    tx: &mpsc::Sender<PtyEvent>,
    event: PtyEvent,
    control: &CancellationToken,
) -> EmitOutcome {
    // Пустые output-события не нужны: decoder может вернуть "" на неполном
    // символе или пустом пакете.
    if matches!(&event, PtyEvent::Output { data, .. } if data.is_empty()) {
        return EmitOutcome::Sent;
    }

    tokio::select! {
        biased;

        _ = control.cancelled() => EmitOutcome::Cancelled,

        result = tx.send(event) => {
            if result.is_ok() {
                EmitOutcome::Sent
            } else {
                EmitOutcome::ReceiverGone
            }
        }
    }
}

fn normalize_term(term: &str) -> String {
    let term = term.trim();
    let term = if term.is_empty() { DEFAULT_TERM } else { term };
    // TERM — короткое имя. Обрезаем на всякий случай, чтобы не гонять гигантскую
    // строку в pty-req.
    term.chars().take(64).collect()
}

fn default_modes() -> Vec<(Pty, u32)> {
    vec![
        (Pty::TTY_OP_ISPEED, 38_400),
        (Pty::TTY_OP_OSPEED, 38_400),
        (Pty::IUTF8, 1),
        (Pty::ECHO, 1),
        (Pty::ECHOE, 1),
        (Pty::ECHOK, 1),
        (Pty::ICANON, 1),
        (Pty::ISIG, 1),
        (Pty::OPOST, 1),
        (Pty::ONLCR, 1),
    ]
}

fn signal_name_string(signal: &Sig) -> String {
    match signal {
        Sig::ABRT => "ABRT",
        Sig::ALRM => "ALRM",
        Sig::FPE => "FPE",
        Sig::HUP => "HUP",
        Sig::ILL => "ILL",
        Sig::INT => "INT",
        Sig::KILL => "KILL",
        Sig::PIPE => "PIPE",
        Sig::QUIT => "QUIT",
        Sig::SEGV => "SEGV",
        Sig::TERM => "TERM",
        Sig::USR1 => "USR1",
        Sig::Custom(name) => name,
    }
    .to_string()
}

fn signal_from_name(name: &str) -> Result<Sig> {
    let signal = match name.trim().to_ascii_uppercase().as_str() {
        "ABRT" => Sig::ABRT,
        "ALRM" => Sig::ALRM,
        "FPE" => Sig::FPE,
        "HUP" => Sig::HUP,
        "ILL" => Sig::ILL,
        "INT" => Sig::INT,
        "KILL" => Sig::KILL,
        "PIPE" => Sig::PIPE,
        "QUIT" => Sig::QUIT,
        "SEGV" => Sig::SEGV,
        "TERM" => Sig::TERM,
        "USR1" => Sig::USR1,
        other => {
            return Err(SynexError::Internal(format!("unknown signal: {other}")));
        }
    };
    Ok(signal)
}

/// Потоковый декодер UTF-8: SSH-пакет может разрезать многобайтный символ
/// (например, кириллицу или эмодзи) на две части. Держим неполный хвост до
/// следующего пакета, а невосстановимые байты заменяем на `U+FFFD`.
#[derive(Default)]
struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();

        loop {
            let (valid, error_len) = match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    break;
                }
                Err(err) => (err.valid_up_to(), err.error_len()),
            };

            if valid > 0 {
                // valid_up_to гарантирует корректный UTF-8 в этом префиксе.
                let text = std::str::from_utf8(&self.pending[..valid])
                    .expect("valid_up_to marks a valid UTF-8 prefix");
                out.push_str(text);
                self.pending.drain(..valid);
            }

            match error_len {
                // Битая последовательность: её уже не «дочитать». Заменяем.
                Some(len) => {
                    out.push('\u{FFFD}');
                    self.pending.drain(..len);
                }
                // Неполный символ в конце буфера: ждём следующую порцию.
                None => break,
            }
        }

        out
    }

    fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let text = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_default_to_a_usable_terminal() {
        let options = PtyOptions::default();
        assert_eq!(options.term, DEFAULT_TERM);
        assert_eq!(options.dimensions(), (DEFAULT_COLS, DEFAULT_ROWS));
        assert!(options.command.is_none());
        assert!(!options.modes.is_empty());
    }

    #[test]
    fn dimensions_never_become_zero_or_huge() {
        let options = PtyOptions {
            cols: 0,
            rows: u32::MAX,
            ..PtyOptions::default()
        };
        assert_eq!(options.dimensions(), (1, MAX_DIMENSION));
    }

    #[test]
    fn empty_term_is_replaced() {
        assert_eq!(normalize_term("  "), DEFAULT_TERM);
        assert_eq!(normalize_term("xterm"), "xterm");
    }

    #[test]
    fn decoder_keeps_multibyte_character_split_across_chunks() {
        let mut decoder = Utf8Decoder::default();
        let bytes = "привет".as_bytes();

        // Первый байт «п» — начало двухбайтного символа, декодировать нечего.
        assert_eq!(decoder.push(&bytes[..1]), "");
        assert_eq!(decoder.push(&bytes[1..]), "привет");
    }

    #[test]
    fn decoder_replaces_invalid_bytes() {
        let mut decoder = Utf8Decoder::default();
        assert_eq!(decoder.push(&[0xFF]), "\u{FFFD}");
        assert_eq!(decoder.push(b"ok"), "ok");
    }

    #[test]
    fn decoder_flushes_incomplete_tail() {
        let mut decoder = Utf8Decoder::default();
        // Начало трёхбайтного символа «€» без продолжения.
        assert_eq!(decoder.push(&[0xE2, 0x82]), "");
        assert!(!decoder.finish().is_empty());
        assert_eq!(decoder.finish(), "");
    }

    #[test]
    fn ws_envelope_matches_backend_protocol() {
        let event = PtyEvent::Output {
            stream: OutputStream::Stdout,
            data: "hello".into(),
        };
        let json: serde_json::Value =
            serde_json::from_str(&event.to_ws_json()).expect("valid json");

        assert_eq!(json["type"], "output");
        assert!(json["ts"].is_i64());
        assert_eq!(json["data"]["stream"], "stdout");
        assert_eq!(json["data"]["data"], "hello");
    }

    #[test]
    fn closed_event_reports_reason() {
        let event = PtyEvent::Closed {
            reason: PtyCloseReason::ConnectionLost,
            exit_code: None,
            signal: None,
            message: None,
        };
        let json = event.to_ws_value();
        assert_eq!(json["type"], "closed");
        assert_eq!(json["data"]["reason"], "worker_connection_lost");
        assert_eq!(json["data"]["cause"], "connection_lost");
    }

    #[test]
    fn closed_event_carries_exit_status() {
        let event = PtyEvent::Closed {
            reason: PtyCloseReason::Exited,
            exit_code: Some(130),
            signal: Some("INT".into()),
            message: None,
        };
        let json = event.to_ws_value();
        assert_eq!(json["type"], "closed");
        assert_eq!(json["data"]["reason"], "closed");
        assert_eq!(json["data"]["exit_code"], 130);
        assert_eq!(json["data"]["signal"], "INT");
    }

    #[test]
    fn signal_names_are_parsed_case_insensitively() {
        assert!(matches!(signal_from_name("int"), Ok(Sig::INT)));
        assert!(matches!(signal_from_name(" TERM "), Ok(Sig::TERM)));
        assert!(signal_from_name("NOPE").is_err());
    }

    #[test]
    fn started_event_is_the_readiness_signal() {
        let event = PtyEvent::Started {
            channel: 3,
            term: "xterm-256color".into(),
            cols: 120,
            rows: 40,
        };
        let json = event.to_ws_value();
        assert_eq!(json["type"], "started");
        assert_eq!(json["data"]["channel"], 3);
        assert_eq!(json["data"]["cols"], 120);
        assert_eq!(json["data"]["rows"], 40);
    }

    #[test]
    fn events_round_trip_through_serde() {
        let events = [
            PtyEvent::Started {
                channel: 1,
                term: "xterm".into(),
                cols: 80,
                rows: 24,
            },
            PtyEvent::Output {
                stream: OutputStream::Stderr,
                data: "oops".into(),
            },
            PtyEvent::Closed {
                reason: PtyCloseReason::Cancelled,
                exit_code: None,
                signal: None,
                message: None,
            },
        ];

        for event in events {
            let encoded = serde_json::to_string(&event).expect("serialize");
            let decoded: PtyEvent = serde_json::from_str(&encoded).expect("deserialize");
            assert_eq!(decoded, event);
        }
    }
}
