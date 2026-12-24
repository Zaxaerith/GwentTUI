// SPDX-License-Identifier: GPL-3.0-only

//! Threaded `GWI v1` (Gwent Interface v1) stdio text protocol (`gwi.rs`).
//!
//! Strictly enforces `GWPos::parse_masked_strict` on `position gwpos v1:...` so any
//! unmasked `GWPos::Full` or leaking payload is rejected immediately.

use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use gwt_core::{BotView, CardCatalog, GWPos, Side};

use crate::eval::evaluate_position;
use crate::mcts::{AiDifficulty, SearchConfig, SearchResult, choose_action_cancellable};
use crate::{ENGINE_AUTHOR, ENGINE_NAME, embedded_catalog};

const DIFFICULTY_OPTION_LINE: &str =
    "option name Difficulty type combo default Adept var Novice var Adept var Veteran var Master";

#[derive(Debug)]
struct ActiveSearch {
    cancel: Arc<AtomicBool>,
    actor: Side,
    infinite: bool,
    handle: JoinHandle<Option<SearchResult>>,
}

#[derive(Debug, Clone, Copy)]
struct GoParams {
    movetime_ms: Option<u64>,
    samples: Option<u32>,
    seed: Option<u64>,
    infinite: bool,
}

/// Stateful `GWI v1` session handling handshake, strict masked positions, `legal`, `eval`,
/// threaded `go [infinite]` search, and real-time `stop` interruption.
#[derive(Debug)]
pub struct GwiSession {
    catalog: CardCatalog,
    config: SearchConfig,
    current_view: Option<BotView>,
    active_search: Option<ActiveSearch>,
}

impl Default for GwiSession {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GwiSession {
    fn drop(&mut self) {
        if let Some(active) = self.active_search.take() {
            active.cancel.store(true, Ordering::Relaxed);
            let _ = active.handle.join();
        }
    }
}

impl GwiSession {
    /// Creates a new `GWI v1` session backed by the embedded canonical 185-card catalog.
    #[must_use]
    pub fn new() -> Self {
        Self::with_catalog(embedded_catalog())
    }

    /// Creates a new `GWI v1` session using a caller-supplied `CardCatalog`.
    #[must_use]
    pub fn with_catalog(catalog: CardCatalog) -> Self {
        Self {
            catalog,
            config: SearchConfig::default(),
            current_view: None,
            active_search: None,
        }
    }

    /// Returns the current search configuration of this session.
    #[must_use]
    pub const fn config(&self) -> SearchConfig {
        self.config
    }

    /// Returns the currently loaded zero-leak `BotView`, if any.
    #[must_use]
    pub const fn current_view(&self) -> Option<&BotView> {
        self.current_view.as_ref()
    }

    /// Processes a single `GWI v1` command line and writes response lines to `writer`.
    ///
    /// Returns `Ok(true)` to continue reading commands, or `Ok(false)` when `quit` is received.
    ///
    /// # Errors
    ///
    /// Returns any I/O error raised while writing or flushing `writer`.
    pub fn handle_line(&mut self, line: &str, writer: &mut impl Write) -> io::Result<bool> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(true);
        }

        let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((head, tail)) => (head, tail.trim()),
            None => (trimmed, ""),
        };

        match cmd {
            "gwi" => {
                writeln!(writer, "id name {ENGINE_NAME}")?;
                writeln!(writer, "id author {ENGINE_AUTHOR}")?;
                writeln!(writer, "{DIFFICULTY_OPTION_LINE}")?;
                writeln!(
                    writer,
                    "option name Samples type spin default 8 min 1 max 256"
                )?;
                writeln!(writer, "option name Seed type string default none")?;
                writeln!(writer, "gwiok")?;
            }
            "isready" => {
                writeln!(writer, "readyok")?;
            }
            "gwinewgame" => {
                self.cancel_and_discard_search();
                self.current_view = None;
                let seed = self.config.seed;
                self.config = self.config.difficulty.default_search_config();
                self.config.seed = seed;
            }
            "setoption" => {
                self.handle_setoption(rest, writer)?;
            }
            "position" => {
                self.cancel_and_discard_search();
                self.handle_position(rest, writer)?;
            }
            "legal" => {
                self.handle_legal(writer)?;
            }
            "eval" => {
                self.handle_eval(writer)?;
            }
            "go" => {
                self.stop_and_emit_search(writer)?;
                self.handle_go(rest, writer)?;
            }
            "stop" => {
                self.stop_and_emit_search(writer)?;
            }
            "quit" => {
                self.stop_and_emit_search(writer)?;
                writer.flush()?;
                return Ok(false);
            }
            _ => {
                writeln!(writer, "info string unknown command: {cmd}")?;
            }
        }

        writer.flush()?;
        Ok(true)
    }

    fn handle_setoption(&mut self, rest: &str, writer: &mut impl Write) -> io::Result<()> {
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        let name_pos = tokens.iter().position(|t| t.eq_ignore_ascii_case("name"));
        let value_pos = tokens.iter().position(|t| t.eq_ignore_ascii_case("value"));

        let (Some(n_idx), Some(v_idx)) = (name_pos, value_pos) else {
            writeln!(writer, "info string invalid setoption syntax")?;
            return Ok(());
        };

        if n_idx != 0 || v_idx <= n_idx + 1 || v_idx + 1 >= tokens.len() {
            writeln!(writer, "info string invalid setoption syntax")?;
            return Ok(());
        }

        let name = tokens[n_idx + 1..v_idx].join(" ");
        let value = tokens[v_idx + 1..].join(" ");

        match name.to_ascii_lowercase().as_str() {
            "difficulty" => {
                if let Some(diff) = AiDifficulty::parse(&value) {
                    let seed = self.config.seed;
                    self.config = diff.default_search_config();
                    self.config.seed = seed;
                } else {
                    writeln!(writer, "info string invalid Difficulty value: {value}")?;
                }
            }
            "samples" => {
                let parsed = value
                    .parse::<u32>()
                    .ok()
                    .filter(|&n| (1..=256).contains(&n));
                if let Some(samples) = parsed {
                    self.config.samples = samples;
                } else {
                    writeln!(writer, "info string invalid Samples value: {value}")?;
                }
            }
            "seed" => {
                if value.eq_ignore_ascii_case("none") {
                    self.config.seed = None;
                } else if let Ok(seed) = value.parse::<u64>() {
                    self.config.seed = Some(seed);
                } else {
                    writeln!(writer, "info string invalid Seed value: {value}")?;
                }
            }
            _ => {
                writeln!(writer, "info string unknown option: {name}")?;
            }
        }

        Ok(())
    }

    fn handle_position(&mut self, rest: &str, writer: &mut impl Write) -> io::Result<()> {
        let payload = if let Some(after_gwpos) = rest.strip_prefix("gwpos") {
            after_gwpos.trim()
        } else {
            rest.trim()
        };

        if payload.is_empty() {
            self.current_view = None;
            writeln!(writer, "info string missing gwpos payload")?;
            return Ok(());
        }

        match GWPos::parse_masked_strict(payload) {
            Ok(view) => {
                self.current_view = Some(view);
            }
            Err(err) => {
                self.current_view = None;
                writeln!(writer, "info string rejected position: {err}")?;
            }
        }

        Ok(())
    }

    fn handle_legal(&self, writer: &mut impl Write) -> io::Result<()> {
        let Some(view) = &self.current_view else {
            writeln!(writer, "info string no position loaded")?;
            writeln!(writer, "legal none")?;
            return Ok(());
        };
        if view.legal_actions.is_empty() {
            writeln!(writer, "legal none")?;
            return Ok(());
        }
        let tokens: Vec<String> = view
            .legal_actions
            .iter()
            .map(|a| a.to_token(view.side))
            .collect();
        writeln!(writer, "legal {}", tokens.join(" "))?;
        Ok(())
    }

    fn handle_eval(&self, writer: &mut impl Write) -> io::Result<()> {
        let Some(view) = &self.current_view else {
            writeln!(writer, "info string no position loaded")?;
            return Ok(());
        };
        let eval = evaluate_position(view, &self.catalog);
        writeln!(
            writer,
            "eval wp {:.4} score_diff {} ca {} macro {:.2}",
            eval.win_prob, eval.score_diff, eval.card_advantage, eval.macro_value
        )?;
        Ok(())
    }

    fn handle_go(&mut self, rest: &str, writer: &mut impl Write) -> io::Result<()> {
        let Some(view) = self.current_view.clone() else {
            writeln!(writer, "info string no position loaded")?;
            writeln!(writer, "bestmove none")?;
            return Ok(());
        };
        if view.legal_actions.is_empty() || view.side != view.active_side {
            writeln!(writer, "bestmove none")?;
            return Ok(());
        }

        let params = parse_go_params(rest);
        let search_cfg = self.effective_search_config(params);
        let actor = view.side;

        if params.infinite {
            let cancel = Arc::new(AtomicBool::new(false));
            let cancel_worker = Arc::clone(&cancel);
            let catalog = self.catalog.clone();
            let handle = thread::spawn(move || {
                run_infinite_search(&view, &catalog, search_cfg, &cancel_worker)
            });
            self.active_search = Some(ActiveSearch {
                cancel,
                actor,
                infinite: true,
                handle,
            });
        } else {
            let cancel = AtomicBool::new(false);
            let result = choose_action_cancellable(&view, &self.catalog, search_cfg, &cancel);
            emit_search_result(writer, actor, result.as_ref())?;
        }

        Ok(())
    }

    fn effective_search_config(&self, params: GoParams) -> SearchConfig {
        SearchConfig {
            difficulty: self.config.difficulty,
            time_budget_ms: params.movetime_ms.unwrap_or(self.config.time_budget_ms),
            samples: params.samples.unwrap_or(self.config.samples).clamp(1, 256),
            seed: params.seed.or(self.config.seed),
        }
    }

    fn stop_and_emit_search(&mut self, writer: &mut impl Write) -> io::Result<()> {
        let Some(active) = self.active_search.take() else {
            return Ok(());
        };
        active.cancel.store(true, Ordering::Relaxed);
        let result = active.handle.join().ok().flatten();
        emit_search_result(writer, active.actor, result.as_ref())
    }

    fn cancel_and_discard_search(&mut self) {
        if let Some(active) = self.active_search.take() {
            active.cancel.store(true, Ordering::Relaxed);
            let _ = active.handle.join();
        }
    }

    fn finish_eof(&mut self, writer: &mut impl Write) -> io::Result<()> {
        if let Some(active) = self.active_search.take() {
            if active.infinite {
                active.cancel.store(true, Ordering::Relaxed);
            }
            let result = active.handle.join().ok().flatten();
            emit_search_result(writer, active.actor, result.as_ref())?;
            writer.flush()?;
        }
        Ok(())
    }
}

/// Runs the `GWI v1` line-oriented loop until EOF or `quit` (`docs/05 §3.2`).
///
/// # Errors
///
/// Returns any I/O error raised while reading `reader` or writing `writer`.
pub fn run_gwi_stdio(reader: &mut impl BufRead, writer: &mut impl Write) -> io::Result<()> {
    let mut session = GwiSession::new();
    let mut line = String::new();

    loop {
        line.clear();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            session.finish_eof(writer)?;
            break;
        }
        if !session.handle_line(&line, writer)? {
            break;
        }
    }

    Ok(())
}

/// Threaded interactive `GWI v1` stdio loop used by `bin/gwt_engine.rs` so `stop` interrupts
/// BOTH `go infinite` AND long finite `go movetime <ms>` searches in real time.
///
/// # Errors
///
/// Returns any I/O error raised while reading stdin or writing stdout.
pub fn run_gwi_threaded_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = Arc::new(Mutex::new(io::stdout()));
    let mut reader = stdin.lock();
    let catalog = embedded_catalog();

    let mut config = SearchConfig::default();
    let mut current_view: Option<BotView> = None;
    let mut active: Option<(Arc<AtomicBool>, bool, JoinHandle<()>)> = None;
    let mut line = String::new();

    let stop_active = |slot: &mut Option<(Arc<AtomicBool>, bool, JoinHandle<()>)>,
                       force_cancel: bool| {
        if let Some((cancel, is_infinite, handle)) = slot.take() {
            if force_cancel || is_infinite {
                cancel.store(true, Ordering::Relaxed);
            }
            let _ = handle.join();
        }
    };

    loop {
        line.clear();
        let bytes_read = reader.read_line(&mut line)?;
        if bytes_read == 0 {
            stop_active(&mut active, false);
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let (cmd, rest) = match trimmed.split_once(char::is_whitespace) {
            Some((head, tail)) => (head, tail.trim()),
            None => (trimmed, ""),
        };

        match cmd {
            "stop" => {
                stop_active(&mut active, true);
            }
            "quit" => {
                stop_active(&mut active, true);
                break;
            }
            "go" => {
                stop_active(&mut active, true);
                let Some(view) = current_view.clone() else {
                    if let Ok(mut out) = stdout.lock() {
                        let _ = writeln!(out, "info string no position loaded");
                        let _ = writeln!(out, "bestmove none");
                        let _ = out.flush();
                    }
                    continue;
                };
                if view.legal_actions.is_empty() || view.side != view.active_side {
                    if let Ok(mut out) = stdout.lock() {
                        let _ = writeln!(out, "bestmove none");
                        let _ = out.flush();
                    }
                    continue;
                }

                let params = parse_go_params(rest);
                let search_cfg = SearchConfig {
                    difficulty: config.difficulty,
                    time_budget_ms: params.movetime_ms.unwrap_or(config.time_budget_ms),
                    samples: params.samples.unwrap_or(config.samples).clamp(1, 256),
                    seed: params.seed.or(config.seed),
                };
                let cancel = Arc::new(AtomicBool::new(false));
                let cancel_worker = Arc::clone(&cancel);
                let out_worker = Arc::clone(&stdout);
                let cat_worker = catalog.clone();
                let actor = view.side;
                let infinite = params.infinite;

                let handle = thread::spawn(move || {
                    let result = if infinite {
                        run_infinite_search(&view, &cat_worker, search_cfg, &cancel_worker)
                    } else {
                        choose_action_cancellable(&view, &cat_worker, search_cfg, &cancel_worker)
                    };
                    if let Ok(mut out) = out_worker.lock() {
                        let _ = emit_search_result(&mut *out, actor, result.as_ref());
                        let _ = out.flush();
                    }
                });

                active = Some((cancel, infinite, handle));
            }
            _ => {
                // Synchronize state-mutating commands with any running worker cleanly.
                if matches!(cmd, "position" | "gwinewgame") {
                    stop_active(&mut active, true);
                }
                let mut session = GwiSession {
                    catalog: catalog.clone(),
                    config,
                    current_view: current_view.take(),
                    active_search: None,
                };
                if let Ok(mut out) = stdout.lock() {
                    let _ = session.handle_line(trimmed, &mut *out);
                    let _ = out.flush();
                }
                config = session.config;
                current_view = session.current_view.take();
            }
        }
    }

    Ok(())
}

fn run_infinite_search(
    view: &BotView,
    catalog: &CardCatalog,
    base_cfg: SearchConfig,
    cancel: &AtomicBool,
) -> Option<SearchResult> {
    let mut batch: u64 = 0;
    let mut latest: Option<SearchResult> = None;

    loop {
        let batch_cfg = SearchConfig {
            difficulty: base_cfg.difficulty,
            time_budget_ms: 80,
            samples: base_cfg.samples.clamp(1, 32),
            seed: Some(
                base_cfg
                    .seed
                    .unwrap_or(0xCAFE_BABE)
                    .wrapping_add(batch.wrapping_mul(7919)),
            ),
        };
        if let Some(res) = choose_action_cancellable(view, catalog, batch_cfg, cancel) {
            latest = Some(res);
        }
        batch += 1;
        if cancel.load(Ordering::Relaxed) || batch >= 1024 {
            break;
        }
    }

    latest
}

fn parse_go_params(rest: &str) -> GoParams {
    let mut params = GoParams {
        movetime_ms: None,
        samples: None,
        seed: None,
        infinite: false,
    };
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let mut i = 0usize;
    while i < tokens.len() {
        match tokens[i].to_ascii_lowercase().as_str() {
            "movetime" if i + 1 < tokens.len() => {
                if let Ok(ms) = tokens[i + 1].parse::<u64>() {
                    params.movetime_ms = Some(ms);
                }
                i += 2;
            }
            "samples" if i + 1 < tokens.len() => {
                if let Ok(k) = tokens[i + 1].parse::<u32>()
                    && k > 0
                {
                    params.samples = Some(k);
                }
                i += 2;
            }
            "seed" if i + 1 < tokens.len() => {
                if let Ok(seed) = tokens[i + 1].parse::<u64>() {
                    params.seed = Some(seed);
                }
                i += 2;
            }
            "infinite" => {
                params.infinite = true;
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    params
}

fn emit_search_result(
    writer: &mut impl Write,
    actor: Side,
    result: Option<&SearchResult>,
) -> io::Result<()> {
    let Some(res) = result else {
        writeln!(writer, "bestmove none")?;
        return Ok(());
    };
    let pv_tokens: Vec<String> = res.pv.iter().map(|a| a.to_token(actor)).collect();
    let pv_str = if pv_tokens.is_empty() {
        res.best_action.to_token(actor)
    } else {
        pv_tokens.join(" ")
    };
    writeln!(
        writer,
        "info samples {} nodes {} time {} wp {:.4} ca {:.2} pv {}",
        res.samples_evaluated, res.nodes, res.elapsed_ms, res.win_prob, res.expected_ca, pv_str
    )?;
    writeln!(writer, "bestmove {}", res.best_action.to_token(actor))?;
    Ok(())
}
