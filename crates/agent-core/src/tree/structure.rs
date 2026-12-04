//! Фасад структуры проекта: реализация — `context-pack-tools` (SSOT).
//!
//! `<file_map>` + имя корня + дерево строятся в `tools/context-pack-tools`;
//! здесь только реэкспорт для импортов `agent_core::tree::structure::*`.

pub use context_pack_tools::structure::{generate_all, generate_selected};
