//! Drenaje del canal de trabajo en segundo plano y avisos con temporizador.

use curlbrew_core::{DownloadProgress, OperationEvent, ProgressParser, UpgradeBatch};

use super::backend::BgEvent;
use super::{AppState, FRAME_KEY, NOTICE_SECONDS};

impl AppState {
    // --- ciclo de fotograma ------------------------------------------------------

    /// Entrada de `AppSpec::poll`: drena el trabajo en segundo plano y los avisos con temporizador.
    /// Devuelve `true` cuando algo visible cambió.
    pub fn tick(s: &mut Self, t: f64, tx: &mut rune::Tx) -> bool {
        // AppKit necesita un par de fotogramas antes de poder guardar el marco; se reintenta
        // hasta que lo acepta y luego no vuelve a costar nada.
        if !s.framed {
            s.framed = rune_mac::remember_frame(FRAME_KEY);
        }
        // La marca del estado vacío avanza con el reloj del fotograma: la cascada del nombre y el
        // giro de la bolita. Pide el siguiente fotograma mientras quede algo que animar; en
        // reposo no pide nada.
        s.clock = t;
        if s.title_fx.step(t) {
            tx.wake_after(std::time::Duration::ZERO);
        }
        s.drain(t, tx)
    }

    fn drain(&mut self, t: f64, tx: &mut rune::Tx) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed |= self.handle(event, tx);
        }
        if let Some(notice) = &self.notice {
            let _ = notice;
            if self.notice_ttl.is_none() {
                self.notice_ttl = Some(t + NOTICE_SECONDS);
            }
        }
        if let Some(ttl) = self.notice_ttl
            && t >= ttl
        {
            self.notice = None;
            self.notice_ttl = None;
            changed = true;
        }
        changed
    }

    fn handle(&mut self, event: BgEvent, tx: &mut rune::Tx) -> bool {
        match event {
            BgEvent::Inventory {
                generation,
                snapshots,
                packages,
                installers,
            } => {
                if generation != self.generation {
                    return false;
                }
                self.snapshots = snapshots;
                self.packages = packages;
                self.installers = installers;
                if self.installer_selection.is_none() {
                    self.installer_selection = self.installers.first().map(|s| s.id().to_owned());
                }
                if let Some(id) = self.selected_package_id.clone()
                    && !self.packages.iter().any(|p| p.id == id)
                {
                    self.select(None);
                }
                self.is_busy = false;
                self.is_checking_upgrades = true;
                true
            }
            BgEvent::Upgrades {
                generation,
                upgrades,
            } => {
                if generation != self.generation {
                    return false;
                }
                let was_pending = !self.upgrades_by_id.is_empty();
                self.upgrades_by_id = upgrades.into_iter().map(|u| (u.id.clone(), u)).collect();
                self.is_checking_upgrades = false;
                // Terminar con todo actualizado merece la cascada: se rearma la entrada para que
                // corra en los fotogramas siguientes, que `tick` vuelve a pedir.
                if was_pending && self.upgrades_by_id.is_empty() {
                    self.title_fx.restart();
                }
                true
            }
            BgEvent::Step {
                generation,
                index,
                total,
                summary,
            } => {
                if generation != self.generation {
                    return false;
                }
                self.active_step_text = (total > 1).then(|| format!("Paso {} de {total}", index + 1));
                self.active_progress = Some(DownloadProgress::new(summary));
                true
            }
            BgEvent::Command { generation, event } => {
                if generation != self.generation {
                    return false;
                }
                match event {
                    OperationEvent::Started => false,
                    OperationEvent::Stdout(text) => {
                        self.ingest_output(&text, false);
                        true
                    }
                    OperationEvent::Stderr(text) => {
                        self.ingest_output(&text, true);
                        true
                    }
                    OperationEvent::Finished(code) => {
                        self.append_log(&format!("terminó con código {code}"), code != 0);
                        true
                    }
                    OperationEvent::Failed(message) => {
                        self.append_log(&message, true);
                        true
                    }
                }
            }
            BgEvent::Executed { generation, steps } => {
                if generation != self.generation {
                    return false;
                }
                self.active_progress = None;
                self.active_step_text = None;
                self.is_busy = false;
                if !steps.is_empty() {
                    let report = UpgradeBatch::report(&steps);
                    self.show_notice(report.notice(), !report.failed_summaries.is_empty());
                    if report.failed_summaries.is_empty() {
                        if !report.succeeded_summaries.is_empty() {
                            self.append_log("actualizado sin incidencias", false);
                        }
                    } else if steps.len() > 1 {
                        self.append_log(
                            &format!(
                                "sin actualizar: {}",
                                report.failed_summaries.join(", ")
                            ),
                            true,
                        );
                    }
                    if let Some(hint) = report.cache_hint {
                        self.append_log(&hint, true);
                    }
                }
                self.start_reload();
                true
            }
            BgEvent::Details {
                generation,
                package_id,
                result,
            } => {
                if generation != self.detail_generation
                    || self.selected_package_id.as_deref() != Some(package_id.as_str())
                {
                    return false;
                }
                match result {
                    Ok(details) => self.details = Some(details),
                    Err(message) => self.detail_error = Some(message),
                }
                true
            }
            BgEvent::Search { generation, result } => {
                if generation != self.install_generation {
                    return false;
                }
                self.install_busy = false;
                match result {
                    Ok(results) => {
                        if results.is_empty() {
                            self.install_error = Some("Sin resultados".to_owned());
                        }
                        self.install_results = results;
                    }
                    Err(message) => {
                        self.install_results.clear();
                        self.install_error = Some(message);
                    }
                }
                true
            }
            BgEvent::AppUpdate {
                generation,
                announce,
                result,
            } => {
                if generation != self.update_generation {
                    return false;
                }
                self.is_checking_app_update = false;
                match result {
                    Ok(release) => {
                        self.offered_update = release.clone();
                        if announce {
                            if let Some(release) = release {
                                self.show_notice(
                                    format!("Nueva versión de la app: Curlbrew {}", release.version),
                                    false,
                                );
                            } else {
                                let version = self.app_version.clone();
                                self.show_notice(format!("Curlbrew {version} está al día"), false);
                            }
                        }
                    }
                    Err(message) => {
                        if announce {
                            self.fail(message);
                        }
                    }
                }
                true
            }
            BgEvent::AppUpdateInstalled { version, result } => {
                self.is_updating_app = false;
                match result {
                    Ok(()) => {
                        self.append_log(
                            &format!("Lista Curlbrew {version}. Se vuelve a abrir."),
                            false,
                        );
                        tx.quit();
                    }
                    Err(message) => self.fail(message),
                }
                true
            }
            BgEvent::Log { text, is_error } => {
                self.append_log(&text, is_error);
                true
            }
        }
    }

    /// Parte el texto de un comando en líneas de registro, reconociendo el progreso de descarga.
    fn ingest_output(&mut self, text: &str, is_stderr: bool) {
        for segment in ProgressParser::split_segments(text) {
            match ProgressParser::parse(&segment) {
                Some(parsed) => {
                    if parsed.fraction.is_some() || parsed.transferred_text.is_some() {
                        self.active_progress = Some(parsed.clone());
                    } else if let Some(current) = &mut self.active_progress
                        && !current.is_finished
                    {
                        current.label.clone_from(&parsed.label);
                    } else {
                        self.active_progress = Some(parsed.clone());
                    }
                    if parsed.cli_bar_line.is_empty() {
                        self.append_log_line(segment, false);
                    } else {
                        self.upsert_progress_log(parsed.cli_bar_line, parsed.is_finished);
                    }
                }
                None => {
                    let is_error = is_stderr && !ProgressParser::is_non_error_stderr(&segment);
                    self.append_log_line(segment, is_error);
                }
            }
        }
    }
}
