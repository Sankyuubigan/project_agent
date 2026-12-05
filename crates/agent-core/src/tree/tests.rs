//! Юнит-тесты host-части дерева: инструкции рядом с exe + токены.
//!
//! Сканер, структура и сборка промпта тестируются в `context-pack-tools`
//! (SSOT); здесь остаётся то, что принадлежит VibeBridge.

use std::fs;
use std::path::Path;

use tempfile::tempdir;

use super::prompt::{instruction_path, load_instruction, InstructionSlot, CHANGES_FILE, PLAN_FILE};

#[test]
fn instruction_missing_file_is_error() {
    let root = tempdir().unwrap();
    let err = load_instruction(&root.path().join("doc/nope.md")).unwrap_err();
    assert!(err.contains("не найден"), "{err}");
}

#[test]
fn instruction_path_from_exe_dir() {
    assert_eq!(
        instruction_path(Path::new("C:/app"), CHANGES_FILE),
        Path::new("C:/app/doc/markdown_changes.md")
    );
    assert_eq!(
        instruction_path(Path::new("C:/app"), PLAN_FILE),
        Path::new("C:/app/doc/markdown_plan.md")
    );
}

#[test]
fn instruction_slot_missing_file_is_visible_error() {
    let root = tempdir().unwrap();
    let mut slot = InstructionSlot::new(true);
    slot.refresh(root.path(), "nope.md");
    assert!(slot.text().is_none());
    let (hint, is_error) = slot.hint("инструкция").expect("ошибка видима в хинте");
    assert!(is_error);
    assert!(hint.contains("не найден"), "{hint}");
}

#[test]
fn instruction_slot_loads_doc_file() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("doc")).unwrap();
    fs::write(root.path().join("doc/x.md"), "ТЕКСТ").unwrap();
    let mut slot = InstructionSlot::new(false);
    slot.refresh(root.path(), "x.md");
    assert_eq!(slot.text(), Some("ТЕКСТ"));
    let (hint, is_error) = slot.hint("инструкция").expect("хинт размера");
    assert!(!is_error);
    assert!(hint.contains("символов"), "{hint}");
}

#[test]
fn token_cache_counts_text_and_file() {
    use super::tokens::{token_cache, Counter};

    let root = tempdir().unwrap();
    let path = root.path().join("t.txt");
    // Смесь кода и русского: счётчики эталонно расходятся (Gemma 22 / o200k 21).
    let text = "fn main() { println!(\"hello\"); }\nСодержимое выбранных файлов: Привет, мир!";
    fs::write(&path, text).unwrap();

    let cache = token_cache();
    let first = cache
        .count_file(&path, Counter::Gemma)
        .unwrap()
        .expect("файл маленький — токены есть");
    assert_eq!(first, 22);
    // Повторный вызов идёт по кэшу (mtime/size не менялись).
    let second = cache.count_file(&path, Counter::Gemma).unwrap().unwrap();
    assert_eq!(first, second);

    let text_tokens = cache.count_text(text, Counter::Gemma).unwrap();
    assert_eq!(text_tokens, first);

    // Второй счётчик по тому же неизменённому файлу — свой кэш-слот.
    let o200k = cache.count_file(&path, Counter::O200k).unwrap().unwrap();
    assert_eq!(o200k, 21);
    // Кэш одного счётчика не подменяет другой.
    assert_eq!(
        cache.count_file(&path, Counter::Gemma).unwrap().unwrap(),
        first
    );
}
