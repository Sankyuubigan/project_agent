//! Юнит-тесты патчера «Умный Markdown» (чек-лист PRP Шага 2).

use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::anchors::apply_edit;
use super::applier::{apply, prepare, undo_last};
use super::models::{ChangeKind, PatchError, PreparedKind};
use super::parser::{parse, render_change};
use super::report::{apply_prepared, dry_run, PatchReport};

// ---------------------------------------------------------------- парсер

#[test]
fn parse_whole_file_happy_path() {
    let out = parse("текст до\n<<<FILE: src/app.py>>>\nfn main() {}\n<<<END_FILE: src/app.py>>>\nтекст после");
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].path, "src/app.py");
    match &out.changes[0].kind {
        ChangeKind::Whole { content } => assert_eq!(content, "fn main() {}"),
        other => panic!("ожидался Whole, получен {other:?}"),
    }
}

#[test]
fn parse_backslash_path_normalized() {
    let out = parse("<<<FILE: src\\nested\\mod.rs>>>\nx\n<<<END_FILE: src\\nested\\mod.rs>>>");
    assert!(out.errors.is_empty());
    assert_eq!(out.changes[0].path, "src/nested/mod.rs");
}

#[test]
fn parse_bare_end_inside_block_is_content() {
    // Self-hosting: голый END_FILE (как в документации формата) не закрывает блок.
    let body = "описание формата:\n<<<END_FILE>>>\nконец примера";
    let out = parse(format!("<<<FILE: doc/format.md>>>\n{body}\n<<<END_FILE: doc/format.md>>>").as_str());
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(!out.warnings.is_empty(), "должен быть WARN о голом END_FILE");
    match &out.changes[0].kind {
        ChangeKind::Whole { content } => assert!(content.contains("<<<END_FILE>>>")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn parse_end_path_mismatch_is_error() {
    let out = parse("<<<FILE: src/a.py>>>\nx\n<<<END_FILE: src/b.py>>>");
    assert_eq!(out.changes.len(), 0, "блок с неверным END не применяется");
    assert_eq!(out.errors.len(), 1);
    assert_eq!(out.errors[0].path.as_deref(), Some("src/a.py"));
    assert!(out.errors[0].reason.contains("не совпадает"));
}

#[test]
fn parse_unclosed_block_is_error() {
    let out = parse("<<<FILE: src/a.py>>>\nfn f() {}\n");
    assert_eq!(out.errors.len(), 1);
    assert!(out.errors[0].reason.contains("незакрытый"));
}

#[test]
fn parse_delete_file_tag() {
    let out = parse("пояснение\n<<<DELETE_FILE: src/old.py>>>\n");
    assert!(out.errors.is_empty());
    assert_eq!(out.changes.len(), 1);
    assert_eq!(out.changes[0].kind, ChangeKind::Delete);
}

#[test]
fn parse_empty_block_creates_empty_file_with_warning() {
    // Решение владельца: пустой блок = пустой файл, НЕ удаление.
    let out = parse("<<<FILE: .gitkeep>>>\n<<<END_FILE: .gitkeep>>>");
    assert!(out.errors.is_empty());
    assert!(out.warnings.iter().any(|w| w.contains("пустой файл")));
    match &out.changes[0].kind {
        ChangeKind::Whole { content } => assert!(content.is_empty()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn parse_path_escape_rejected() {
    for bad in ["../secret.txt", "a/../../b.txt", "/abs/path.txt", "C:\\win\\x.txt", "   "] {
        let out = parse(format!("<<<FILE: {bad}>>>\nx\n<<<END_FILE: {bad}>>>").as_str());
        assert_eq!(out.errors.len(), 1, "путь `{bad}` должен быть отклонён");
    }
}

#[test]
fn parse_search_replace_block() {
    let body = "<<<<<<< SEARCH\nold line\n=======\nnew line\n>>>>>>> REPLACE";
    let out = parse(format!("<<<FILE: src/a.py>>>\n{body}\n<<<END_FILE: src/a.py>>>").as_str());
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    match &out.changes[0].kind {
        ChangeKind::Edits { edits } => {
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].search, "old line");
            assert_eq!(edits[0].replace, "new line");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn parse_multiple_files_and_ignored_text() {
    let out = parse(
        "пояснение 1\n<<<FILE: a.txt>>>\nA\n<<<END_FILE: a.txt>>>\nпояснение 2\n\
         <<<FILE: b.txt>>>\nB\n<<<END_FILE: b.txt>>>",
    );
    assert!(out.errors.is_empty());
    assert_eq!(out.changes.len(), 2);
    assert_eq!(out.changes[0].path, "a.txt");
    assert_eq!(out.changes[1].path, "b.txt");
}

// ---------------------------------------------------------------- якоря

#[test]
fn anchor_level1_exact() {
    let out = apply_edit("a\nold line\nb", "old line", "new line").unwrap();
    assert_eq!(out, "a\nnew line\nb");
}

#[test]
fn anchor_level2_trailing_whitespace_and_crlf() {
    let content = "a\r\nold line   \r\nb\r\n";
    let out = apply_edit(content, "old line\n", "new line\n").unwrap();
    assert!(out.starts_with("a\nnew line\nb\n"), "{out:?}");
}

#[test]
fn anchor_level3_relative_indentation() {
    let content = "fn f() {\n    if x {\n        old_call();\n    }\n}";
    let search = "if x {\n    old_call();\n}";
    let replace = "if x {\n    new_call();\n    log();\n}";
    let out = apply_edit(content, search, replace).unwrap();
    assert!(
        out.contains("        new_call();\n        log();"),
        "сдвиг на 4 пробела не применён: {out:?}"
    );
    assert!(!out.contains("old_call"));
}

#[test]
fn anchor_not_found() {
    let err = apply_edit("abc", "nope", "x").unwrap_err();
    assert!(matches!(
        err,
        super::anchors::AnchorError::NotFound { .. }
    ));
}

/// Подсказка-дифф при NotFound (PRP 19.11.26 шаг 5): показывает ближайшее
/// окно файла и первое расхождение — сценарий «SEARCH выдан по другой
/// версии файла» (реальный кейс yaml king_orch_3).
#[test]
fn anchor_not_found_hint_shows_mismatch() {
    let content = "- id: call_synthesizer\n  type: llm_worker\n  agent: synthesizer\n  inject_response:\n  - decomposer\n  - soma_translator\n";
    let search = "- id: call_synthesizer\n  type: llm_worker\n  agent: synthesizer\n  task: Выбери стартовую мишень.\n  inject_response:\n  - decomposer\n  - soma_translator\n";
    let err = apply_edit(content, search, "x").unwrap_err();
    let reason = err.reason();
    assert!(
        reason.contains("первое расхождение"),
        "нет подсказки-диффа: {reason}"
    );
    assert!(
        reason.contains("стартовую"),
        "подсказка не показывает строку SEARCH: {reason}"
    );
    assert!(
        reason.contains("inject_response"),
        "подсказка не показывает строку файла: {reason}"
    );
}

#[test]
fn anchor_ambiguous() {
    let err = apply_edit("x\nold\ny\nold\nz", "old", "new").unwrap_err();
    assert!(matches!(err, super::anchors::AnchorError::Ambiguous { count: 2 }));
}

/// Кейс владельца 30.11.26 (core_rules.md): различие ДАЛЬШЕ 120-го символа —
/// подсказка обязана показать окно вокруг расхождения, иначе обе строки в
/// отчёте выглядят одинаковыми и модель не понимает, что чинить.
#[test]
fn anchor_not_found_hint_shows_far_mismatch() {
    let prefix = "- **Vanilla-хост (без npm/бандлера):** JS плагина (включая web-component `<logs-panel>`) доставляется официальным стандартным путём, и это довольно длинное продолжение текста, чтобы расхождение оказалось далеко";
    assert!(prefix.chars().count() > 120, "префикс должен превышать окно обрезки");
    let file_line = format!("{prefix}, файл-версия.");
    let search_line = format!("{prefix}, SEARCH-версия.");
    let content = format!("общая строка\n{file_line}\nобщий хвост\n");
    let search = format!("общая строка\n{search_line}\nобщий хвост\n");
    let err = apply_edit(&content, &search, "x").unwrap_err();
    let reason = err.reason();
    assert!(
        reason.contains("файл-версия") && reason.contains("SEARCH-версия"),
        "окно вокруг расхождения не показано: {reason}"
    );
    assert!(reason.contains("символ"), "нет номера символа: {reason}");
}

// ---------------------------------------------------------------- аплаер

fn make_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, content).unwrap();
}

fn change_whole(path: &str, content: &str) -> super::models::FileChange {
    super::models::FileChange {
        path: path.to_string(),
        kind: ChangeKind::Whole { content: content.to_string() },
    }
}

#[test]
fn apply_creates_new_file_in_nested_dir() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let change = change_whole("deep/nested/new.rs", "fn new() {}\n");
    let prepared = prepare(root.path(), &change).unwrap();
    let report = apply(root.path(), backup.path(), &[prepared]);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(report.applied, ["deep/nested/new.rs"]);
    assert_eq!(
        fs::read_to_string(root.path().join("deep/nested/new.rs")).unwrap(),
        "fn new() {}\n"
    );
}

#[test]
fn apply_edits_to_existing_file() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    make_file(root.path(), "app.txt", "line1\nold\nline3\n");
    let change = super::models::FileChange {
        path: "app.txt".to_string(),
        kind: ChangeKind::Edits {
            edits: vec![super::models::Edit {
                search: "old".to_string(),
                replace: "new".to_string(),
            }],
        },
    };
    let prepared = prepare(root.path(), &change).unwrap();
    let report = apply(root.path(), backup.path(), &[prepared]);
    assert!(report.failed.is_empty());
    assert_eq!(
        fs::read_to_string(root.path().join("app.txt")).unwrap(),
        "line1\nnew\nline3\n"
    );
}

#[test]
fn prepare_edits_missing_file_is_error() {
    let root = tempdir().unwrap();
    let change = super::models::FileChange {
        path: "ghost.txt".to_string(),
        kind: ChangeKind::Edits { edits: vec![] },
    };
    let err = prepare(root.path(), &change).unwrap_err();
    assert!(err.reason.contains("не существует"), "{}", err.reason);
}

#[test]
fn apply_delete_existing_and_missing() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    make_file(root.path(), "gone.txt", "x");
    let del = super::models::FileChange { path: "gone.txt".to_string(), kind: ChangeKind::Delete };
    let prepared = prepare(root.path(), &del).unwrap();
    let report = apply(root.path(), backup.path(), &[prepared]);
    assert!(report.failed.is_empty());
    assert!(!root.path().join("gone.txt").exists());

    let del_missing =
        super::models::FileChange { path: "ghost.txt".to_string(), kind: ChangeKind::Delete };
    assert!(prepare(root.path(), &del_missing).is_err(), "удаление несуществующего — ошибка");
}

#[test]
fn backup_and_undo_restore_state() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    make_file(root.path(), "existing.txt", "СТАРОЕ\n");
    let changes = vec![
        change_whole("existing.txt", "НОВОЕ\n"),
        change_whole("created.txt", "создан\n"),
    ];
    let prepared: Vec<_> = changes.iter().map(|c| prepare(root.path(), c).unwrap()).collect();
    let report = apply(root.path(), backup.path(), &prepared);
    assert!(report.failed.is_empty());
    assert_eq!(report.backed_up, ["existing.txt"]);

    let restored = undo_last(root.path(), backup.path()).unwrap();
    assert_eq!(restored, 2);
    assert_eq!(
        fs::read_to_string(root.path().join("existing.txt")).unwrap(),
        "СТАРОЕ\n"
    );
    assert!(!root.path().join("created.txt").exists(), "созданный файл удаляется при Undo");
}

#[test]
fn second_undo_is_error_no_manifest() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    make_file(root.path(), "f.txt", "1\n");
    let change = change_whole("f.txt", "2\n");
    let prepared = prepare(root.path(), &change).unwrap();
    apply(root.path(), backup.path(), &[prepared]);
    assert!(undo_last(root.path(), backup.path()).is_ok());
    assert!(undo_last(root.path(), backup.path()).is_err(), "манифест погашен");
}

#[test]
fn apply_reports_failed_write_without_touching_others() {
    // Файл-каталог вместо файла: запись падает, остальное не должно примениться.
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    fs::create_dir_all(root.path().join("blocker.txt")).unwrap();
    let changes = vec![change_whole("ok.txt", "ok\n"), change_whole("blocker.txt", "x")];
    let prepared: Vec<_> = changes.iter().map(|c| prepare(root.path(), c).unwrap()).collect();
    let report = apply(root.path(), backup.path(), &prepared);
    assert_eq!(report.failed.len(), 1);
    assert!(report.applied.is_empty(), "откат: ничего не должно остаться");
    assert!(!root.path().join("ok.txt").exists(), "ok.txt должен быть откачен");
}

#[test]
fn prepared_write_content_is_lf_normalized() {
    // Парсер собирает содержимое через .lines()+join — CRLF внутри блока
    // нормализуется ещё на разборе.
    let out = parse("<<<FILE: a.txt>>>\r\nline1\r\nline2\r\n<<<END_FILE: a.txt>>>");
    assert!(out.errors.is_empty());
    match &out.changes[0].kind {
        ChangeKind::Whole { content } => assert_eq!(content, "line1\nline2"),
        other => panic!("{other:?}"),
    }
    // Аплаер: PreparedKind::Write содержит уже нормализованный текст.
    let root = tempdir().unwrap();
    let prepared = prepare(root.path(), &out.changes[0]).unwrap();
    match prepared.kind {
        PreparedKind::Write { content } => assert!(!content.contains('\r')),
        other => panic!("{other:?}"),
    }
}

// -------------------------------------------------- отчёт и частичное применение

/// Решающий кейс владельца 27.11.26: 1 битый блок (обрыв ответа) не должен
/// блокировать подготовку остальных — они ждут кнопки «применить только валидные».
#[test]
fn dry_run_keeps_valid_blocks_when_one_block_is_broken() {
    let root = tempdir().unwrap();
    make_file(root.path(), "a.txt", "old a\n");
    make_file(root.path(), "b.txt", "old b\n");
    let text = "\
<<<FILE: a.txt>>>
<<<<<<< SEARCH
old a
=======
new a
>>>>>>> REPLACE
<<<END_FILE: a.txt>>>
<<<FILE: c.txt>>>
<<<<<<< SEARCH
old c
=======
new c
>>>>>>> REPLACE
<<<END_FILE: c.txt>>>
<<<FILE: broken.txt>>>
обрыв ответа на полуслове";
    let rep = dry_run(root.path(), text);
    assert_eq!(rep.parse_errors.len(), 1, "{:?}", rep.parse_errors);
    assert!(rep.parse_errors[0].reason.contains("незакрытый"));
    assert_eq!(rep.failed.len(), 1, "c.txt не существует: {:?}", rep.failed);
    let pending = rep.valid_pending.expect("a.txt должен быть подготовлен");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].path, "a.txt");
    assert!(rep.applied.is_empty(), "на диск ничего не пишется");
    assert!(
        !fs::read_to_string(root.path().join("a.txt")).unwrap().contains("new a"),
        "на диск ничего не должно попасть до клика «Применить только валидные»"
    );
}

#[test]
fn dry_run_clean_response_has_no_status() {
    let root = tempdir().unwrap();
    let rep = dry_run(root.path(), "<<<FILE: new.txt>>>\nx\n<<<END_FILE: new.txt>>>");
    assert!(rep.parse_errors.is_empty());
    assert!(rep.status.is_none(), "чистый разбор — применяем сразу: {:?}", rep.status);
    assert_eq!(rep.valid_pending.as_ref().map(Vec::len), Some(1));
}

#[test]
fn dry_run_without_blocks_reports_no_blocks() {
    let root = tempdir().unwrap();
    let rep = dry_run(root.path(), "просто текст без тегов");
    assert!(rep.status.as_deref().unwrap_or_default().contains("нет блоков"));
    assert!(rep.valid_pending.is_none());
}

/// Частичное применение: статус обязан назвать пропущенные битые блоки,
/// иначе частичный результат выглядит как полный успех.
#[test]
fn apply_prepared_keeps_parse_errors_and_names_skipped_blocks() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    let text = "\
<<<FILE: a.txt>>>
A
<<<END_FILE: a.txt>>>
<<<FILE: broken.txt>>>
обрыв";
    let mut rep = dry_run(root.path(), text);
    let pending = rep.valid_pending.take().expect("a.txt подготовлен");
    let after = apply_prepared(root.path(), backup.path(), pending, rep);
    assert_eq!(after.applied, vec!["a.txt".to_string()]);
    assert_eq!(after.parse_errors.len(), 1, "ошибка разбора не затирается записью");
    let status = after.status.as_deref().unwrap_or_default();
    assert!(status.contains("пропущено"), "статус без пропусков: {status}");
    assert_eq!(fs::read_to_string(root.path().join("a.txt")).unwrap(), "A");
}

#[test]
fn report_to_text_contains_paths_and_reasons() {
    let mut rep = PatchReport::default();
    rep.status = Some("на диск ничего не записано".to_string());
    rep.parse_errors.push(PatchError::new(
        Some("app/src/client/App.tsx"),
        "строка 4617: незакрытый блок",
    ));
    rep.failed.push(("c.txt".to_string(), "файл не существует".to_string()));
    let text = rep.to_text();
    assert!(text.contains("на диск ничего не записано"));
    assert!(text.contains("app/src/client/App.tsx: строка 4617: незакрытый блок"));
    assert!(text.contains("✗ c.txt: файл не существует"));
}

// -------------------------------------------------- честный статус и блоки для модели (30.11.26)

/// Баг владельца: 9 файлов записаны, 1 блок не подготовлен — статус НЕ должен
/// говорить «полный откат» (ложь), но обязан назвать пропущенный блок.
#[test]
fn partial_apply_status_is_not_full_rollback() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    make_file(root.path(), "a.txt", "old\n");
    let text = "\
<<<FILE: a.txt>>>
<<<<<<< SEARCH
old
=======
new
>>>>>>> REPLACE
<<<END_FILE: a.txt>>>
<<<FILE: core_rules.md>>>
<<<<<<< SEARCH
нет такой строки
=======
x
>>>>>>> REPLACE
<<<END_FILE: core_rules.md>>>";
    let mut rep = dry_run(root.path(), text);
    assert_eq!(rep.failed.len(), 1, "правка не подготовлена: {:?}", rep.failed);
    let pending = rep.valid_pending.take().expect("a.txt подготовлен");
    let after = apply_prepared(root.path(), backup.path(), pending, rep);
    let status = after.status.as_deref().unwrap_or_default();
    assert!(
        !status.contains("полный откат"),
        "ложный «полный откат» при записанных файлах: {status}"
    );
    assert!(status.contains("применено файлов: 1"), "статус: {status}");
    assert!(status.contains("пропущено"), "статус: {status}");
    assert_eq!(after.applied, vec!["a.txt".to_string()]);
    assert_eq!(fs::read_to_string(root.path().join("a.txt")).unwrap(), "new\n");
}

/// Отчёт несёт исходный текст битого блока: модель чинит один блок, а не весь набор.
#[test]
fn report_carries_failed_block_for_llm() {
    let root = tempdir().unwrap();
    make_file(root.path(), "b.txt", "old b\n");
    let text = "\
<<<FILE: b.txt>>>
<<<<<<< SEARCH
нет такой строки
=======
new b
>>>>>>> REPLACE
<<<END_FILE: b.txt>>>";
    let rep = dry_run(root.path(), text);
    assert_eq!(rep.failed_blocks.len(), 1, "{:?}", rep.failed_blocks);
    assert_eq!(rep.failed_blocks[0].0, "b.txt");
    let block = &rep.failed_blocks[0].1;
    assert!(block.contains("<<<FILE: b.txt>>>"), "блок без открывающего тега: {block}");
    assert!(block.contains("<<<<<<< SEARCH"), "блок без SEARCH: {block}");
    assert!(block.contains("нет такой строки"), "блок без исходного SEARCH: {block}");
    assert!(block.contains("<<<END_FILE: b.txt>>>"), "блок без закрывающего тега: {block}");

    let text_out = rep.to_text();
    assert!(
        text_out.contains("ТОЛЬКО эти блоки"),
        "нет указания пересылать только битые блоки: {text_out}"
    );
    assert!(text_out.contains("<<<FILE: b.txt>>>"), "в отчёте нет блока: {text_out}");
}

/// Полный откат записи: статус честный, но блоки в отчёт НЕ попадают —
/// причина на диске, а не в тексте ответа (пересылка тех же файлов не поможет).
#[test]
fn write_failure_marks_full_rollback_without_block_dump() {
    let root = tempdir().unwrap();
    let backup = tempdir().unwrap();
    // Каталог вместо файла: atomic_write не сможет переименовать.
    fs::create_dir_all(root.path().join("blocker.txt")).unwrap();
    let text = "\
<<<FILE: ok.txt>>>
ok
<<<END_FILE: ok.txt>>>
<<<FILE: blocker.txt>>>
x
<<<END_FILE: blocker.txt>>>";
    let mut rep = dry_run(root.path(), text);
    assert!(rep.failed.is_empty(), "{:?}", rep.failed);
    let pending = rep.valid_pending.take().expect("блоки подготовлены");
    let after = apply_prepared(root.path(), backup.path(), pending, rep);
    let status = after.status.as_deref().unwrap_or_default();
    assert!(status.contains("полный откат"), "статус: {status}");
    assert!(after.failed_blocks.is_empty(), "блоки при отказе записи не нужны: {:?}", after.failed_blocks);
    assert!(after.applied.is_empty(), "запись откачена целиком");
    assert!(!root.path().join("ok.txt").exists(), "ok.txt должен быть откачен");
}

/// Рендер блока: round-trip — parse(render_change(x)) даёт то же изменение.
#[test]
fn render_change_roundtrip() {
    let whole = super::models::FileChange {
        path: "a.txt".to_string(),
        kind: ChangeKind::Whole { content: "line1\nline2".to_string() },
    };
    let parsed = parse(&render_change(&whole));
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.changes, vec![whole]);

    let edits = super::models::FileChange {
        path: "b.txt".to_string(),
        kind: ChangeKind::Edits {
            edits: vec![super::models::Edit {
                search: "old\nold2".to_string(),
                replace: "new\nnew2".to_string(),
            }],
        },
    };
    let parsed = parse(&render_change(&edits));
    assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
    assert_eq!(parsed.changes, vec![edits]);

    let delete = super::models::FileChange {
        path: "c.txt".to_string(),
        kind: ChangeKind::Delete,
    };
    assert_eq!(render_change(&delete), "<<<DELETE_FILE: c.txt>>>");
    let parsed = parse(&render_change(&delete));
    assert_eq!(parsed.changes, vec![delete]);
}
