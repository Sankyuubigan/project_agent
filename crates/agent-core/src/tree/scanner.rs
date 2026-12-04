//! Фасад сканера дерева: реализация — `context-pack-tools` (SSOT).
//!
//! Правила обхода (`ignore`-каскад, глобальные игноры, статусы) существуют
//! ровно в одном месте — `tools/context-pack-tools/src/scan.rs`. Здесь только
//! реэкспорт, чтобы импорты `agent_core::tree::scanner::*` не менялись.

pub use context_pack_tools::scan::*;
