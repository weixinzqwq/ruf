use super::protocol::{Direction, Packet};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Local, Utc};
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const QUEUED_BYTES: usize = 8 * 1024 * 1024;
const FLUSH_INTERVAL: Duration = Duration::from_millis(200);
const IGNORED_LOG_CMDS: &[&str] = &["honorMsgDispatch", "MA240628_talk"];

pub(super) fn is_ignored_command(command: &str) -> bool {
    IGNORED_LOG_CMDS.contains(&command)
}

pub fn record(now: DateTime<Utc>, elapsed_us: u64, packet: &Packet) -> Option<Value> {
    if is_ignored_command(&packet.command) {
        return None;
    }
    let mut row = json!({
        "timeLocal": now.with_timezone(&Local).format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
        "elapsedUs": elapsed_us,
        "direction": if packet.direction == Direction::Send { "send" } else { "recv" },
    });
    if !packet.command.is_empty() {
        row["cmd"] = json!(packet.command);
    }
    if let Some(id) = packet.extension_id {
        row["extensionId"] = json!(id);
    }
    if let Some(kind) = packet.message_type {
        row["type"] = kind.into();
    }
    if packet.action == Some(10016)
        || matches!(packet.command.as_str(), "logIn" | "logOK" | "logKO")
    {
        row["param"] = json!("<登录帧已脱敏>");
    } else if let Some(param) = &packet.parameters {
        row["param"] = param.clone();
    }
    Some(row)
}

/// Only gameplay fields are needed to check the panel against the packet stream.
pub(super) fn battle_evidence(snapshot: Option<&Value>) -> Value {
    let Some(state) = snapshot else {
        return json!({"state":"unknown","enemyPets":null});
    };
    let pets = state["enemy"]["pets"].as_array().map(|pets| {
        pets.iter()
            .map(|pet| {
                let skills = pet["skills"].as_array().map(|items| {
                    items
                        .iter()
                        .map(|skill| json!({"id":skill["id"],"pp":skill["pp"],"cd":skill["cd"]}))
                        .collect::<Vec<_>>()
                });
                let loadout = pet["loadout"].as_object().map(|groups| {
                    groups
                        .iter()
                        .map(|(name, group)| {
                            let ids = group["items"].as_array().map(|items| {
                                items
                                    .iter()
                                    .filter_map(|item| item["id"].as_i64())
                                    .collect::<Vec<_>>()
                            });
                            (name.clone(), json!({"state":group["state"],"ids":ids}))
                        })
                        .collect::<serde_json::Map<_, _>>()
                });
                json!({"slotId":pet["slotId"],"raceId":pet["raceId"],"currentHp":pet["currentHp"],
               "maximumHp":pet["maximumHp"],"skills":skills,"loadout":loadout})
            })
            .collect::<Vec<_>>()
    });
    json!({"state":state["state"],"lastCommand":state["lastCommand"],"enemyPets":pets})
}

#[derive(Clone, Default)]
pub struct LogStatus {
    pub file: Option<String>,
    pub error: Option<String>,
    pub enabled: bool,
    pub pending: bool,
}

enum Entry {
    Packet(String, Option<String>),
    TcpRecv(String, usize),
}

impl Entry {
    fn size(&self) -> usize {
        match self {
            Self::Packet(line, checkpoint) => {
                line.len() + 1 + checkpoint.as_ref().map_or(0, String::len)
            }
            Self::TcpRecv(line, _) => line.len() + 1,
        }
    }
}

pub struct Logger {
    sender: mpsc::SyncSender<Entry>,
    finish: mpsc::Sender<Value>,
    job: JoinHandle<()>,
    queued_bytes: Arc<AtomicUsize>,
    pub dropped: Arc<AtomicU64>,
    dropped_tcp: u64,
}

impl Logger {
    pub fn finished(&self) -> bool {
        self.job.is_finished()
    }

    pub fn start(
        root: &Path,
        status: Arc<Mutex<LogStatus>>,
        dropped: Arc<AtomicU64>,
        mut start: Value,
    ) -> io::Result<Self> {
        let (sender, rx) = mpsc::sync_channel::<Entry>(512);
        let (finish, finished) = mpsc::channel::<Value>();
        let queued_bytes = Arc::new(AtomicUsize::new(0));
        let pending = queued_bytes.clone();
        let dir = root.join("logs");
        let suffix = format!(
            "{}-{}.jsonl",
            Local::now().format("%Y%m%d-%H%M%S-%f"),
            std::process::id()
        );
        let file = format!("aola-recv-{suffix}");
        let tcp_file = format!("aola-tcp-recv-{suffix}");
        start["packetFile"] = json!(file);
        start["tcpRecvFile"] = json!(tcp_file);
        *status.lock().unwrap() = LogStatus {
            pending: true,
            ..Default::default()
        };
        let job = thread::Builder::new()
            .name("wx-packet-log".into())
            .spawn(move || {
                let open = |name: &str| {
                    OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(dir.join(name))
                };
                let mut audit = None;
                let mut written = 0u64;
                let mut tcp_chunks = 0u64;
                let mut tcp_bytes = 0u64;
                let write = || -> io::Result<()> {
                    fs::create_dir_all(&dir)?;
                    let mut evidence = BufWriter::new(open(&format!("aola-audit-{suffix}"))?);
                    writeln!(evidence, "{start}")?;
                    evidence.flush()?;
                    audit = Some(evidence);
                    let evidence = audit.as_mut().unwrap();
                    let dest = open(&file)?;
                    let mut writer = BufWriter::with_capacity(64 * 1024, dest);
                    let mut tcp = BufWriter::with_capacity(64 * 1024, open(&tcp_file)?);
                    *status.lock().unwrap() = LogStatus {
                        file: Some(dir.join(file).to_string_lossy().into_owned()),
                        enabled: true,
                        ..Default::default()
                    };
                    let mut last = Instant::now();
                    let mut dirty = false;
                    loop {
                        match rx.recv_timeout(FLUSH_INTERVAL) {
                            Ok(entry) => {
                                let size = entry.size();
                                match entry {
                                    Entry::Packet(line, checkpoint) => {
                                        writeln!(writer, "{line}")?;
                                        written += 1;
                                        if let Some(state) = checkpoint {
                                            writeln!(evidence, "{state}")?;
                                        }
                                    }
                                    Entry::TcpRecv(line, len) => {
                                        writeln!(tcp, "{line}")?;
                                        tcp_chunks += 1;
                                        tcp_bytes += len as u64;
                                    }
                                }
                                pending.fetch_sub(size, Ordering::Relaxed);
                                dirty = true;
                            }
                            Err(mpsc::RecvTimeoutError::Timeout) => {}
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                writer.flush()?;
                                return tcp.flush();
                            }
                        }
                        if dirty && last.elapsed() >= FLUSH_INTERVAL {
                            writer.flush()?;
                            tcp.flush()?;
                            evidence.flush()?;
                            last = Instant::now();
                            dirty = false;
                        }
                    }
                };
                let error = write().err().map(|e| e.to_string());
                drop(rx);
                {
                    let mut state = status.lock().unwrap();
                    state.pending = false;
                    state.enabled = false;
                    state.error = error.clone();
                }
                if let (Some(mut audit), Ok(mut end)) = (audit, finished.recv()) {
                    // The buffered packet count is durable through flush only when writeError is null.
                    end["writtenRows"] = json!(written);
                    end["writtenTcpChunks"] = json!(tcp_chunks);
                    end["writtenTcpBytes"] = json!(tcp_bytes);
                    end["writeError"] = json!(error);
                    if let Err(e) = writeln!(audit, "{end}").and_then(|_| audit.flush()) {
                        status.lock().unwrap().error = Some(e.to_string());
                    }
                }
            })?;
        Ok(Self {
            sender,
            finish,
            job,
            queued_bytes,
            dropped,
            dropped_tcp: 0,
        })
    }

    pub fn push(&self, row: &Value, checkpoint: Option<Value>) {
        let line = row.to_string();
        let checkpoint = checkpoint.map(|value| value.to_string());
        if !self.enqueue(Entry::Packet(line, checkpoint)) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn tcp_recv(
        &mut self,
        now: DateTime<Utc>,
        elapsed_us: u64,
        socket: u64,
        offset: u64,
        bytes: &[u8],
    ) {
        let row = json!({
            "timeLocal": now.with_timezone(&Local).format("%Y-%m-%dT%H:%M:%S%.6f").to_string(),
            "elapsedUs": elapsed_us, "socket": socket, "offset": offset,
            "length": bytes.len(), "base64": STANDARD.encode(bytes),
        });
        if !self.enqueue(Entry::TcpRecv(row.to_string(), bytes.len())) {
            self.dropped_tcp += 1;
        }
    }

    fn enqueue(&self, entry: Entry) -> bool {
        let size = entry.size();
        if self
            .queued_bytes
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_add(size).filter(|n| *n <= QUEUED_BYTES)
            })
            .is_err()
        {
            return false;
        }
        if self.sender.try_send(entry).is_err() {
            self.queued_bytes.fetch_sub(size, Ordering::Relaxed);
            return false;
        }
        true
    }

    pub fn close(self, mut end: Value) -> JoinHandle<()> {
        end["droppedTcpChunks"] = json!(self.dropped_tcp);
        let _ = self.finish.send(end);
        drop(self.sender);
        self.job
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(command: &str) -> Packet {
        Packet {
            direction: Direction::Receive,
            length: 32,
            connection_player_id: Some(123),
            outer_sequence: Some(3),
            message_type: Some(1),
            action: Some(9),
            command: command.into(),
            extension_id: Some(13),
            parameters: Some(json!({"text":"fixture"})),
            summary: "legacy summary".into(),
            export: None,
        }
    }

    #[test]
    fn record_writes_local_and_monotonic_microseconds() {
        let now = DateTime::parse_from_rfc3339("2026-12-05T12:34:56.123456Z")
            .unwrap()
            .with_timezone(&Utc);
        let local = now.with_timezone(&Local).naive_local();
        let expected = local.format("%Y-%m-%dT%H:%M:%S.123456").to_string();
        assert_eq!(
            record(now, 987654, &packet("test")),
            Some(json!({
                "timeLocal": expected,
                "elapsedUs": 987654,
                "direction": "recv",
                "cmd": "test",
                "extensionId": 13,
                "type": 1,
                "param": {"text":"fixture"},
            }))
        );
    }

    #[test]
    fn record_ignores_noisy_commands_and_redacts_login_params() {
        let now = Utc::now();
        for command in ["honorMsgDispatch", "MA240628_talk"] {
            assert_eq!(record(now, 987654, &packet(command)), None);
        }
        for (command, action) in [("other", 10016), ("logIn", 9), ("logOK", 9), ("logKO", 9)] {
            let mut packet = packet(command);
            packet.action = Some(action);
            let row = record(now, 987654, &packet).unwrap();
            assert_eq!(row["param"], "<登录帧已脱敏>");
            assert!(row.get("rawHex").is_none());
        }
    }
}
