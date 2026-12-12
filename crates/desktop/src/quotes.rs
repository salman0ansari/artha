//! One explicitly requested, memory-only Upstox snapshot. No chart, SQLite,
//! ledger, preset or report data crosses this boundary, even as a default.
use super::{Action, Desk, Pane, Presets};
use artha_sources::{Error, LtpRequest, LtpSnapshot, Upstox};
use chrono::{DateTime, FixedOffset, Utc};
use futures_channel::oneshot;
use gpui::{Context, KeyDownEvent};
use std::time::{Duration, Instant, SystemTime};

// Keep the whole request visible before submission, even at minimum width.
pub const MAX_KEYS: usize = 10;
const KEY_LEN: usize = 19; // NSE_EQ| plus a 12-character ISIN
const BAD_KEYS: &str =
    "Use up to 10 distinct NSE_EQ|ISIN or BSE_EQ|ISIN keys, separated by commas.";

#[derive(Default)]
pub enum Status {
    #[default]
    Idle,
    Pending,
    Received {
        snapshot: LtpSnapshot,
        receipt: String,
    },
    Failed(String),
}

#[derive(Default)]
pub struct QuoteView {
    pub keys: String,
    pub replace: bool,
    pub status: Status,
}

impl QuoteView {
    fn edit(&mut self, text: Option<&str>) {
        // A changed target must never inherit a result (even a late one).
        self.status = Status::Idle;
        if std::mem::take(&mut self.replace) {
            self.keys.clear();
        }
        let Some(text) = text else {
            self.keys.pop();
            return;
        };
        if text.len() <= MAX_KEYS * (KEY_LEN + 2)
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_,| ".contains(&b))
        {
            self.keys.push_str(&text.to_ascii_uppercase());
            let keys: Vec<_> = self.keys.split(',').map(str::trim).collect();
            if keys.len() <= MAX_KEYS && keys.iter().all(|k| k.len() <= KEY_LEN && !k.contains(' '))
            {
                self.keys = keys.join(",");
                return;
            }
        }
        // Never truncate a bad paste to a valid but unintended request.
        self.keys.clear();
        self.status = Status::Failed(BAD_KEYS.into());
    }

    // Clipboard contents are untrusted. Only render complete, validated keys;
    // never leave a pasted credential, ticker or partial batch on screen.
    fn paste(&mut self, text: &str) {
        let text = text.trim();
        self.edit(Some(text));
        if text.is_empty() || self.request().is_err() {
            self.keys.clear();
            self.status = Status::Failed(BAD_KEYS.into());
        }
    }

    fn request(&self) -> artha_sources::Result<LtpRequest> {
        let keys: Vec<_> = self.keys.split(',').map(str::to_owned).collect();
        if keys.len() > MAX_KEYS {
            return Err(Error::LtpRequest);
        }
        LtpRequest::new(&keys)
    }
}

type Reply = Result<(LtpSnapshot, SystemTime), String>;

/// Survives tab changes. There is no queue: one outstanding worker and only a
/// still-Pending view may accept its reply. Reopening or editing drops interest.
#[derive(Default)]
pub struct QuoteGate {
    busy: bool,
    started: Option<Instant>,
}

impl QuoteGate {
    pub fn busy(&self) -> bool {
        self.busy
    }

    fn begin(&mut self, demo: bool, view: &mut QuoteView, now: Instant) -> Option<LtpRequest> {
        if demo || self.busy {
            return None;
        }
        let Ok(request) = view.request() else {
            view.status = Status::Failed(BAD_KEYS.into());
            return None;
        };
        // Also pace missing-credential attempts, before launching a worker.
        if self
            .started
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(2))
        {
            view.status =
                Status::Failed("Wait two seconds between requests, then fetch again.".into());
            return None;
        }
        self.started = Some(now);
        self.busy = true;
        view.replace = false;
        view.status = Status::Pending;
        Some(request)
    }

    fn finish(&mut self, view: Option<&mut QuoteView>, reply: Reply) {
        self.busy = false;
        let Some(view) = view.filter(|view| matches!(view.status, Status::Pending)) else {
            return;
        };
        view.status = match reply {
            Ok((snapshot, received)) => {
                let ist = FixedOffset::east_opt(19_800).expect("IST is UTC+05:30");
                let receipt = DateTime::<Utc>::from(received)
                    .with_timezone(&ist)
                    .format("%Y-%m-%d %H:%M:%S IST")
                    .to_string();
                Status::Received { snapshot, receipt }
            }
            Err(message) => Status::Failed(message),
        };
    }
}

fn problem(error: Error) -> String {
    match error {
        Error::Token => {
            "Set ARTHA_UPSTOX_ACCESS_TOKEN privately before launching Artha. Never paste it here."
                .into()
        }
        Error::Status(401 | 403) => {
            "Upstox denied access. Check token expiry and your account permissions.".into()
        }
        Error::Status(429) => {
            "Upstox rate limit reached. Wait before requesting another snapshot.".into()
        }
        Error::Transport => "Upstox request failed or timed out. Check your connection.".into(),
        Error::Throttled => "Wait before requesting another Upstox snapshot.".into(),
        Error::Status(code) => format!("Upstox returned HTTP {code}. No snapshot was accepted."),
        _ => "Upstox returned an invalid or oversized snapshot. No prices were accepted.".into(),
    }
}

impl Desk {
    pub fn open_quotes(&mut self) {
        if self.view.demo || matches!(self.pane, Some(Pane::Quotes(_))) {
            return;
        }
        self.searching = false;
        self.presets = Presets::default();
        self.explorer.enter(None, false, "", "");
        self.cursor = None;
        self.error = None;
        self.pane = Some(Pane::Quotes(QuoteView::default()));
    }

    pub fn fetch_quotes(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Quotes(view)) = &mut self.pane else {
            return;
        };
        let Some(request) = self.quote_gate.begin(self.view.demo, view, Instant::now()) else {
            return;
        };
        let (tx, rx) = oneshot::channel();
        // This is a blocking HTTPS client. Do not fetch credentials, create
        // the client or wait on the GPUI thread or the SQLite worker.
        let _ = std::thread::Builder::new()
            .name("artha-quotes".into())
            .spawn(move || {
                let reply = Upstox::from_env()
                    .and_then(|client| client.ltp(&request))
                    .map(|snapshot| (snapshot, SystemTime::now()))
                    .map_err(problem);
                let _ = tx.send(reply);
            });
        cx.spawn(async move |this, cx| {
            // Sender drop also covers a failed thread spawn.
            let reply = rx
                .await
                .unwrap_or_else(|_| Err("Quote worker unavailable. Try again.".into()));
            let _ = this.update(cx, |this, cx| {
                let view = match &mut this.pane {
                    Some(Pane::Quotes(view)) if !this.view.demo => Some(view),
                    _ => None,
                };
                this.quote_gate.finish(view, reply);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn quote_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(Pane::Quotes(view)) = &mut self.pane else {
            return;
        };
        let key = &event.keystroke;
        let cmd = key.modifiers.control || key.modifiers.platform;
        match (cmd, key.key.as_str()) {
            (false, "enter") if !event.is_held => self.action(Action::Refresh, cx),
            (true, "a") => view.replace = true,
            (true, "v") if !event.is_held => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    view.paste(&text);
                }
            }
            (false, "backspace" | "delete") => view.edit(None),
            (false, k) => {
                let ch = key.key_char.as_deref().unwrap_or(k);
                if ch.chars().count() == 1 {
                    view.edit(Some(ch));
                }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artha_sources::parse_upstox_ltp;

    const KEYS: &str = "NSE_EQ|INZ000000001, BSE_EQ|INZ000000002, NSE_EQ|INZ000000003";
    const BODY: &[u8] = include_bytes!("../../sources/tests/fixtures/synthetic-ltp.json");

    #[test]
    fn only_explicit_valid_equity_keys_can_start_a_request() {
        let mut gate = QuoteGate::default();
        let mut view = QuoteView::default();
        let now = Instant::now();
        for invalid in [
            "",
            "NSE:ALPHA",
            "NSE_EQ|INZ000000001,",
            "NSE_EQ|INZ000000001,NSE_EQ|INZ000000001",
        ] {
            view.replace = true;
            view.edit(Some(invalid));
            assert!(gate.begin(false, &mut view, now).is_none());
            assert!(!gate.busy());
        }
        view.replace = true;
        view.paste(KEYS);
        assert!(gate.begin(true, &mut view, now).is_none());
        assert!(!gate.busy());
        let request = gate.begin(false, &mut view, now).unwrap();
        let sample = parse_upstox_ltp(BODY, &request).unwrap();
        assert_eq!(sample.rows[0].last_price_paise, 10_125);
        assert_eq!(sample.rows[0].previous_close_paise, 10_000);
        assert_eq!(sample.missing_keys, ["NSE_EQ|INZ000000003"]);
        gate.finish(Some(&mut view), Ok((sample, SystemTime::UNIX_EPOCH)));
        let Status::Received { receipt, .. } = &view.status else {
            panic!()
        };
        assert_eq!(receipt, "1970-01-01 05:30:00 IST");
        view.edit(None);
        assert!(matches!(view.status, Status::Idle));
    }

    #[test]
    fn invalid_paste_never_submits_the_previous_list_or_a_partial_request() {
        let mut view = QuoteView::default();
        for bad in [
            "Bearer example.token",
            "notAKey",
            "   ",
            "NSE_EQ|INZ000000001\nNSE_EQ|INZ000000002",
            &"X".repeat(500),
            &"NSE_EQ|INZ000000001,".repeat(MAX_KEYS),
        ] {
            view.edit(Some(KEYS));
            view.replace = true;
            view.paste(bad);
            assert!(view.keys.is_empty());
            assert!(view.request().is_err());
            assert!(matches!(view.status, Status::Failed(_)));
        }
    }

    #[test]
    fn edits_and_tab_changes_drop_late_results_and_never_queue_refreshes() {
        let mut gate = QuoteGate::default();
        let mut view = QuoteView::default();
        let now = Instant::now();
        view.edit(Some(KEYS));
        let request = gate.begin(false, &mut view, now).unwrap();
        let sample = parse_upstox_ltp(BODY, &request).unwrap();
        view.edit(None);
        assert!(
            gate.begin(false, &mut view, now + Duration::from_secs(10))
                .is_none()
        );
        gate.finish(Some(&mut view), Ok((sample.clone(), SystemTime::now())));
        assert!(matches!(view.status, Status::Idle));
        view = QuoteView::default();
        view.edit(Some(KEYS));
        assert!(
            gate.begin(false, &mut view, now + Duration::from_secs(1))
                .is_none()
        );
        assert!(
            gate.begin(false, &mut view, now + Duration::from_secs(2))
                .is_some()
        );
        let mut reopened = QuoteView::default();
        reopened.edit(Some(KEYS));
        gate.finish(Some(&mut reopened), Ok((sample, SystemTime::now())));
        assert!(matches!(reopened.status, Status::Idle));
        assert!(
            gate.begin(false, &mut reopened, now + Duration::from_secs(4))
                .is_some()
        );
        gate.finish(Some(&mut reopened), Err(problem(Error::Status(401))));
        assert!(matches!(reopened.status, Status::Failed(_)));
        assert!(!gate.busy());
    }
}
