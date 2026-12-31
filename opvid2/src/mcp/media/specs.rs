use super::*;

fn names(names: &[&str]) -> Value {
    json!({"type":"string","enum":names})
}
fn string(max: usize) -> Value {
    json!({"type":"string","minLength":1,"maxLength":max})
}
fn permalink() -> Value {
    let mut url = string(1024);
    url["description"] = json!(
        "Один ролик по HTTPS. YouTube watch, live, shorts или youtu.be. Для других сайтов укажите прямой публичный адрес без параметров и фрагмента. Поддерживаются vk.com и vkvideo.ru /video-123_456 или /clip-123_456, Instagram /reel/ID или /p/ID, TikTok /@name/video/ID, X и Twitter /name/status/ID, Rutube и OK /video/ID, Facebook /name/videos/ID, clips.twitch.tv/ID и Twitch /name/clip/ID, Dailymotion /video/ID."
    );
    url
}
fn array(item: Value) -> Value {
    json!({"type":"array","items":item})
}
fn extend(props: &mut Value, more: Value) {
    props
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
}
fn inspection() -> Value {
    let number = json!({"type":"integer","minimum":0});
    let track = schema(
        json!({"index":number,"channels":number,"language":string(8)}),
        &["index", "channels", "language"],
    );
    let stream = schema(
        json!({"id":string(96),"language":string(8),"extension":string(8),"height":number,"embedded_audio":{"type":"boolean"}}),
        &["id", "language", "extension", "height", "embedded_audio"],
    );
    let sub = schema(
        json!({"code":string(96),"automatic":{"type":"boolean"}}),
        &["code", "automatic"],
    );
    schema(
        json!({
            "kind":names(&["text","subtitles","audio","video","youtube","vk","instagram","tiktok","x","rutube","ok","facebook","twitch","dailymotion"]),
            "bytes":number,"duration_ms":number,"cues":number,"tracks":array(track),
            "video":array(stream.clone()),"audio":array(stream),"captions":array(sub),
            "cover":{"type":"boolean"},"default_video_extension":names(&["mp4","mkv"])
        }),
        &["kind"],
    )
}
fn download(p: &mut Value, pipeline: bool) {
    p["url"] = permalink();
    p["video_id"] = string(96);
    p["audio_id"] = string(96);
    p["kind"] = if pipeline {
        names(&["video", "audio"])
    } else {
        p["caption_code"] = string(96);
        p["automatic"] = json!({"type":"boolean"});
        names(&["video", "silent", "audio", "subtitles", "cover"])
    };
}
fn conversion(p: &mut Value) {
    p["container"] = names(&["mp4", "mkv"]);
    p["mode"] = names(&["copy", "auto", "always"]);
}
fn translator(p: &mut Value, cloud: bool, studio: bool) {
    p["target"] = names(&CODES);
    let mut choices = vec!["argos", "gemma-e4b", "gemma-26b"];
    if studio || cloud {
        choices.push("profile");
    }
    if cloud {
        p["cloud"] = json!({"type":"boolean"});
    }
    p["translator"] = names(&choices);
}

pub(super) fn list(g: &Grants) -> Vec<Spec> {
    let mut specs = vec![];
    let file = string(240);
    let format = names(&["txt", "timed", "srt", "vtt"]);
    if g.inspect {
        let mut props = json!({"input":file,"charset":names(&source::CHARSETS)});
        if g.network {
            props["url"] = permalink();
        }
        let required: &[&str] = if g.network { &[] } else { &["input"] };
        specs.push(Spec::new(
            "inspect_source",
            "Метаданные одного файла input или прямой HTTPS-ссылки url на ролик YouTube, VK Видео, Instagram, TikTok, X (Twitter), Rutube, ОК, Facebook, Twitch Clips или Dailymotion. Кроме YouTube поддерживаются только публичные записи без параметров ссылки. Индекс аудиопотока локального файла передаётся в stream.",
            schema(props,required),
            inspection(),
            true,
        ));
    }
    let result = schema(
        json!({"job_id":{"type":"integer"},"status":names(&["done"]),"artifacts":array(file.clone())}),
        &["job_id", "status", "artifacts"],
    );
    let mut add = |name, desc, props, required: &[&str]| {
        specs.push(Spec::new(
            name,
            desc,
            schema(props, required),
            result.clone(),
            false,
        ));
    };
    let local = ["input", "output"];
    let io = json!({"input":file,"output":file});
    let remote = g.download && g.network;
    if remote {
        let mut p = json!({"output":file});
        download(&mut p, false);
        add(
            "download",
            "Скачать по прямой HTTPS-ссылке один ролик с площадки, поддерживаемой inspect_source. Доступ из профиля только для YouTube с разрешения владельца. Для остальных сайтов нужен публичный ролик без параметров ссылки. Укажите kind и имя output с расширением. По умолчанию используйте default_video_extension из inspect_source. Для видео с аудио MP4 по умолчанию сохраняет совместимое видео, выбирает AAC и преобразует другой звук в AAC. Для исходных потоков используйте MKV, если они требуют этого контейнера. Для встроенного звука audio_id совпадает с video_id.",
            p,
            &["url", "output"],
        );
    }
    if g.convert {
        let mut p = io.clone();
        conversion(&mut p);
        add(
            "convert",
            "Преобразовать MP4/MKV. Контейнер по расширению output. copy сохраняет кодеки, auto меняет несовместимые, always перекодирует.",
            p,
            &local,
        );
    }
    let mut document = io.clone();
    extend(
        &mut document,
        json!({"format":format,"charset":names(&source::CHARSETS)}),
    );
    if g.export {
        add(
            "export",
            "Экспорт TXT, SRT или VTT. Формат по расширению output, для текста с метками выберите timed.",
            document.clone(),
            &local,
        );
    }
    if g.translate {
        document["language"] = names(&CODES);
        translator(&mut document, cloud_allowed(g), g.studio.is_some());
        add(
            "translate",
            "Перевести документ с language на target. По умолчанию Argos. Для разрешённой платной отправки через сохранённый переводчик OPvid нужны translator=profile и cloud=true.",
            document,
            &["input", "output", "language", "target"],
        );
    }
    if g.transcribe {
        let mut p = io;
        let mut models = names(&speech::MODELS);
        models["description"] = json!(
            "tinyasr и tinyasr-fast работают на CPU и используют один пакет tinyasr. Для остальных моделей доступна также CUDA."
        );
        let mut codes = CODES.to_vec();
        codes.push("auto");
        extend(
            &mut p,
            json!({"format":format,"language":names(&codes),"stream":{"type":"integer","minimum":0,"maximum":65535},
            "model":models,"engine":names(&["cpu","cuda"]),"unit":names(&["phrases","words"]),
            "threads":{"type":"integer","enum":speech::THREADS}}),
        );
        add(
            "transcribe",
            "Распознать файл на ПК. stream — индекс аудиопотока, language по умолчанию auto. Формат по расширению output.",
            p.clone(),
            &local,
        );
        if g.translate || remote {
            if g.translate {
                translator(
                    &mut p,
                    g.studio.is_some() && cloud_allowed(g),
                    g.studio.is_some(),
                );
            }
            if remote {
                download(&mut p, true);
                if g.convert {
                    conversion(&mut p);
                }
            }
            let required: &[&str] = if !remote {
                &["input", "output", "target"]
            } else if !g.translate {
                &["url", "output"]
            } else {
                &["output"]
            };
            add(
                "run_pipeline",
                "Для input сохраните расшифровку в output и укажите target для перевода. Для прямой HTTPS-ссылки url из inspect_source сохраните загрузку в output, при необходимости задайте container, затем получите расшифровку (по умолчанию SRT) и при заданном target перевод. Для настроек OPvid укажите translator=profile, для облака также cloud=true.",
                p,
                required,
            );
        }
    }
    specs
}
