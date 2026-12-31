use super::*;

// A single-use operation may run on any worker. The owner alone advances the queue.
pub struct Execution {
    pub(super) db: Arc<Profile>,
    pub(super) work: Work,
}
impl Execution {
    pub fn id(&self) -> i64 {
        self.work.ticket.id
    }
    pub fn reports_progress(&self) -> bool {
        self.work.ticket.area != Area::Export
    }
    pub(crate) fn execute_with_models(
        self,
        notify: impl Fn(usize, usize),
        install: Option<&dyn Fn(crate::models::Progress)>,
    ) -> Result<PathBuf, String> {
        let live_progress = self.reports_progress();
        let db = self.db;
        let Work {
            ticket: Ticket { id, token, .. },
            input,
            translation: request,
            path,
            format,
        } = self.work;
        let failure = || io::Error::other("Не удалось обновить историю.");
        db.mark(id, Status::Running, None)
            .map_err(|_| explain(failure()))?;
        if live_progress {
            if path.try_exists().map_err(explain)? {
                return Err(explain(io::ErrorKind::AlreadyExists.into()));
            }
            if !path.parent().is_some_and(|dir| dir.is_dir()) {
                return Err(explain(io::ErrorKind::NotFound.into()));
            }
        }
        let doc = match input {
            Input::Conversion(_guard, plan) => {
                return crate::convert::execute(
                    &plan.path,
                    &plan,
                    &path,
                    &token,
                    |pct| {
                        notify(pct, 100);
                    },
                    |hash| {
                        db.mark(id, Status::Publishing, Some(hash))
                            .map_err(|_| "Не удалось записать историю.")
                    },
                )
                .map_err(String::from);
            }
            Input::Download(req) => {
                return req
                    .execute(
                        &path,
                        &token,
                        |pct| {
                            notify(pct, 100);
                        },
                        |hash| {
                            db.mark(id, Status::Publishing, Some(hash))
                                .map_err(|_| "Не удалось записать историю.")
                        },
                    )
                    .map_err(String::from);
            }
            Input::Document(doc) => doc,
            Input::Media(source, speech, language) => {
                if let Some(report) = install {
                    crate::models::prepare_speech(speech.settings, &token, report)?;
                }
                let (result, detected) = crate::speech::recognize_with_models(
                    &source,
                    speech,
                    language,
                    &token,
                    |pct| notify(pct, 100),
                    install,
                )?;
                if language == "Авто"
                    && let Some(name) = detected
                {
                    db.record_language(id, name)
                        .map_err(|_| explain(failure()))?;
                }
                Arc::new(result)
            }
        };
        let translated = if let Some(request) = request {
            Some(crate::translate::run(
                &db.root,
                &doc,
                &request,
                &token,
                |done, total| {
                    notify(done, total);
                },
            )?)
        } else {
            None
        };
        let result = translated.as_ref().map_or(doc.as_ref(), |v| &v.document);
        let saved = export::save_checked(result, format, &path, &token, |hash| {
            db.mark(id, Status::Publishing, Some(hash))
                .map_err(|_| failure())
        })
        .map_err(explain)?;
        if let Some(t) = translated {
            t.published();
        }
        Ok(saved)
    }
}

pub fn available_path(base: &Path, stem: &str, ext: &str) -> Result<PathBuf, &'static str> {
    for n in 1..=9999 {
        let number = if n == 1 {
            String::new()
        } else {
            format!(" ({n})")
        };
        let path = base.join(format!("{stem}{number}.{ext}"));
        if !path
            .try_exists()
            .map_err(|_| "Проверьте доступ к папке результата.")?
        {
            return Ok(path);
        }
    }
    Err("Выберите другую папку для результата.")
}

pub(crate) fn explain(error: io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists => "Файл уже существует. Выберите другое имя.".into(),
        io::ErrorKind::StorageFull => "Недостаточно места. Выберите другой диск.".into(),
        io::ErrorKind::PermissionDenied => "Нет доступа для записи. Выберите другую папку.".into(),
        io::ErrorKind::NotFound => "Папка недоступна. Выберите другую папку.".into(),
        _ => format!("Не удалось сохранить файл. {error}"),
    }
}
