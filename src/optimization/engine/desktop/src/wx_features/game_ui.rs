use crate::player::PlayerController;
use ruffle_core::external::Value as Flash;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const THEME_FILE: &str = "theme.txt";

#[derive(Default)]
struct Theme {
    session: Option<i64>,
    saved: Option<u8>,
    applied: u8,
    request: i32,
    status: Option<String>,
    message: String,
    next: Option<Instant>,
}

impl Theme {
    fn snapshot(&self) -> Value {
        json!({"themeId":self.saved.unwrap_or(self.applied),"appliedThemeId":self.applied,"requestId":self.request,
            "status":self.status.as_deref().unwrap_or("NotReady"),
            "message":self.message})
    }

    fn set_session(&mut self, session: Option<i64>, now: Instant) {
        if session == self.session { return; }
        self.session = session;
        self.applied = 0;
        self.status = None;
        self.message.clear();
        self.next = None;
        if session.is_some() && self.saved.is_some() {
            self.begin_request(now);
        }
    }

    fn begin_request(&mut self, now: Instant) {
        self.request = self.request.saturating_add(1);
        self.status = None;
        self.message.clear();
        self.next = self.session.map(|_| now);
    }

    fn due(&self, now: Instant) -> Option<(u8, i32)> {
        self.next.filter(|deadline| *deadline <= now)?;
        Some((self.saved?, self.request))
    }

    fn accept(&mut self, answer: Option<Flash>, now: Instant) {
        let mut status = "NotReady";
        let mut message = String::new();
        let result = match answer {
            Some(Flash::String(s)) => serde_json::from_str::<Value>(&s).ok(),
            _ => None,
        };
        if let Some(result) = &result {
            if result["requestId"].as_i64() == Some(i64::from(self.request))
                && result["themeId"].as_u64() == self.saved.map(u64::from)
            {
                status = result["status"].as_str().unwrap_or("Failed");
                message = result["message"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(240)
                    .collect();
            } else {
                status = "Failed";
                message = "游戏返回了其他主题请求的状态".into();
            }
        }
        match status {
            "Applied" => {
                self.applied = self.saved.unwrap_or_default();
                self.next = None;
            }
            "Loading" | "NotReady" | "WaitingBattleEnd" => {
                self.next = Some(now + Duration::from_millis(500))
            }
            _ => {
                status = "Failed";
                self.next = None;
            }
        }
        self.status = Some(status.to_owned());
        self.message = message;
    }

    fn observe(&mut self, actual: Option<Flash>) {
        let id = match actual {
            Some(Flash::Number(n)) if (0.0..=10.0).contains(&n) && n.fract() == 0.0 => Some(n as u8),
            _ => None,
        };
        self.applied = id.unwrap_or_default();
        let confirmed = id.is_some() && (self.saved.is_none() || id == self.saved);
        self.status = Some(if confirmed { "Applied" } else { "NotReady" }.into());
    }
}

pub struct GameUi {
    root: PathBuf,
    theme: Theme,
}

impl GameUi {
    pub fn new(root: PathBuf) -> Self {
        let saved = fs::read_to_string(root.join(THEME_FILE)).ok()
            .and_then(|value| value.trim().parse::<u8>().ok())
            .filter(|&id| id <= 10);
        Self { root, theme: Theme { saved, ..Default::default() } }
    }

    fn save_theme(&mut self, id: u8, now: Instant) -> Result<(), String> {
        fs::create_dir_all(&self.root).map_err(|error| format!("保存主题失败：{error}"))?;
        crate::aoqi_storage::atomic_write(&self.root.join(THEME_FILE), format!("{id}\n").as_bytes())
            .map_err(|error| format!("保存主题失败：{error}"))?;
        self.theme.saved = Some(id);
        self.theme.begin_request(now);
        Ok(())
    }

    pub fn sync(&mut self, player: &PlayerController) {
        let now = Instant::now();
        self.theme.set_session(player.session_id(), now);
        if let Some((id, request)) = self.theme.due(now) {
            let answer = player.get().and_then(|mut p| {
                p.try_call_internal_interface(
                    "onAolaThemeApply",
                    [Flash::from(u32::from(id)), Flash::from(request)],
                )
            });
            self.theme.accept(answer, now);
        }
    }
}

const PANEL_PRESETS: [(&str, &str, &str, &str); 2] = [
    (
        "theme-settings",
        "控制栏装扮",
        "activityres/activity240927/controlbarskinsetting/controlbarskinsetting_code",
        "mmo.activity240927.controlbarskinsetting.panel.CBSS_MainPl",
    ),
    (
        "summoner",
        "召唤师",
        "activityres/activity250516/newzhaohuanshi/newzhaohuanshi_code",
        "mmo.activity250516.newzhaohuanshi.panel.NZHS_MainPl",
    ),
];

fn panel_target(payload: &Value) -> Option<(&str, &str)> {
    if let Some(id) = payload["id"].as_str() {
        let &(_, _, url, cls) = PANEL_PRESETS.iter().find(|p| p.0 == id)?;
        return Some((url, cls));
    }
    let url = payload["url"].as_str()?.trim();
    let cls = payload["cls"].as_str()?.trim();
    crate::wx_services::valid_panel(url, cls).then_some((url, cls))
}

impl GameUi {
    pub fn command(
        &mut self,
        player: &PlayerController,
        name: &str,
        payload: &Value,
    ) -> Option<Result<Value, String>> {
        match name {
            "game.panels" => {
                let panels: Vec<_> = PANEL_PRESETS.iter().map(|&(id, name, url, cls)| {
                    json!({"id":id,"name":name,"url":url,"cls":cls})
                }).collect();
                Some(Ok(json!({"panels":panels})))
            }
            "game.panel.open" => {
                let Some((url, cls)) = panel_target(payload) else {
                    return Some(Err("InvalidArguments: 请填写游戏内资源路径和类名".into()));
                };
                let result = player.get().and_then(|mut p| {
                    p.try_call_internal_interface("onAolaNavigate", ["", url, cls, ""].map(|s| Flash::from(s.to_owned())))
                });
                let status = match result.as_ref() {
                    Some(Flash::String(value))
                        if matches!(value.as_str(), "requested" | "blocked" | "failed") =>
                    {
                        value.as_str()
                    }
                    _ => "unavailable",
                };
                Some(Ok(json!({"id":payload["id"],"status":status,"message":""})))
            }
            "theme.read" => {
                self.sync(player);
                if self.theme.next.is_none() && self.theme.status.as_deref() != Some("Failed") {
                    let actual = player
                        .get()
                        .and_then(|mut p| p.try_call_internal_interface("onAolaThemeRead", []));
                    self.theme.observe(actual);
                }
                Some(Ok(self.theme.snapshot()))
            }
            "theme.apply" => {
                let Some(id) = payload["themeId"].as_u64().filter(|id| *id <= 10) else {
                    return Some(Err("InvalidArguments: 主题编号应为 0 到 10".into()));
                };
                if let Err(error) = self.save_theme(id as u8, Instant::now()) {
                    return Some(Err(error));
                }
                self.sync(player);
                Some(Ok(self.theme.snapshot()))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wx_panel_target_accepts_game_resources_without_preset() {
        let url = "pet/petcard2/petcard2manufactory";
        let cls = "mmo.petcard2manufactory.Petcard2ManufactoryMain";
        assert_eq!(panel_target(&json!({"url":url,"cls":cls})), Some((url, cls)));
        assert_eq!(panel_target(&json!({"id":"summoner"})), Some((PANEL_PRESETS[1].2, PANEL_PRESETS[1].3)));
        for bad in ["", "https://example.org/file", "../bad", "//host", "foo/%2e%2e/bar", "x?key=y"] {
            assert!(panel_target(&json!({"url":bad,"cls":cls})).is_none());
        }
        assert!(panel_target(&json!({"url":url,"cls":"bad class"})).is_none());
    }


    #[test]
    fn aola_theme_confirms_only_the_current_request_after_battle() {
        let now = Instant::now();
        let mut s = Theme {
            saved: Some(10),
            request: 4,
            applied: 2,
            ..Default::default()
        };
        for phase in ["WaitingBattleEnd", "Loading", "Applied"] {
            s.accept(Some(Flash::String(
                json!({"status":phase,"themeId":10,"requestId":4}).to_string(),
            )), now);
            assert_eq!(s.applied, if phase == "Applied" { 10 } else { 2 });
            assert_eq!(s.next.is_some(), phase != "Applied");
        }
        s.request = 5;
        s.saved = Some(3);
        s.accept(Some(Flash::String(
            json!({"status":"Applied","themeId":10,"requestId":4}).to_string(),
        )), now);
        assert_eq!(s.status.as_deref(), Some("Failed"));
        assert_eq!(s.applied, 10);
    }

    #[test]
    fn aola_theme_persists_and_waits_for_the_control_bar_after_restart() {
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("aola-theme-{}-{nonce}", std::process::id()));
        let path = root.join(THEME_FILE);
        let now = Instant::now();
        let mut ui = GameUi::new(root.clone());
        ui.theme.observe(Some(Flash::from(4u32)));
        assert_eq!(ui.theme.snapshot()["themeId"], 4);
        assert!(!path.exists());
        ui.save_theme(10, now).unwrap();
        assert_eq!(ui.theme.due(now), None);

        let mut restarted = GameUi::new(root.clone());
        restarted.theme.observe(Some(Flash::from(0u32)));
        assert_eq!(restarted.theme.snapshot()["themeId"], 10);
        assert_eq!(restarted.theme.snapshot()["appliedThemeId"], 0);
        assert_eq!(restarted.theme.snapshot()["status"], "NotReady");
        restarted.theme.set_session(Some(7), now);
        assert_eq!(restarted.theme.due(now), Some((10, 1)));
        restarted.theme.accept(None, now);
        assert_eq!(restarted.theme.due(now + Duration::from_millis(499)), None);
        assert_eq!(restarted.theme.due(now + Duration::from_millis(500)), Some((10, 1)));

        restarted.theme.set_session(None, now);
        assert_eq!(restarted.theme.due(now), None);
        restarted.theme.set_session(Some(8), now);
        assert_eq!(restarted.theme.due(now), Some((10, 2)));
        restarted.save_theme(0, now).unwrap();
        let mut def = GameUi::new(root.clone());
        def.theme.set_session(Some(9), now);
        assert_eq!(def.theme.due(now), Some((0, 1)));

        // An invalid file leaves the native theme unmanaged. A blocked save
        // leaves the last successfully saved in-memory selection intact.
        fs::write(&path, "11\n").unwrap();
        assert_eq!(GameUi::new(root.clone()).theme.saved, None);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(restarted.save_theme(3, now).is_err());
        assert_eq!(restarted.theme.saved, Some(0));
        fs::remove_dir(&path).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
