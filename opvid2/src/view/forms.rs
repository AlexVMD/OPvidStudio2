//! Fields that the material card and the settings share.
use super::*;
use crate::{
    Format, LANGUAGES,
    convert::{self, Change, Settings as Conversion},
    provider::{Config, STYLES},
    source::CHARSETS,
    speech,
    work::{Kind, Material},
};
use iced::widget::column;
use iced::widget::{canvas, text_editor};
use iced::{Point, Rectangle, mouse};

const LEAST: f32 = 200.;
const GAP: f32 = 16.;

pub fn gather<'a>(items: Vec<El<'a>>, width: f32) -> El<'a> {
    grid(items, width, LEAST, GAP)
}
pub fn conversion<'a>(current: Conversion, width: f32, message: fn(Change) -> Message) -> El<'a> {
    let choice = |label, items: &[&'static str], value, change: fn(&'static str) -> Change| {
        field(
            label,
            select(names(items), &value, Fill, move |v| message(change(v))),
            None,
        )
    };
    gather(
        vec![
            choice(
                "Контейнер",
                &convert::CONTAINERS,
                current.container,
                Change::Container,
            ),
            choice(
                "Перекодирование",
                &convert::MODES,
                current.mode,
                Change::Mode,
            ),
            choice(
                "Если MP4 не получается без потерь",
                &convert::FALLBACKS,
                current.fallback,
                Change::Fallback,
            ),
            choice("Звук", &convert::AUDIO, current.audio, Change::Audio),
        ],
        width,
    )
}

/// The most useful models come first.
pub const MODELS: [&str; speech::MODELS.len()] = [
    "large-v3-turbo",
    "large-v3",
    "large-v3-q5_0",
    "large-v3-turbo-q5_0",
    "medium",
    "small",
    "small-q5_1",
    "base",
    "tiny",
    "tinyasr",
    "tinyasr-fast",
];
/// "large-v3-turbo" is "Whisper Large-v3 Turbo" for a person.
pub fn model_name(key: &str) -> String {
    match key {
        "tinyasr" => "TinyASR".into(),
        "tinyasr-fast" => "TinyASR Fast".into(),
        _ => speech::model_id(key).map_or_else(|| key.to_owned(), |id| id.label().to_owned()),
    }
}
pub fn engine_name(engine: &str) -> &'static str {
    if engine == speech::ENGINES[1] {
        "Видеокарта (CUDA)"
    } else {
        "Процессор"
    }
}
pub fn languages(auto: bool) -> Vec<Item<&'static str>> {
    auto.then(|| Item("Авто", "Авто".to_owned()))
        .into_iter()
        .chain(names(&LANGUAGES))
        .collect()
}
pub fn formats(items: &[Format]) -> Vec<Item<Format>> {
    items
        .iter()
        .map(|f| Item(*f, f.label().to_owned()))
        .collect()
}
/// Model, device and threads.
pub fn recognition<'a>(
    app: &App,
    s: speech::Settings,
    width: f32,
    model: fn(&'static str) -> Message,
    engine: fn(&'static str) -> Message,
    threads: fn(u32) -> Message,
) -> El<'a> {
    let models = MODELS.iter().map(|m| Item(*m, model_name(m))).collect();
    let summary = match s.model {
        "tinyasr" => Some("Только процессор. Русский, английский, украинский".to_owned()),
        "tinyasr-fast" => Some("Только процессор, быстрый вариант".to_owned()),
        m => speech::model_id(m).and_then(speech::model_summary),
    };
    let device: El<'a> = if s.is_tinyasr() {
        locked("Процессор", Fill)
    } else {
        select(
            [speech::ENGINES[1], speech::ENGINES[0]]
                .map(|e| Item(e, engine_name(e).to_owned()))
                .into(),
            &s.engine,
            Fill,
            engine,
        )
    };
    let mut items = vec![
        field("Модель", select(models, &s.model, Fill, model), summary),
        field("Где считать", device, None),
    ];
    if s.is_tinyasr() || s.engine == speech::ENGINES[0] {
        items.push(field(
            "Потоки процессора",
            select(names(&speech::THREADS), &s.threads, Fill, threads),
            None,
        ));
    }
    let mut body = column![gather(items, width)].spacing(16);
    let installed = &app.work.installed;
    if !installed.models.contains(&s.model) {
        body = body.push(note(
            Icon::Down,
            phrase(
                vec![
                    Part::Plain(
                        "Модель ещё не установлена. Она скачается перед первым запуском. ".into(),
                    ),
                    Part::Link(
                        "Открыть модели",
                        Message::Models(crate::models::Event::Open(true)),
                    ),
                ],
                BODY,
                INK,
            ),
            Tone::Plain,
        ));
    } else if let Some(problem) = installed.blocking_problem(s) {
        body = body.push(note(Icon::Alert, t(problem), Tone::Bad));
    }
    body.into()
}
/// Languages, style and format of the translation of one material.
pub fn translation<'a>(app: &'a App, m: &Material, width: f32) -> El<'a> {
    let config = m.config(&app.session.prefs);
    let mut from = languages(false);
    if m.from == "Авто" {
        from.insert(0, Item("Авто", "Выберите язык".into()));
    }
    let mut items = vec![
        field(
            "С какого языка",
            select(from, &m.from, Fill, |v| go(Do::From(v))),
            None,
        ),
        field(
            "На какой язык",
            select(languages(false), &m.to, Fill, |v| go(Do::To(v))),
            None,
        ),
        style(&config, |v| go(Do::Style(v))),
        field(
            "Формат",
            if m.formats().len() == 1 {
                locked(m.translated_format().label(), Fill)
            } else {
                select(formats(m.formats()), &m.translated_format(), Fill, |v| {
                    go(Do::Format(v))
                })
            },
            None,
        ),
    ];
    if m.kind == Kind::Doc {
        items.push(field(
            "Кодировка файла",
            select(names(&CHARSETS), &m.charset, Fill, |v| go(Do::Charset(v))),
            None,
        ));
    }
    let mut body = column![gather(items, width)].spacing(16);
    if config.style == STYLES[3] {
        body = body.push(instruction(app));
    }
    body.into()
}
pub fn style<'a>(config: &Config, message: fn(&'static str) -> Message) -> El<'a> {
    if config.fixed_style() {
        field(
            "Стиль перевода",
            locked(STYLES[0], Fill),
            Some("Этот переводчик не меняет стиль".into()),
        )
    } else {
        field(
            "Стиль перевода",
            select(names(&STYLES), &config.style, Fill, message),
            None,
        )
    }
}
/// Dragging the corner changes only the height. The panel owns the width.
struct Grip(f32);

impl canvas::Program<Message> for Grip {
    type State = Option<f32>;

    fn update(
        &self,
        held: &mut Self::State,
        event: &iced::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        use iced::Event::{Mouse, Window};
        use mouse::{Button::Left, Event::*};
        match event {
            Mouse(ButtonPressed(Left)) => {
                *held = Some(cursor.position_over(bounds)?.y - self.0);
            }
            Mouse(CursorMoved { .. }) => {
                let height = cursor.position()?.y - (*held)?;
                return Some(
                    canvas::Action::publish(go(Do::ResizeInstruction(height))).and_capture(),
                );
            }
            Mouse(ButtonReleased(Left)) | Window(iced::window::Event::Unfocused) => {
                held.take()?;
            }
            _ => return None,
        }
        Some(canvas::Action::request_redraw().and_capture())
    }

    fn mouse_interaction(
        &self,
        held: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if held.is_some() || cursor.is_over(bounds) {
            mouse::Interaction::ResizingVertically
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        held: &Self::State,
        renderer: &iced::Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let color = if held.is_some() || cursor.is_over(bounds) {
            ORANGE
        } else {
            MUTE
        };
        for length in [5., 10., 15.] {
            frame.stroke(
                &canvas::Path::line(Point::new(19. - length, 19.), Point::new(19., 19. - length)),
                canvas::Stroke::default().with_width(1.6).with_color(color),
            );
        }
        vec![frame.into_geometry()]
    }
}

pub fn instruction(app: &App) -> El<'_> {
    let height = app
        .work
        .instruction_height
        .min((app.viewport.height - 160.).max(crate::work::MIN_INSTRUCTION_HEIGHT));
    let editor = text_editor(&app.work.instruction)
        .placeholder(crate::i18n::literal(
            "Например: переводи разговорно, названия мест не переводи",
        ))
        .on_action(|a| go(Do::Instruction(a)))
        .size(BODY)
        .line_height(LH)
        .font(UI)
        .height(height)
        .padding(Padding::from([9, 12]).right(26))
        .style(|_, s| {
            let edge = match s {
                text_editor::Status::Focused { .. } => ORANGE,
                text_editor::Status::Hovered => MUTE,
                _ => EDGE,
            };
            text_editor::Style {
                background: BG.into(),
                border: round(edge, 1., 6.),
                placeholder: MUTE,
                value: INK,
                selection: SELECTION,
            }
        });
    let limit = crate::vault::instruction::LIMIT;
    let error = app.session.instruction_error();
    let text = app.custom.trim();
    let count = text.chars().count();
    let status = if let Some(e) = error {
        hint(e).color(BAD)
    } else if text.is_empty() {
        hint("Пока пусто")
    } else if text != app.session.instruction() {
        hint("Сохраняю…")
    } else {
        hint("Сохранено в профиле Windows")
    };
    column![
        hint(format!(
            "Ваша инструкция переводчику, до {} знаков{}",
            crate::work::grouped(limit),
            if count + 200 > limit {
                format!(", сейчас {}", crate::work::grouped(count))
            } else {
                String::new()
            }
        )),
        stack![
            editor,
            container(canvas(Grip(height)).width(24).height(24))
                .align_right(Fill)
                .align_bottom(Fill)
        ],
        ends(
            status,
            press(
                "Удалить инструкцию",
                Message::Session(Action::RemoveInstruction)
            )
            .icon(Icon::Trash)
            .red()
            .when(count > 0 || error.is_some()),
            false
        )
    ]
    .spacing(6)
    .into()
}
