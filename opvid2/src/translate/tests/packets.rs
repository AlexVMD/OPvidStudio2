use super::*;
use crate::document::translation::Limits;
use crate::provider::{Provider, Service};

#[test]
fn a_natural_break_cannot_increase_request_count() {
    let mut rows = vec!["a"; 2560];
    rows[29] = "Stop.";
    let doc = Document::parse(rows.join("\n"), Format::Text).unwrap();
    let plan = Plan::new(&doc).unwrap();
    assert_eq!(plan.blocks.len(), 64);
    assert_eq!(plan.blocks[0].len(), 40);
}

#[test]
fn unrelated_terms_are_not_attached_to_substrings_or_other_cues() {
    let input = vec![
        "Alice met Ann".to_string(),
        "Bob".to_string(),
        "東京へ".to_string(),
    ];
    let raw = json!({
        "items":[{"id":1,"text":"Алиса встретила Энн"},{"id":2,"text":"Боб"},{"id":3,"text":"в Токио"}],
        "glossary":[{"source":"Alice","target":"Боб"},{"source":"Ann","target":"Энн"},{"source":"東京","target":"Токио"}]
    });
    let block = Block::parse(&input, &raw.to_string()).unwrap();
    assert_eq!(block.terms.len(), 2);
    let mut memory = Memory::default();
    memory.learn(block.terms);
    let ctx = memory.context(
        &[],
        &["Alice's announcement".to_string()],
        None,
        Limits::LARGE,
    );
    assert!(ctx.glossary.is_empty());
    let ctx = memory.context(&[], &["Ann in 東京へ".to_string()], None, Limits::LARGE);
    assert_eq!(ctx.glossary.len(), 2);
}

#[test]
fn limits_respect_model_and_runtime() {
    let mut cfg = request().config;
    for (id, expected) in [
        ("fixture-model", Limits::COMPACT),
        ("gpt-4o-2024-05-13", Limits::COMPACT),
        ("gpt-4.1", Limits::STANDARD),
        ("gpt-5-nano", Limits::STANDARD),
        ("gpt-6.2-sol", Limits::LARGE),
        ("gpt-12.1", Limits::LARGE),
    ] {
        cfg.model = id.to_owned();
        assert_eq!(limits(&cfg), expected);
    }
    cfg.provider = Provider::Api(Service::DeepSeek, String::new());
    assert_eq!(limits(&cfg), Limits::STANDARD);
    cfg.provider = Provider::Local(crate::Local::GemmaE4b);
    assert_eq!(limits(&cfg), Limits::COMPACT);
}

#[test]
fn long_text_is_lossless_and_caps_include_every_item() {
    let input = format!(
        "{} {}\n{}",
        "故事。".repeat(5100),
        "м".repeat(15000),
        "Hello world!\r\n".repeat(453)
    );
    let doc = Document::parse(input.clone(), Format::Text).unwrap();
    for budget in [Limits::COMPACT, Limits::STANDARD, Limits::LARGE] {
        let plan = Plan::with_limits(&doc, budget).unwrap();
        for block in &plan.blocks {
            assert!(block.len() <= budget.parts);
            assert!(block.iter().map(|s| s.chars().count()).sum::<usize>() <= budget.chars);
        }
        assert_eq!(content(&plan.finish(&doc, &plan.blocks).unwrap()), input);
    }
}

#[test]
fn glossary_is_grounded_relevant_and_restored_on_resume() {
    let dir = tempdir().unwrap();
    let mut req = request();
    req.config.model = "gpt-6.2-sol".into();
    req.config.style = STYLES[3];
    req.custom = "Не меняй регистр имён.".to_owned();
    let doc = Document::parse(
        format!("Tara and Alice\n{}Tara returns", "some words\n".repeat(299)),
        Format::Text,
    )
    .unwrap();
    let mut i = 0;
    let interrupted = execute(
        dir.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, prompt| {
            let input = data(prompt);
            assert!(prompt.contains(&req.custom));
            i += 1;
            if i == 3 {
                return Err("pause");
            }
            assert!(schema_for(prompt)["properties"]["glossary"].is_object());
            let mut out: Value = serde_json::from_str(&reply(&input, "перевод")).unwrap();
            if i == 1 {
                out["items"][0]["text"] = json!("Тара и Алиса");
                out["glossary"] = json!([
                    {"source":"Tara","target":"Тара"},
                    {"source":"Alice","target":"Алиса"},
                    {"source":"words","target":"выдумано"},
                    {"source":"returns","target":"Тара"}
                ]);
            } else {
                assert_eq!(input["glossary_for_context_only"], json!([]));
                assert_eq!(
                    input["next_source_for_context_only"],
                    json!(["Tara returns"])
                );
            }
            Ok(out.to_string())
        },
    );
    assert!(interrupted.is_err());
    assert_eq!(i, 3);
    let resumed = execute(
        dir.path(),
        &doc,
        &req,
        &Control::default(),
        |_, _| {},
        |_, prompt| {
            assert!(prompt.contains(&req.custom));
            assert_eq!(schema_for(prompt), schema());
            let input = data(prompt);
            assert_eq!(input["items"][0]["text"], "Tara returns");
            assert_eq!(
                input["glossary_for_context_only"],
                json!([{"source":"Tara","target":"Тара"}])
            );
            assert_eq!(input["next_source_for_context_only"], json!([]));
            Ok(reply(&input, "Тара"))
        },
    )
    .unwrap();
    assert!(content(&resumed.document).starts_with("Тара и Алиса\n"));
}

#[test]
fn context_is_bounded_and_never_becomes_output() {
    let prev = vec![vec!["а".repeat(4000) + "Я"]];
    let next = vec!["界".repeat(900)];
    let ctx = Memory::default().context(&prev, &[], Some(&next), Limits::LARGE);
    assert_eq!(ctx.previous[0].chars().count(), 2000);
    assert!(ctx.previous[0].ends_with('Я'));
    assert_eq!(ctx.next[0].chars().count(), 500);
    let prompt = request().prompt(&["new".to_string()], &ctx);
    assert_eq!(data(&prompt)["items"], json!([{"id":1,"text":"new"}]));
    assert_eq!(schema_for("check"), schema());
}

#[test]
fn captions_prefer_pauses_before_the_ceiling() {
    let mut srt = String::new();
    for i in 0..155 {
        let start = i * 1000 + if i >= 130 { 2000 } else { 0 };
        let t = |ms| opvid2::document::time(ms).replace('.', ",");
        srt.push_str(&format!(
            "{}\n{} --> {}\nLine {}\n\n",
            i + 1,
            t(start),
            t(start + 900),
            i
        ));
    }
    let doc = Document::parse(srt.clone(), Format::Srt).unwrap();
    let plan = Plan::with_limits(&doc, Limits::LARGE).unwrap();
    assert_eq!(plan.blocks[0].len(), 130);
    assert_eq!(content(&plan.finish(&doc, &plan.blocks).unwrap()), srt);
}

#[test]
fn paragraph_and_sentence_boundaries_avoid_orphaned_phrases() {
    let budget = Limits {
        chars: 1000,
        parts: 5,
    };
    for (input, n) in [
        ("a\nb\nc\nYes.”\nDr.\nFisher", 4),
        ("a\nb\nc\npara\n\nthen\nend", 4),
        ("a\nb\nc\nd\ne\nf", 5),
    ] {
        let doc = Document::parse(input.into(), Format::Text).unwrap();
        let plan = Plan::with_limits(&doc, budget).unwrap();
        assert_eq!(plan.blocks[0].len(), n);
    }
}
