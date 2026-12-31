//! Explicit live benchmark. Sends the specified public English TXT/SRT to
//! the selected Codex model using the signed-in ChatGPT account. Never run by CI.
use opvid2::{
    codex::{Config, Effort},
    document::{Document, Format},
    export::Control,
    translate::{Request, run},
};
use std::{env, fs, path::Path, time::Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 5 || args[1] != "--send-public-text" {
        return Err(
            "Usage: translation_bench --send-public-text MODEL SOURCE.{txt,srt} NEW_OUTPUT".into(),
        );
    }
    let format = match Path::new(&args[3]).extension().and_then(|s| s.to_str()) {
        Some("txt") => Format::Text,
        Some("srt") => Format::Srt,
        _ => return Err("Expected .txt or .srt".into()),
    };
    if Path::new(&args[4]).exists() {
        return Err("Output exists".into());
    }
    let text = fs::read_to_string(&args[3])?;
    let chars = text.chars().count();
    let doc = Document::parse(text, format)?;
    let request = Request {
        resume: false,
        config: Config {
            model: args[2].clone(),
            effort: Effort::Low,
            shared: true,
            ..Config::default()
        },
        from: "Английский",
        to: "Русский",
        custom: String::new(),
    };
    let root = tempfile::tempdir()?;
    let start = Instant::now();
    let result = run(root.path(), &doc, &request, &Control::default(), |i, n| {
        eprintln!(
            "completed={i}/{n} elapsed_ms={}",
            start.elapsed().as_millis()
        );
    })?;
    let elapsed = start.elapsed();
    let mut output = Vec::new();
    result.document.write(format, &mut output)?;
    Document::parse(String::from_utf8(output.clone())?, format)?;
    if format == Format::Srt
        && (doc.count() != result.document.count()
            || doc.duration_ms() != result.document.duration_ms())
    {
        return Err("Subtitle layout changed".into());
    }
    use std::io::Write;
    fs::File::create_new(&args[4])?.write_all(&output)?;
    println!(
        "model={} effort=low chars={chars} elapsed_ms={}",
        args[2],
        elapsed.as_millis()
    );
    result.published();
    Ok(())
}
