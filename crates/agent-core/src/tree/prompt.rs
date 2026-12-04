//! Фасад сборщика промпта: реализация — `context-pack-tools` (SSOT).
//!
//! Здесь остаются только реэкспорты, чтобы импорты UI (`agent_core::tree::prompt::*`)
//! не менялись: `build_prompt`/`pack` и типы живут в крейте, а `InstructionSlot`
//! и чтение `doc/*.md` — host-специфика (`tree/instruction.rs`).
//!
//! Формат v2: `<<<FILE: путь>>> … <<<END_FILE: путь>>>`, путь в закрывающем теге.
//! Инструкции — внешние md рядом с exe (выдача изменений + режим плана).

pub use context_pack_tools::pack::{
    build_prompt, pack, PackRequest, PackResult, PromptResult, StructureMode,
};

pub use super::instruction::{
    find_instruction_path, instruction_path, load_instruction, InstructionSlot, CHANGES_FILE,
    PLAN_FILE,
};
