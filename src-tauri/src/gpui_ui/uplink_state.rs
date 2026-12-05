//! Uplink (проект → чат) — стейт GPUI-«Главной» (PRP 14.11.26 шаг 3): папка
//! проекта, скан, отметки файлов, токены, опции промпта, сборка и копирование
//! в буфер. Логика перенесена 1:1 из `ui/uplink.rs` (egui); рендер —
//! `main_view.rs`, данные дерева — `tree_items.rs`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use agent_core::tree::prompt::{
    pack, InstructionSlot, PackRequest, StructureMode, CHANGES_FILE, PLAN_FILE,
};
use agent_core::tree::scanner::{FileEntry, FileStatus, ScanOutput};
use agent_core::tree::tokens::{spaced, Counter};

use super::draft_state::DraftState;
use crate::clipboard;
use crate::ui::uplink_text::{normalize_ai_path, truncate_for_status};
use crate::worker::Command;

/// Состояние uplink-части главной вкладки GPUI.
pub struct UplinkState {
    root: Option<PathBuf>,
    scan: Option<ScanOutput>,
    checked: HashSet<String>,
    /// Раскрытые папки (rel с `/` на конце): раскрытие ведём СВОИМ стейтом
    /// (библиотечный toggle_expand приватен; клики — li.on_click в main_view
    /// + синхронизация TreeEvent в root_view).
    pub expanded: HashSet<String>,
    tokens: HashMap<String, usize>,
    pub structure_checked: bool,
    /// true — структура по всем файлам, false — только по отмеченным.
    pub structure_all: bool,
    /// Слот инструкции выдачи изменений (внешний md рядом с exe).
    pub changes: InstructionSlot,
    /// Слот инструкции режима плана (выключен по умолчанию — режим ситуативный).
    pub plan: InstructionSlot,
    /// Выключен — отмеченные файлы не входят в промпт; галочки дерева не снимаются.
    pub include_selected: bool,
    /// Счётчик токенов (из настроек): каким словарём посчитаны числа в дереве.
    counter: Counter,
    status: Option<String>,
}

impl UplinkState {
    pub fn new() -> Self {
        Self {
            root: None,
            scan: None,
            checked: HashSet::new(),
            expanded: HashSet::new(),
            tokens: HashMap::new(),
            structure_checked: true,
            structure_all: false,
            changes: InstructionSlot::new(true),
            plan: InstructionSlot::new(false),
            include_selected: true,
            counter: Counter::default(),
            status: None,
        }
    }

    /// Сменить счётчик (настройки): числа другого словаря невалидны — чистим,
    /// пересчёт — кнопкой «Посчитать токены» (паритет egui set_counter).
    pub fn set_counter(&mut self, counter: Counter) {
        if self.counter == counter {
            return;
        }
        self.counter = counter;
        self.tokens.clear();
        self.status = Some(format!(
            "счётчик — {}; нажми «Посчитать токены», чтобы пересчитать",
            counter.label()
        ));
    }

    /// Текущая папка проекта (для Downlink: применяем правки к ней же).
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Скан завершён (активность AI-подбора в черновике).
    pub fn scan_ready(&self) -> bool {
        self.scan.is_some()
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Данные для снапшота строк дерева (tree_items::build_rows).
    pub fn scan(&self) -> Option<&ScanOutput> {
        self.scan.as_ref()
    }

    pub fn checked(&self) -> &HashSet<String> {
        &self.checked
    }

    pub fn tokens(&self) -> &HashMap<String, usize> {
        &self.tokens
    }

    /// Открыть папку: сброс стейта, запрос скана, сохранение в конфиг.
    pub fn open_root(&mut self, root: &Path, base: &Path, tx: &Sender<Command>) {
        self.root = Some(root.to_path_buf());
        self.scan = None;
        self.checked.clear();
        self.expanded.clear(); // новый проект — дерево свёрнуто
        self.tokens.clear();
        self.status = Some(format!("сканирую {}…", root.display()));
        if let Err(e) = tx.send(Command::Scan {
            root: root.to_path_buf(),
        }) {
            log::error!("команда скана не отправлена: {e}");
            self.status = Some("скан не запустился (воркер мёртв?) — см. лог".to_string());
        }
        let dir = root.display().to_string();
        let mut cfg = agent_core::config::load(base);
        if cfg.last_project_dir.as_deref() != Some(dir.as_str()) {
            cfg.last_project_dir = Some(dir);
            if let Err(e) = agent_core::config::save(base, &cfg) {
                log::error!("конфиг не сохранён: {e}");
            }
        }
    }

    /// Событие воркера: скан готов. Устаревшие сканы (другая папка) игнорируем.
    /// Отмечаются все валидные файлы (паритет со старой версией).
    pub fn on_scanned(&mut self, root: &Path, out: ScanOutput) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        for f in &out.files {
            if matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault) {
                self.checked.insert(f.rel_path.clone());
            }
        }
        self.scan = Some(out);
        self.status = None;
    }

    /// Раскрыть/свернуть папку (rel с `/` на конце). Журнал — проверка, что
    /// клики по строкам дерева доходят до стейта.
    pub fn toggle_expanded(&mut self, rel: &str) {
        if self.expanded.remove(rel) {
            log::info!("дерево: свёрнуто {rel}");
        } else {
            self.expanded.insert(rel.to_string());
            log::info!("дерево: раскрыто {rel}");
        }
    }

    /// Сет раскрытых папок (tree_items::build_rows / build_tree_items).
    pub fn expanded(&self) -> &HashSet<String> {
        &self.expanded
    }

    /// Событие воркера: токены одного файла посчитаны.
    pub fn on_tokens(&mut self, root: &Path, rel: &str, count: Option<usize>, counter: Counter) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        // Число чужого счётчика (режим переключили, пока воркер считал) —
        // отбрасываем: в дереве не смешиваются числа разных словарей.
        if counter != self.counter {
            return;
        }
        match count {
            Some(c) => {
                self.tokens.insert(rel.to_string(), c);
            }
            None => {
                self.tokens.remove(rel);
            }
        }
    }

    /// Событие воркера: промежуточный статус AI-подбора (в строку статуса).
    pub fn on_ai_status(&mut self, root: &Path, msg: &str) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        self.status = Some(msg.to_string());
    }

    /// Событие воркера: AI-подбор не удался (текст уже в логе воркером).
    pub fn on_ai_failed(&mut self, root: &Path, msg: &str) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        self.status = Some(format!("⚠ {msg}"));
    }

    /// Событие воркера: AI-подбор готов. Ручные галочки НЕ снимаются —
    /// только дополняются (требование 3 PRP); пути вне скана (галлюцинации
    /// модели) — в лог, в выбор не попадают.
    pub fn on_ai_picked(&mut self, root: &Path, selected: &[String], reasoning: &str) {
        if self.root.as_deref() != Some(root) {
            return;
        }
        // Своё множество валидных путей (заимствование scan живёт до конца
        // чтения — дальше только мутация checked).
        let selectable: HashSet<String> = match &self.scan {
            Some(scan) => scan
                .files
                .iter()
                .filter(|f| matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault))
                .map(|f| f.rel_path.clone())
                .collect(),
            None => HashSet::new(),
        };
        let mut added = 0usize;
        let mut skipped: Vec<String> = Vec::new();
        for raw in selected {
            let rel = normalize_ai_path(raw);
            if rel.is_empty() {
                continue;
            }
            if selectable.contains(&rel) {
                if self.checked.insert(rel) {
                    added += 1;
                }
            } else {
                skipped.push(raw.clone());
            }
        }
        log::info!(
            "ai-pick: отмечено {} из {} предложенных (ручные не тронуты); вне скана: {:?}",
            added,
            selected.len(),
            skipped
        );
        let n = selected.len();
        self.status = Some(if n == 0 {
            format!(
                "ИИ не выбрал файлов: {}",
                truncate_for_status(reasoning, 160)
            )
        } else if added == 0 {
            format!("ИИ подтвердил уже отмеченные ({n})")
        } else {
            format!(
                "ИИ отметил {added} из {n}: {}",
                truncate_for_status(reasoning, 160)
            )
        });
    }

    /// Относительные пути selectable-файлов (Ok | ExcludedByDefault) — источник
    /// истинности для тулов AI-подбора: find_files ищет по этому списку,
    /// оркестратор отсекает галлюцинации модели. Скан не готов — пустой.
    pub fn selectable_relative_paths(&self) -> Vec<String> {
        match &self.scan {
            Some(scan) => scan
                .files
                .iter()
                .filter(|f| matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault))
                .map(|f| f.rel_path.clone())
                .collect(),
            None => Vec::new(),
        }
    }

    /// Отметить/снять один файл (только selectable — проверка по скану).
    pub fn set_file_checked(&mut self, rel: &str, add: bool) {
        if self.is_selectable(rel) {
            if add {
                self.checked.insert(rel.to_string());
            } else {
                self.checked.remove(rel);
            }
        }
    }

    /// Каскад папки: отметить/снять все selectable-файлы под префиксом.
    pub fn set_dir_checked(&mut self, prefix: &str, add: bool) {
        let Some(scan) = &self.scan else { return };
        for f in &scan.files {
            if f.rel_path.starts_with(prefix)
                && matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault)
            {
                if add {
                    self.checked.insert(f.rel_path.clone());
                } else {
                    self.checked.remove(&f.rel_path);
                }
            }
        }
    }

    /// Отметить всё / снять всё (только selectable; паритет с egui check_all).
    pub fn check_all(&mut self, add: bool) {
        let Some(scan) = &self.scan else { return };
        for f in &scan.files {
            if matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault) {
                if add {
                    self.checked.insert(f.rel_path.clone());
                } else {
                    self.checked.remove(&f.rel_path);
                }
            }
        }
    }

    /// Запросить пересчёт токенов всех отмеченных файлов.
    pub fn request_tokens(&mut self, tx: &Sender<Command>) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let counter = self.counter;
        for rel in &self.checked {
            if let Err(e) = tx.send(Command::Tokens {
                root: root.clone(),
                rel: rel.clone(),
                counter,
            }) {
                log::error!("запрос токенов не отправлен: {e}");
            }
        }
    }

    /// Строка «Выделено токенов: … (+N не посчитано)» для тулбара.
    pub fn total_tokens_text(&self) -> String {
        let total: usize = self.checked.iter().filter_map(|r| self.tokens.get(r)).sum();
        let counted = self
            .checked
            .iter()
            .filter(|r| self.tokens.contains_key(*r))
            .count();
        let missing = self.checked.len().saturating_sub(counted);
        // Сумма выделения — без порога, как в старой версии
        // (treeview_logic.py update_selected_tokens_display): порог касается
        // только отображения отдельных файлов в дереве.
        let mut text = format!("Выделено токенов: {}", spaced(total));
        if missing > 0 {
            text.push_str(&format!(" (+{missing} не посчитано)"));
        }
        // Подпись счётчика: числа в дереве без неё не отличить от другого словаря.
        text.push_str(&format!(" · {}", self.counter.name()));
        text
    }

    fn is_selectable(&self, rel: &str) -> bool {
        match &self.scan {
            Some(scan) => scan.files.iter().any(|f| {
                f.rel_path == rel
                    && matches!(f.status, FileStatus::Ok | FileStatus::ExcludedByDefault)
            }),
            None => false,
        }
    }

    /// Собрать промпт (проект-часть: инструкция → структура → файлы;
    /// черновик-часть: текст по «Промпт» + вложения) и скопировать в буфер.
    /// Единая кнопка копирования (паритет с egui copy_prompt).
    pub fn copy_prompt(&mut self, base: &Path, draft: &DraftState) {
        // Инструкции и черновик копируются и без отсканированной папки: без скана
        // невозможна только проект-часть (структура/файлы) — это не ошибка.
        // Мастер-чекбокс выключен — файлы исключаются из копии, галочки дерева не трогаются.
        let selected: Vec<FileEntry> = match (self.root.as_ref(), self.scan.as_ref()) {
            (Some(_), Some(scan)) if self.include_selected => scan
                .files
                .iter()
                .filter(|f| self.checked.contains(&f.rel_path))
                .cloned()
                .collect(),
            _ => Vec::new(),
        };

        // Режим структуры: без корня структура невозможна (пустой Path сканировал
        // бы cwd), поэтому при root=None принудительно None.
        let structure = match (
            self.root.as_ref(),
            self.structure_checked,
            self.structure_all,
        ) {
            (Some(_), true, true) => StructureMode::All,
            (Some(_), true, false) => StructureMode::Selected,
            _ => StructureMode::None,
        };
        // Для режима Selected структура строится по ОТМЕЧЕННЫМ путям, даже если
        // мастер-чекбокс исключил их содержимое из текста (прежнее поведение).
        let structure_paths: Vec<String> = if structure == StructureMode::Selected {
            self.checked.iter().cloned().collect()
        } else {
            Vec::new()
        };

        // Инструкции в порядке UI: выдача изменений, затем режим плана.
        let mut instructions: Vec<String> = Vec::new();
        for (slot, file, label) in [
            (&mut self.changes, CHANGES_FILE, "изменений"),
            (&mut self.plan, PLAN_FILE, "плана"),
        ] {
            if !slot.checked {
                continue;
            }
            if slot.text().is_none() {
                slot.refresh(base, file);
            }
            match slot.text().map(str::to_string) {
                Some(text) => instructions.push(text),
                None => {
                    self.status =
                        Some(format!("инструкция {label} не прочитана (см. ошибку выше)"));
                    return;
                }
            }
        }

        if self.scan.is_none() {
            log::warn!(
                "копия: папка не отсканирована — проект-часть (структура/файлы) не включена"
            );
        }
        // Пустая заглушка root безопасна: при пустом selected чтений файлов нет.
        let empty_root = PathBuf::new();
        let project = pack(&PackRequest {
            root: self.root.as_deref().unwrap_or(&empty_root),
            selected: &selected,
            structure,
            structure_paths: if structure == StructureMode::Selected {
                Some(&structure_paths)
            } else {
                None
            },
            instructions: &instructions,
        });
        for w in &project.warnings {
            log::warn!("промпт: {w}");
        }
        let draft_parts = match draft.text_parts() {
            Ok(parts) => parts,
            Err(e) => {
                log::error!("копия: черновик: {e}");
                self.status = Some(e);
                return;
            }
        };
        let draft_text = draft_parts.join("\n\n");
        log::info!(
            "копия: проект {} симв. (файлов {}/{}), черновик {} симв.",
            project.text.len(),
            project.file_count,
            selected.len(),
            draft_text.len()
        );
        let mut text = project.text;
        if !draft_text.is_empty() {
            if !text.trim().is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&draft_text);
        }
        if text.trim().is_empty() {
            let msg = "нечего копировать — нет ни одного включённого блока".to_string();
            log::warn!("копия: {msg}");
            self.status = Some(msg);
            return;
        }
        // Буфер: md-файл + текст одновременно (Ctrl+V в чате прикрепит файл,
        // в обычном поле вставится текст).
        let stem = clipboard::prompt_stem(self.root.as_deref());
        match clipboard::copy_markdown_file(base, &stem, &text) {
            Ok(path) => {
                let mut msg = format!(
                    "скопировано: {} файлов, {} символов → {} (файл + текст в буфере)",
                    project.file_count,
                    text.len(),
                    path.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                );
                if self.include_selected && self.checked.is_empty() {
                    msg.push_str("; файлы проекта: ни один не отмечен");
                }
                if self.scan.is_none() {
                    msg.push_str("; проект-часть пропущена (папка не отсканирована)");
                }
                log::info!("промпт: {msg}");
                self.status = Some(msg);
            }
            Err(e) => {
                log::error!("промпт: {e}");
                self.status = Some(e);
            }
        }
    }
}

#[cfg(test)]
mod tests;
