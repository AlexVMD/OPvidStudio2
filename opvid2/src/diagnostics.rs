pub mod checks;
mod log;
#[cfg(test)]
mod tests;
#[cfg(feature = "desktop")]
use crate::{App, Message, Page, i18n::tr, io_job};
#[cfg(feature = "desktop")]
use iced::{Size, Task, window};
pub use log::{Area, Entry, Journal, LIMIT, Outcome};
#[cfg(feature = "desktop")]
use std::{
    io::{self, Write},
    path::Path,
};

#[cfg(feature = "desktop")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    All,
    Problems,
    Checks,
}
#[cfg(feature = "desktop")]
#[derive(Debug, Clone)]
pub enum Event {
    Tab(Tab),
    More,
    Check,
    Checked(Result<Vec<checks::Check>, &'static str>),
    Ask,
    Clear,
    Dismiss,
    Console(bool),
    Copy,
    Save,
    Saved(Option<bool>),
}
#[cfg(feature = "desktop")]
#[derive(Default)]
pub struct State {
    pub tab: Tab,
    pub extra: usize,
    pub confirm: bool,
    pub running: bool,
    pub saving: bool,
    pub checks: Vec<checks::Check>,
    pub notice: Option<&'static str>,
    pub console: Option<window::Id>,
}

#[cfg(feature = "desktop")]
fn save(path: &Path, report: &str) -> io::Result<()> {
    let mut path = path.to_owned();
    if path.extension().is_none() {
        path.set_extension("txt");
    }
    if !path
        .extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("txt"))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(report.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(path)?;
    Ok(())
}

#[cfg(feature = "desktop")]
impl App {
    fn diagnostic_report(&self) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "OPvid {} · {} / {}\n\n{}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            tr("Проверка компонентов")
        );
        for c in &self.diagnostics.checks {
            let _ = writeln!(out, "{} — {}", tr(c.name), tr(c.detail));
        }
        // Only installed build numbers. Never copy upstream descriptions or tags.
        for row in &self.updates.rows {
            let value = row.installed.strip_prefix('b').unwrap_or(&row.installed);
            if !value.is_empty()
                && value.len() <= 32
                && value
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            {
                let _ = writeln!(out, "{} · {}", tr(row.name), row.installed);
            }
        }
        let _ = writeln!(out, "\n{}", tr("Журнал · местное время · сначала новые"));
        for entry in &self.session.engine.log.rows {
            let _ = writeln!(
                out,
                "{}   {}   {}",
                entry.time(),
                entry.title(),
                tr(entry.detail())
            );
        }
        out
    }
    pub fn console(&mut self, show: bool, remember: bool) -> Task<Message> {
        if remember
            && let Some(db) = &self.session.engine.profile
            && db.console_pref(show).is_err()
        {
            self.diagnostics.notice = Some("Не удалось сохранить настройку консоли.");
        }
        if show {
            if self.diagnostics.console.is_some() {
                return Task::none();
            }
            let (id, open) = window::open(window::Settings {
                size: Size::new(830., 430.),
                min_size: Some(Size::new(610., 280.)),
                exit_on_close_request: false,
                icon: crate::view::window_icon(),
                ..Default::default()
            });
            self.diagnostics.console = Some(id);
            open.discard()
        } else if let Some(id) = self.diagnostics.console.take() {
            window::close(id)
        } else {
            Task::none()
        }
    }

    pub fn diagnostics_event(&mut self, event: Event) -> Task<Message> {
        use Event::*;
        let d = &mut self.diagnostics;
        let log = &mut self.session.engine.log;
        match event {
            Checked(r) if d.running => {
                d.running = false;
                let outcome = match r {
                    Ok(mut checks) => {
                        checks.insert(
                            0,
                            checks::Check {
                                name: "Локальный профиль",
                                ok: log.persistent,
                                detail: if log.persistent {
                                    "Профиль открыт, журнал доступен"
                                } else {
                                    "Журнал доступен только в памяти"
                                },
                            },
                        );
                        d.checks = checks;
                        if d.checks.iter().all(|c| c.ok) {
                            Outcome::Done
                        } else {
                            Outcome::Attention
                        }
                    }
                    Err(_) => {
                        d.notice = Some("Проверка прервана. Повторите попытку.");
                        Outcome::Failed
                    }
                };
                log.record(Area::Checks, outcome, None);
            }
            Saved(result) if d.saving => {
                d.saving = false;
                d.notice = result.map(|ok| {
                    if ok {
                        "Отчёт сохранён."
                    } else {
                        "Не удалось сохранить. Выберите новое имя TXT и доступную папку."
                    }
                });
            }
            _ if self.session.page != Page::Diagnostics => {}
            Console(show) => return self.console(show, true),
            Tab(tab) => {
                d.tab = tab;
                d.extra = 0;
                d.confirm = false;
                d.notice = None;
            }
            More => d.extra += 30,
            Check if !d.running => {
                d.running = true;
                d.notice = None;
                d.confirm = false;
                d.checks.clear();
                return Task::perform(io_job(checks::run), |r| Message::Diagnostics(Checked(r)));
            }
            Ask => d.confirm = true,
            Dismiss => d.confirm = false,
            Clear if d.confirm => {
                d.confirm = false;
                d.extra = 0;
                d.notice = Some(if log.clear() {
                    "Журнал очищен. История задач сохранена."
                } else {
                    "Не удалось очистить журнал."
                });
            }
            Copy if !d.checks.is_empty() => {
                d.notice = Some("Отчёт скопирован.");
                return iced::clipboard::write(self.diagnostic_report());
            }
            Save if !d.saving && !d.checks.is_empty() => {
                d.saving = true;
                d.notice = None;
                let report = self.diagnostic_report();
                return Task::perform(
                    async move {
                        let file = rfd::AsyncFileDialog::new()
                            .set_title(tr("Сохранить отчёт OPvid"))
                            .add_filter(tr("Текст"), &["txt"])
                            .set_file_name("OPvid-diagnostics.txt")
                            .save_file()
                            .await?;
                        Some(
                            io_job(move || save(file.path(), &report))
                                .await
                                .is_ok_and(|r| r.is_ok()),
                        )
                    },
                    |r| Message::Diagnostics(Saved(r)),
                );
            }
            _ => {}
        }
        Task::none()
    }
}
