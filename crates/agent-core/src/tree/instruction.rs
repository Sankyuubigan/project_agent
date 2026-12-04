//! Инструкции промпта: внешние md-файлы рядом с exe (`doc/*.md`).
//!
//! Host-специфика: крейт `context-pack-tools` принимает уже прочитанный текст,
//! а поиск файла от папки exe и состояние чекбокса живут здесь.

use std::fs;
use std::path::{Path, PathBuf};

/// Файл инструкции выдачи изменений (внешний md рядом с exe, требование владельца).
pub const CHANGES_FILE: &str = "markdown_changes.md";

/// Файл инструкции режима плана (внешний md рядом с exe, требование владельца).
pub const PLAN_FILE: &str = "markdown_plan.md";

/// Одна инструкция промпта: состояние чекбокса + прочитанный текст.
/// Логика чтения md рядом с exe общая для всех инструкций — SSOT для
/// egui- и GPUI-фронтов (прежде дублировалась в обоих).
pub struct InstructionSlot {
    /// Инструкция включена чекбоксом в UI.
    pub checked: bool,
    text: Option<String>,
    error: Option<String>,
}

impl InstructionSlot {
    pub fn new(checked: bool) -> Self {
        Self {
            checked,
            text: None,
            error: None,
        }
    }

    /// Включили чекбокс — (пере)читать md с диска. Ошибка видима, не молчит.
    pub fn refresh(&mut self, base: &Path, file: &str) {
        let result = find_instruction_path(base, file)
            .ok_or_else(|| format!("doc/{file} не найден рядом с exe (и выше по папкам)"))
            .and_then(|p| load_instruction(&p).map(|text| (text, p)));
        match result {
            Ok((text, path)) => {
                log::info!("инструкция {file}: {}", path.display());
                self.text = Some(text);
                self.error = None;
            }
            Err(e) => {
                log::warn!("инструкция {file}: {e}");
                self.text = None;
                self.error = Some(e);
            }
        }
    }

    /// Прочитанный текст (для сборки промпта); `None` — надо лениво дочитать.
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// Строка-подсказка под чекбоксом: `Some((текст, это_ошибка))`.
    pub fn hint(&self, label: &str) -> Option<(String, bool)> {
        match &self.error {
            Some(err) => Some((err.clone(), true)),
            None => self
                .text
                .as_ref()
                .map(|t| (format!("{label}: {} символов", t.len()), false)),
        }
    }
}

/// Загрузить текст инструкции из внешнего md-файла.
/// Файл не найден/пуст → `Err` с объяснением (никакого молчания).
pub fn load_instruction(path: &Path) -> Result<String, String> {
    if !path.is_file() {
        return Err(format!(
            "файл инструкции не найден: {} (должен лежать рядом с exe)",
            path.display()
        ));
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if text.trim().is_empty() {
        return Err(format!("файл инструкции пуст: {}", path.display()));
    }
    Ok(text)
}

/// Путь инструкции от папки exe: `<exe_dir>/doc/<method_file>`.
pub fn instruction_path(exe_dir: &Path, method_file: &str) -> PathBuf {
    exe_dir.join("doc").join(method_file)
}

/// Найти `doc/<method_file>` рядом с exe; в dev-запуске exe лежит глубже
/// (`target/debug`) — поднимаемся максимум на 4 уровня вверх. Release-установка
/// находит файл на первом шаге.
pub fn find_instruction_path(exe_dir: &Path, method_file: &str) -> Option<PathBuf> {
    let mut dir = exe_dir.to_path_buf();
    for _ in 0..5 {
        let cand = dir.join("doc").join(method_file);
        if cand.is_file() {
            return Some(cand);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}
