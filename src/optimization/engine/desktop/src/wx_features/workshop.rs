//! Parse workshop scripts and advance one operation at a time.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    id: u16,
    cmd: String,
    param: Value,
}

enum Action {
    Message(Message),
    Delay(f64),
    Wait,
}

struct Step {
    line: usize,
    action: Action,
}

impl Step {
    fn summary(&self) -> Value {
        let line = self.line;
        match &self.action {
            Action::Message(message) => {
                let param = message.param.as_object();
                let fields = param.map_or(0, |p| p.keys().filter(|k| k.as_str() != ":ext_seq;").count());
                let mut row = json!({"line":line,"kind":"message","id":message.id,"cmd":message.cmd,"fields":fields});
                if message.id == 13 && message.cmd == "1212" && param.is_some_and(|p| p.is_empty()) {
                    row["action"] = json!("readOwnBag");
                }
                row
            }
            Action::Delay(seconds) => json!({"line":line,"kind":"delay","seconds":seconds}),
            Action::Wait => json!({"line":line,"kind":"wait"}),
        }
    }
}

fn action(text: &str) -> Result<Action, String> {
    if text == "#wait" {
        return Ok(Action::Wait);
    }
    if let Some(value) = text
        .strip_prefix("#time")
        .and_then(|rest| rest.trim_start().strip_prefix('='))
    {
        let value = value.trim();
        let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
        if digits.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
            if let Ok(seconds) = value.parse::<f64>() {
                if seconds.is_finite() && seconds >= 0.0 {
                    return Ok(Action::Delay(seconds));
                }
            }
        }
        return Err("#time 需要有限、非负的十进制秒数".into());
    }
    let raw = text.strip_prefix("#send=").ok_or("无法识别的指令")?;
    let message: Message = serde_json::from_str(raw)
        .map_err(|e| format!("#send 需要 id、cmd 和 param（{e}）"))?;
    let param = message.param.as_object();
    if param.is_none() && !message.param.is_null() {
        return Err("param 需要对象或 null".into());
    }
    if message.cmd.is_empty()
        || message.cmd.trim() != message.cmd
        || message.cmd.encode_utf16().count() > 256
    {
        return Err("cmd 需要 1～256 个字符，首尾不能有空白".into());
    }
    Ok(Action::Message(message))
}

fn parse(payload: &Value) -> Result<Vec<Step>, String> {
    let script = payload["text"]
        .as_str()
        .ok_or("InvalidArguments: 缺少脚本文本")?;
    let mut steps = Vec::new();
    let mut segment = String::new();
    let (mut quoted, mut escaped) = (false, false);
    let mut start = 1;
    let mut finish = |text: &str, line: usize| -> Result<(), String> {
        if text.trim().is_empty() {
            return Ok(());
        }
        if steps.len() >= 1024 {
            return Err("InvalidArguments: 单次演练最多 1024 步".into());
        }
        let action = action(text.trim()).map_err(|e| format!("InvalidArguments: 第 {line} 行，{e}"))?;
        steps.push(Step { line, action });
        Ok(())
    };
    for (index, line) in script.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim_start().starts_with("//") && !quoted {
            continue;
        }
        for ch in line.chars().chain(std::iter::once('\n')) {
            if ch == '|' && !quoted {
                finish(&segment, start)?;
                segment.clear();
                continue;
            }
            if segment.is_empty() {
                if ch.is_whitespace() {
                    continue;
                }
                start = index + 1;
            }
            segment.push(ch);
            if escaped {
                escaped = false;
            } else if quoted && ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                quoted = !quoted;
            }
        }
    }
    finish(&segment, start)?;
    if steps.is_empty() {
        return Err("InvalidArguments: 请输入至少一条指令".into());
    }
    Ok(steps)
}

const MAX_ROUNDS: usize = 10_000;

fn parse_schedule(payload: &Value) -> Result<(usize, Duration), String> {
    let rounds = match payload.get("rounds") {
        None | Some(Value::Null) => 1,
        Some(value) => {
            let count = value
                .as_u64()
                .ok_or("InvalidArguments: 发送轮数须为 1 到 10000 的整数")?;
            let count = usize::try_from(count)
                .ok()
                .filter(|&n| (1..=MAX_ROUNDS).contains(&n))
                .ok_or("InvalidArguments: 发送轮数须为 1 到 10000 的整数")?;
            count
        }
    };
    let interval = match payload.get("roundInterval") {
        None | Some(Value::Null) => Duration::ZERO,
        Some(value) => {
            let seconds = value
                .as_f64()
                .filter(|s| s.is_finite() && *s >= 0.0)
                .ok_or("InvalidArguments: 每轮间隔须为不小于 0 的有限秒数")?;
            Duration::try_from_secs_f64(seconds)
                .map_err(|_| "InvalidArguments: 每轮间隔超出可用范围".to_owned())?
        }
    };
    Ok((rounds, interval))
}

pub(crate) fn validate(payload: &Value) -> Result<Value, String> {
    let (rounds, interval) = parse_schedule(payload)?;
    let steps: Vec<_> = parse(payload)?.iter().map(Step::summary).collect();
    let own_bag = rounds == 1 && steps.len() == 1 && steps[0]["action"] == "readOwnBag";
    Ok(json!({"steps":steps,"canReadOwnBag":own_bag,"rounds":rounds,"roundInterval":interval.as_secs_f64()}))
}

const SEND_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum RunState {
    #[default]
    Idle,
    Running,
    Finished,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Progress {
    Pending,
    Sent,
    Delaying,
    Waiting,
    Done,
    Failed,
}

#[derive(Default)]
pub(crate) struct WorkshopRunner {
    state: RunState,
    steps: Vec<(Step, Progress)>,
    index: usize,
    sent: usize,
    rounds: usize,
    round: usize,
    round_interval: Duration,
    waiting_round: bool,
    next_at: Option<Instant>,
    send_after: Option<Instant>,
    reason: Option<String>,
}

fn delay_deadline(now: Instant, seconds: f64) -> Option<Instant> {
    now.checked_add(Duration::try_from_secs_f64(seconds).ok()?)
}

impl WorkshopRunner {
    pub(crate) fn start(&mut self, payload: &Value, now: Instant) -> Result<Value, String> {
        if self.state == RunState::Running {
            return Err("Busy: 有脚本正在执行".into());
        }
        let (rounds, round_interval) = parse_schedule(payload)?;
        if rounds > 1 && now.checked_add(round_interval).is_none() {
            return Err("InvalidArguments: 每轮间隔超出可用范围".into());
        }
        let steps = parse(payload)?;
        for step in &steps {
            if let Action::Delay(seconds) = step.action
                && delay_deadline(now, seconds).is_none()
            {
                return Err(format!("InvalidArguments: 第 {} 行，#time 超出可用范围", step.line));
            }
        }
        self.steps = steps.into_iter().map(|step| (step, Progress::Pending)).collect();
        self.state = RunState::Running;
        self.index = 0;
        self.sent = 0;
        self.rounds = rounds;
        self.round = 1;
        self.round_interval = round_interval;
        self.waiting_round = false;
        self.next_at = Some(self.send_after.map_or(now, |deadline| deadline.max(now)));
        self.reason = None;
        Ok(self.status())
    }

    pub(crate) fn stop(&mut self) -> Value {
        if self.state == RunState::Running {
            self.state = RunState::Stopped;
            self.waiting_round = false;
            self.next_at = None;
        }
        self.status()
    }

    pub(crate) fn next_wake(&self) -> Option<Instant> {
        self.next_at
    }

    pub(crate) fn is_running(&self) -> bool {
        self.state == RunState::Running
    }

    pub(crate) fn tick(&mut self, now: Instant, in_battle: bool, send: impl FnOnce(&Value) -> Result<(), String>) {
        if self.state != RunState::Running || self.next_at.is_some_and(|deadline| now < deadline) {
            return;
        }
        if self.waiting_round {
            self.waiting_round = false;
            self.round += 1;
            self.index = 0;
            for (_, progress) in &mut self.steps {
                *progress = Progress::Pending;
            }
            self.next_at = Some(self.send_after.map_or(now, |deadline| deadline.max(now)));
            return;
        }
        let (step, progress) = &mut self.steps[self.index];
        self.next_at = Some(now);
        let result = match &step.action {
            Action::Message(message) => {
                let mut param = message.param.as_object().cloned().unwrap_or_default();
                param.remove(":ext_seq;");
                self.send_after = Some(now + SEND_INTERVAL);
                self.next_at = self.send_after;
                send(&json!({"id":message.id,"cmd":message.cmd,"param":param})).map(|()| {
                    self.sent += 1;
                    Progress::Sent
                })
            }
            Action::Delay(seconds) if *progress != Progress::Delaying => {
                if let Some(deadline) = delay_deadline(now, *seconds) {
                    *progress = Progress::Delaying;
                    self.next_at = Some(deadline);
                    return;
                }
                Err("#time 超出可用范围".into())
            }
            Action::Wait if in_battle => {
                *progress = Progress::Waiting;
                self.next_at = None;
                return;
            }
            Action::Delay(_) | Action::Wait => Ok(Progress::Done),
        };
        match result {
            Ok(result) => {
                *progress = result;
                self.index += 1;
                if self.index == self.steps.len() {
                    if self.round < self.rounds {
                        if self.round_interval.is_zero() {
                            self.round += 1;
                            self.index = 0;
                            for (_, step_progress) in &mut self.steps {
                                *step_progress = Progress::Pending;
                            }
                            self.next_at = Some(self.send_after.map_or(now, |deadline| deadline.max(now)));
                        } else if let Some(deadline) = now.checked_add(self.round_interval) {
                            self.waiting_round = true;
                            self.next_at = Some(self.send_after.map_or(deadline, |cool| cool.max(deadline)));
                        } else {
                            self.state = RunState::Failed;
                            self.next_at = None;
                            self.reason = Some("每轮间隔超出可用范围".into());
                        }
                    } else {
                        self.state = RunState::Finished;
                        self.next_at = None;
                    }
                }
            }
            Err(reason) => {
                *progress = Progress::Failed;
                self.state = RunState::Failed;
                self.waiting_round = false;
                self.next_at = None;
                self.reason = Some(reason);
            }
        }
    }

    pub(crate) fn status(&self) -> Value {
        let results: Vec<_> = self.steps.iter().map(|(step, progress)| {
            let mut row = step.summary();
            row["status"] = json!(progress);
            if *progress == Progress::Failed {
                row["reason"] = json!(self.reason);
            }
            row
        }).collect();
        let waiting = if self.state == RunState::Running {
            if self.waiting_round {
                Some("round")
            } else {
                match self.steps.get(self.index).map(|(_, progress)| progress) {
                    Some(Progress::Delaying) => Some("delay"),
                    Some(Progress::Waiting) => Some("battle"),
                    _ => None,
                }
            }
        } else {
            None
        };
        // During an interval (even if stopped there), the last step has already completed.
        let completed = if self.index == self.steps.len() {
            self.round
        } else {
            self.round.saturating_sub(1)
        };
        json!({"state":self.state,"step":self.index+1,"sent":self.sent,"round":self.round,"rounds":self.rounds,
              "completedRounds":completed,
              "waiting":waiting,"results":results,"reason":self.reason})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_null_param_rehearses_without_granting_the_native_action() {
        let result = validate(&json!({"text": "#send={\"id\":13,\"cmd\":\"1212\",\"param\":null}|"})).unwrap();
        assert_eq!(result["steps"][0]["fields"], 0);
        assert_eq!(result["canReadOwnBag"], false);
    }

    #[test]
    fn only_a_single_targetless_own_bag_read_offers_the_native_action() {
        let single = r#"#send={"id":13,"cmd":"1212","param":{}}|"#;
        assert_eq!(
            validate(&json!({"text":single})).unwrap()["canReadOwnBag"],
            true
        );
        for text in [
            single.replace("1212", "other"),
            single.replace("{}", r#"{"owner":7}"#),
            format!("{single} #wait"),
            format!("{single}{single}"),
        ] {
            assert_eq!(
                validate(&json!({"text":text})).unwrap()["canReadOwnBag"],
                false
            );
        }
    }

    #[test]
    fn rehearsal_validates_all_steps_and_preserves_source_lines() {
        let text = "\u{feff}// note\r\n#send={\"cmd\":\"demo\",\"id\":3,\"param\":{\"x\":\"a|\\\"b\",\"y\":7}} |\n #time = +0.5 | #wait";
        let steps = validate(&json!({"text":text})).unwrap();
        assert_eq!(
            steps["steps"],
            json!([
                {"line":2,"kind":"message","id":3,"cmd":"demo","fields":2},
                {"line":3,"kind":"delay","seconds":0.5}, {"line":3,"kind":"wait"}
            ])
        );
        for invalid in [
            "// only",
            "#wait |\n #time = -3",
            "#time=1e5",
            r#"#send={"id":1,"cmd":"x","param":[]}"#,
            r#"#send={"id":1,"id":2,"cmd":"x","param":{}}"#,
        ] {
            assert!(validate(&json!({"text":invalid})).is_err(), "{invalid}");
        }
    }

    #[test]
    fn runner_applies_cooldown_delay_and_battle_wait() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut runner = WorkshopRunner::default();
        let script = json!({"text": r#"#send={"id":13,"cmd":"first","param":{"x":1,":ext_seq;":7}} |
            #time=0.5 | #wait | #send={"id":13,"cmd":"second","param":null}"#});
        let status = runner.start(&script, now).unwrap();
        assert_eq!(status["state"], "running");
        assert_eq!(status["step"], 1);
        assert!(status["results"][0].get("param").is_none());
        assert!(runner.start(&script, now).is_err());

        runner.tick(now, true, |payload| {
            assert_eq!(payload, &json!({"id":13,"cmd":"first","param":{"x":1}}));
            Ok(())
        });
        assert_eq!(runner.next_wake(), Some(at(200)));
        runner.tick(at(199), true, |_| panic!("sent during cooldown"));
        assert_eq!(runner.status()["step"], 2);
        runner.tick(at(200), true, |_| panic!("sent during delay setup"));
        assert_eq!(runner.status()["waiting"], "delay");
        assert_eq!(runner.next_wake(), Some(at(700)));
        runner.tick(at(699), true, |_| panic!("sent before delay elapsed"));
        assert_eq!(runner.status()["step"], 2);
        runner.tick(at(700), true, |_| panic!("advanced more than one step"));
        runner.tick(at(700), true, |_| panic!("sent during battle"));
        assert_eq!(runner.status()["waiting"], "battle");
        assert_eq!(runner.next_wake(), None);
        runner.tick(at(900), true, |_| panic!("sent while still in battle"));
        assert_eq!(runner.status()["step"], 3);
        runner.tick(at(900), false, |_| panic!("wait should advance alone"));
        runner.tick(at(900), false, |payload| {
            assert_eq!(payload, &json!({"id":13,"cmd":"second","param":{}}));
            Ok(())
        });

        let status = runner.status();
        assert_eq!(status["state"], "finished");
        assert_eq!(status["step"], 5);
        assert_eq!(status["sent"], 2);
        assert_eq!(status["results"][0]["status"], "sent");
        assert_eq!(status["results"][1]["status"], "done");
        assert_eq!(status["results"][2]["status"], "done");
        assert_eq!(status["results"][3]["status"], "sent");
        assert_eq!(runner.next_wake(), None);
    }

    #[test]
    fn runner_marks_failure_and_does_not_send_remaining_steps() {
        let now = Instant::now();
        let mut runner = WorkshopRunner::default();
        let script = json!({"text": r#"#wait | #send={"id":13,"cmd":"first","param":{}} |
            #send={"id":13,"cmd":"second","param":{}}"#});
        runner.start(&script, now).unwrap();
        runner.tick(now, false, |_| panic!("wait dispatch"));
        runner.tick(now, false, |_| Err("连接已断开".into()));
        let status = runner.status();
        assert_eq!(status["state"], "failed");
        assert_eq!(status["sent"], 0);
        assert_eq!(status["results"][1]["status"], "failed");
        assert_eq!(status["results"][1]["reason"], "连接已断开");
        assert_eq!(status["results"][2]["status"], "pending");
        assert_eq!(runner.next_wake(), None);
        runner.tick(now + SEND_INTERVAL, false, |_| panic!("continued after failure"));
    }

    #[test]
    fn stopping_on_session_change_discards_pending_dispatches() {
        let now = Instant::now();
        let mut runner = WorkshopRunner::default();
        let old = json!({"text": r#"#send={"id":13,"cmd":"old-start","param":{}} |
            #send={"id":13,"cmd":"old-pending","param":{}}"#});
        let new = json!({"text": r#"#send={"id":13,"cmd":"new-start","param":{}}"#});
        runner.start(&old, now).unwrap();
        runner.tick(now, false, |_| Ok(()));
        assert_eq!(runner.stop()["state"], "stopped");
        assert_eq!(runner.next_wake(), None);
        runner.tick(now, false, |_| panic!("continued after stop"));
        runner.start(&new, now).unwrap();
        runner.tick(now, false, |_| panic!("ignored cooldown across restart"));
        runner.tick(now + SEND_INTERVAL, false, |payload| {
            assert_eq!(payload["cmd"], "new-start");
            Ok(())
        });
        assert_eq!(runner.status()["state"], "finished");
    }

    #[test]
    fn runner_rejects_an_invalid_later_step_before_dispatch() {
        let now = Instant::now();
        let mut runner = WorkshopRunner::default();
        let script = json!({"text": r#"#send={"id":13,"cmd":"first","param":{}} |
            #time=1000000000000000000000"#});
        assert!(validate(&script).is_ok());
        let error = runner.start(&script, now).unwrap_err();
        assert!(error.contains("第 2 行"), "{error}");
        assert_eq!(runner.status()["state"], "idle");
        runner.tick(now, false, |_| panic!("sent despite invalid later step"));
    }

    #[test]
    fn completed_rounds_exclude_partial_rounds_and_survive_stop() {
        let now = Instant::now();
        let mut runner = WorkshopRunner::default();
        let mut script = json!({"text":"#wait | #wait","rounds":3,"roundInterval":1});
        assert_eq!(runner.start(&script, now).unwrap()["completedRounds"], 0);
        runner.tick(now, false, |_| unreachable!());
        assert_eq!(runner.status()["completedRounds"], 0);
        runner.tick(now, false, |_| unreachable!());
        assert_eq!(runner.stop()["completedRounds"], 1);

        script["roundInterval"] = json!(0);
        runner.start(&script, now).unwrap();
        for _ in 0..3 {
            runner.tick(now, false, |_| unreachable!());
        }
        assert_eq!(runner.stop()["completedRounds"], 1);
    }

    #[test]
    fn runner_repeats_multiple_rounds_with_round_interval() {
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut runner = WorkshopRunner::default();
        let script = json!({
            "text": r#"#send={"id":42,"cmd":"ping","param":{"i":1}}|"#,
            "rounds": 3,
            "roundInterval": 0.5
        });
        assert!(validate(&script).is_ok());
        assert!(validate(&json!({"text": r#"#send={"id":42,"cmd":"ping","param":{}}|"#, "rounds": 0})).is_err());
        assert!(validate(&json!({"text": r#"#send={"id":42,"cmd":"ping","param":{}}|"#, "roundInterval": -0.1})).is_err());

        let status = runner.start(&script, now).unwrap();
        assert_eq!(status["round"], 1);
        assert_eq!(status["rounds"], 3);

        let mut sent = 0;
        runner.tick(now, false, |_| { sent += 1; Ok(()) });
        assert_eq!(sent, 1);
        assert_eq!(runner.status()["waiting"], "round");
        assert_eq!(runner.next_wake(), Some(at(500)));

        runner.tick(at(499), false, |_| panic!("sent before round interval"));
        runner.tick(at(500), false, |_| panic!("should only transition round first"));
        assert_eq!(runner.status()["round"], 2);
        assert_eq!(runner.status()["completedRounds"], 1);
        assert_eq!(runner.status()["waiting"], Value::Null);
        runner.tick(at(500), false, |_| { sent += 1; Ok(()) });
        assert_eq!(sent, 2);
        assert_eq!(runner.status()["waiting"], "round");
        assert_eq!(runner.next_wake(), Some(at(1000)));

        runner.tick(at(1000), false, |_| panic!("should only transition round 3"));
        assert_eq!(runner.status()["round"], 3);
        runner.tick(at(1000), false, |_| { sent += 1; Ok(()) });
        assert_eq!(sent, 3);
        let final_status = runner.status();
        assert_eq!(final_status["state"], "finished");
        assert_eq!(final_status["sent"], 3);
        assert_eq!(final_status["round"], 3);
        assert_eq!(final_status["rounds"], 3);
        assert_eq!(final_status["completedRounds"], 3);
        assert_eq!(runner.next_wake(), None);
    }
}
