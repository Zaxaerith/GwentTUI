// SPDX-License-Identifier: GPL-3.0-only
//! Pure-stdlib stdio `GWI v1` external engine client (`GwiClient`) and non-blocking
//! background AI worker (`AiMoveJob`) using `std::thread` + `mpsc` + `AtomicBool`.
//!
//! Security & fairness invariants (`Contract 2`, `docs/05 §3.2`, `docs/07 §2`):
//! - Both built-in `gwt-ai` and external `--engine-p2 <cmd>` engines ONLY receive
//!   strictly information-isolated `BotView` / `GWPos::Masked` projections.
//! - Every `bestmove` token is parsed via `PlayerAction::from_token` and verified
//!   against `view.legal_actions`.
//! - Never blocks the 30fps TUI thread; failures fall back cleanly to built-in AI.

use gwt_ai::{
    AiDifficulty, CoachReport, PuzzleSolution, SearchConfig, choose_action_cancellable,
    scan_decisions_coach_with_progress, verify_puzzle_solvable,
};
use gwt_core::{BotView, CardCatalog, GWPos, PlayerAction, PuzzleDef, ReplayRecord};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);
const MOVE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LINES_PER_STEP: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GwiClientError {
    InvalidCommand(String),
    SpawnFailed(String),
    IoError(String),
    Timeout(&'static str),
    ProtocolError(String),
    IllegalAction(String),
    Cancelled,
}

impl std::fmt::Display for GwiClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCommand(m) => write!(f, "invalid engine command: {m}"),
            Self::SpawnFailed(m) => write!(f, "spawn failed: {m}"),
            Self::IoError(m) => write!(f, "stdio error: {m}"),
            Self::Timeout(stage) => write!(f, "timed out waiting for {stage}"),
            Self::ProtocolError(m) => write!(f, "GWI protocol error: {m}"),
            Self::IllegalAction(m) => write!(f, "illegal action from engine: {m}"),
            Self::Cancelled => f.write_str("search cancelled"),
        }
    }
}

/// Split a shell-like `--engine-p2` command string into `(program, args)`.
pub fn parse_command_line(raw: &str) -> Result<(String, Vec<String>), GwiClientError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(GwiClientError::InvalidCommand(
            "empty --engine-p2 command".into(),
        ));
    }

    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = trimmed.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' && matches!(chars.peek(), Some('"') | Some('\\')) {
                    if let Some(escaped) = chars.next() {
                        cur.push(escaped);
                    }
                } else {
                    cur.push(ch);
                }
            }
            None => match ch {
                '\'' | '"' => {
                    quote = Some(ch);
                    in_token = true;
                }
                c if c.is_whitespace() => {
                    if in_token {
                        tokens.push(std::mem::take(&mut cur));
                        in_token = false;
                    }
                }
                c => {
                    cur.push(c);
                    in_token = true;
                }
            },
        }
    }

    if quote.is_some() {
        return Err(GwiClientError::InvalidCommand(
            "unterminated quote in --engine-p2 command".into(),
        ));
    }
    if in_token {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err(GwiClientError::InvalidCommand(
            "empty --engine-p2 command".into(),
        ));
    }

    let program = tokens.remove(0);
    Ok((program, tokens))
}

/// Child-process `GWI v1` stdio engine client.
pub struct GwiClient {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Option<String>>,
    pub engine_name: String,
}

impl GwiClient {
    pub fn spawn(command_line: &str) -> Result<Self, GwiClientError> {
        let (program, args) = parse_command_line(command_line)?;
        let mut child = Command::new(&program)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| GwiClientError::SpawnFailed(format!("{program}: {e}")))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| GwiClientError::IoError("child stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| GwiClientError::IoError("child stdout unavailable".into()))?;

        let (tx, rx) = mpsc::channel::<Option<String>>();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => {
                        let _ = tx.send(None);
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim_end_matches(['\r', '\n']).to_string();
                        if tx.send(Some(trimmed)).is_err() {
                            break;
                        }
                    }
                    Err(_) => {
                        let _ = tx.send(None);
                        break;
                    }
                }
            }
        });

        let mut client = Self {
            child,
            stdin,
            rx,
            engine_name: program,
        };
        client.handshake()?;
        Ok(client)
    }

    fn send_line(&mut self, line: &str) -> Result<(), GwiClientError> {
        writeln!(self.stdin, "{line}")
            .and_then(|_| self.stdin.flush())
            .map_err(|e| GwiClientError::IoError(e.to_string()))
    }

    fn wait_for_line<F>(
        &mut self,
        timeout: Duration,
        stage: &'static str,
        cancel: Option<&AtomicBool>,
        mut on_line: F,
    ) -> Result<(), GwiClientError>
    where
        F: FnMut(&str) -> Result<bool, GwiClientError>,
    {
        let deadline = Instant::now() + timeout;
        let poll_slice = Duration::from_millis(50);
        for _ in 0..MAX_LINES_PER_STEP {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                let _ = self.send_line("stop");
                return Err(GwiClientError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(GwiClientError::Timeout(stage));
            }
            match self.rx.recv_timeout(remaining.min(poll_slice)) {
                Ok(Some(line)) => {
                    if on_line(line.trim())? {
                        return Ok(());
                    }
                }
                Ok(None) => {
                    return Err(GwiClientError::IoError(format!(
                        "engine closed stdout during {stage}"
                    )));
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(GwiClientError::IoError(format!(
                        "reader thread disconnected during {stage}"
                    )));
                }
            }
        }
        Err(GwiClientError::ProtocolError(format!(
            "exceeded {MAX_LINES_PER_STEP} lines during {stage}"
        )))
    }

    fn handshake(&mut self) -> Result<(), GwiClientError> {
        self.send_line("gwi")?;
        let mut detected_name = None;
        self.wait_for_line(HANDSHAKE_TIMEOUT, "gwiok", None, |line| {
            if let Some(name) = line.strip_prefix("id name ") {
                let n = name.trim();
                if !n.is_empty() {
                    detected_name = Some(n.to_owned());
                }
            }
            Ok(line == "gwiok")
        })?;
        if let Some(name) = detected_name {
            self.engine_name = name;
        }
        self.send_line("isready")?;
        self.wait_for_line(HANDSHAKE_TIMEOUT, "readyok", None, |line| {
            Ok(line == "readyok")
        })?;
        Ok(())
    }

    pub fn new_game(&mut self) -> Result<(), GwiClientError> {
        self.send_line("gwinewgame")?;
        self.send_line("isready")?;
        self.wait_for_line(HANDSHAKE_TIMEOUT, "readyok", None, |line| {
            Ok(line == "readyok")
        })
    }

    pub fn choose_action(
        &mut self,
        view: &BotView,
        movetime_ms: u64,
        cancel: &AtomicBool,
    ) -> Result<PlayerAction, GwiClientError> {
        // Strictly send zero-leak GWPos::Masked
        let masked = GWPos::from_bot_view(view);
        self.send_line(&format!("position gwpos {masked}"))?;
        let go_line = if movetime_ms > 0 {
            format!("go movetime {movetime_ms}")
        } else {
            "go movetime 250".into()
        };
        self.send_line(&go_line)?;

        let mut best: Option<PlayerAction> = None;
        let timeout = MOVE_TIMEOUT.max(Duration::from_millis(movetime_ms.saturating_add(2500)));
        self.wait_for_line(timeout, "bestmove", Some(cancel), |line| {
            if let Some(rest) = line.strip_prefix("bestmove ") {
                let token = rest.split_whitespace().next().unwrap_or("");
                let action = PlayerAction::from_token(token, view.side)
                    .map_err(|e| GwiClientError::ProtocolError(e.to_string()))?;
                best = Some(action);
                return Ok(true);
            }
            Ok(false)
        })?;

        let action =
            best.ok_or_else(|| GwiClientError::ProtocolError("missing bestmove".into()))?;
        if !view.legal_actions.contains(&action) {
            return Err(GwiClientError::IllegalAction(format!("{action:?}")));
        }
        Ok(action)
    }

    pub fn shutdown(&mut self) {
        let _ = self.send_line("stop");
        let _ = self.send_line("quit");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for GwiClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Completed result from a non-blocking background AI / GWI move job.
#[derive(Debug, Clone)]
pub struct AiMoveOutcome {
    pub action: PlayerAction,
    pub source_label: String,
    pub warning: Option<String>,
}

/// Non-blocking background AI worker polled from the 30fps main loop.
pub struct AiMoveJob {
    rx: Receiver<AiMoveOutcome>,
    cancel: Arc<AtomicBool>,
    started: Instant,
}

impl AiMoveJob {
    /// Launch a background built-in `gwt-ai` search on `BotView`.
    pub fn spawn_builtin(
        view: BotView,
        catalog: CardCatalog,
        difficulty: AiDifficulty,
        seed: u64,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let mut cfg: SearchConfig = difficulty.default_search_config();
        cfg.seed = Some(seed);

        thread::spawn(move || {
            let picked = choose_action_cancellable(&view, &catalog, cfg, &cancel_worker)
                .map(|res| res.best_action)
                .or_else(|| view.legal_actions.first().copied());
            if let Some(action) = picked {
                let _ = tx.send(AiMoveOutcome {
                    action,
                    source_label: format!("AI ({})", difficulty.as_str()),
                    warning: None,
                });
            }
        });

        Self {
            rx,
            cancel,
            started: Instant::now(),
        }
    }

    /// Launch a background external `GWI v1` query with automatic built-in fallback.
    pub fn spawn_external(
        command_line: String,
        view: BotView,
        catalog: CardCatalog,
        fallback_difficulty: AiDifficulty,
        seed: u64,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);

        thread::spawn(move || {
            let mut fallback_cfg = fallback_difficulty.default_search_config();
            fallback_cfg.seed = Some(seed);
            let movetime_ms = fallback_cfg.time_budget_ms.max(250);

            let outcome = match GwiClient::spawn(&command_line) {
                Ok(mut client) => {
                    let _ = client.new_game();
                    let name = client.engine_name.clone();
                    match client.choose_action(&view, movetime_ms, &cancel_worker) {
                        Ok(action) => Some(AiMoveOutcome {
                            action,
                            source_label: format!("GWI ({name})"),
                            warning: None,
                        }),
                        Err(GwiClientError::Cancelled) => None,
                        Err(err) => {
                            choose_action_cancellable(&view, &catalog, fallback_cfg, &cancel_worker)
                                .map(|r| r.best_action)
                                .or_else(|| view.legal_actions.first().copied())
                                .map(|action| AiMoveOutcome {
                                    action,
                                    source_label: "AI (Fallback)".into(),
                                    warning: Some(format!("GWI fallback: {err}")),
                                })
                        }
                    }
                }
                Err(err) => {
                    choose_action_cancellable(&view, &catalog, fallback_cfg, &cancel_worker)
                        .map(|r| r.best_action)
                        .or_else(|| view.legal_actions.first().copied())
                        .map(|action| AiMoveOutcome {
                            action,
                            source_label: "AI (Fallback)".into(),
                            warning: Some(format!("GWI spawn failed: {err}")),
                        })
                }
            };

            if let Some(res) = outcome {
                let _ = tx.send(res);
            }
        });

        Self {
            rx,
            cancel,
            started: Instant::now(),
        }
    }

    pub fn try_poll(&self) -> Option<AiMoveOutcome> {
        match self.rx.try_recv() {
            Ok(outcome) => Some(outcome),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}

impl Drop for AiMoveJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Non-blocking background post-match Coach replay scanner (`gwt_ai::scan_decisions_coach_with_progress`).
pub struct CoachScanJob {
    rx: Receiver<Result<CoachReport, String>>,
    done: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
}

impl CoachScanJob {
    pub fn spawn(record: ReplayRecord, catalog: CardCatalog, seed: u64) -> Self {
        let total_steps = record.steps.len();
        let (tx, rx) = mpsc::channel();
        let done = Arc::new(AtomicUsize::new(0));
        let total = Arc::new(AtomicUsize::new(total_steps));
        let cancel = Arc::new(AtomicBool::new(false));

        let done_w = Arc::clone(&done);
        let total_w = Arc::clone(&total);
        let cancel_w = Arc::clone(&cancel);

        thread::spawn(move || {
            let cfg = SearchConfig {
                difficulty: AiDifficulty::Adept,
                time_budget_ms: 80,
                samples: 4,
                seed: Some(seed),
            };
            let res =
                scan_decisions_coach_with_progress(&record, &catalog, cfg, &cancel_w, |d, t| {
                    done_w.store(d, Ordering::Relaxed);
                    total_w.store(t, Ordering::Relaxed);
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(res);
        });

        Self {
            rx,
            done,
            total,
            cancel,
        }
    }

    pub fn progress(&self) -> (usize, usize) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    pub fn try_poll(&self) -> Option<Result<CoachReport, String>> {
        match self.rx.try_recv() {
            Ok(res) => Some(res),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for CoachScanJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Non-blocking background exact puzzle solver for Workshop custom puzzles (`gwt_ai::verify_puzzle_solvable`).
pub struct WorkshopVerifyJob {
    rx: Receiver<PuzzleSolution>,
    started: Instant,
}

impl WorkshopVerifyJob {
    pub fn spawn(puzzle: PuzzleDef, catalog: CardCatalog, max_nodes: u64) -> Self {
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let sol = verify_puzzle_solvable(&puzzle, &catalog, max_nodes);
            let _ = tx.send(sol);
        });
        Self {
            rx,
            started: Instant::now(),
        }
    }

    pub fn try_poll(&self) -> Option<PuzzleSolution> {
        match self.rx.try_recv() {
            Ok(sol) => Some(sol),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }
}
