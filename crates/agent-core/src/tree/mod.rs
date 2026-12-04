//! Дерево проекта (Шаг 3 PRP): сканер, токены, текст структуры, сборщик промпта.
//! Реализация сканера/структуры/сборки — в `context-pack-tools` (SSOT);
//! здесь фасады и host-специфика (инструкции рядом с exe, токены).

pub mod instruction;
pub mod prompt;
pub mod repomap;
pub mod scanner;
pub mod structure;
pub mod tokens;

#[cfg(test)]
mod tests;
