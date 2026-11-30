//! Downlink (чат → проект) — стейт GPUI-«Главной» (PRP 14.11.26 шаг 3):
//! ответ LLM, двухфазное применение правок (dry-run → запись с бэкапом),
//! «применить только валидные», Undo. Логика 1:1 из `ui/downlink.rs` (egui),
//! но parse/prepare/apply выполняются в ФОНОВОЙ задаче gpui (PRP-требование):
//! `compute_report`/`apply_valid_report` — статические функции без `self`,
//! результат доставляется через `WeakEntity::update`; рендер — `side_cards.rs`.
//! Модель отчёта и текстовый формат — SSOT в `agent_core::patch::PatchReport`.

use std::path::{Path, PathBuf};

use agent_core::patch::{apply_prepared, dry_run, undo_last, PatchReport};

/// Папка бэкапа последнего патча (относительно base — папки exe).
const BACKUP_DIR: &str = r"backup\last_patch";

fn backup_root(base: &Path) -> PathBuf {
    base.join(BACKUP_DIR)
}

/// Состояние downlink-части главной вкладки GPUI.
pub struct DownlinkState {
    /// Текст ответа LLM (синхронизируется подпиской InputEvent::Change).
    pub response: String,
    /// Отчёт последнего разбора/применения (показ + кнопки).
    report: Option<PatchReport>,
    /// Идёт фоновое применение (кнопка «Применить» задизейблена).
    pub applying: bool,
}

impl DownlinkState {
    pub fn new() -> Self {
        Self { response: String::new(), report: None, applying: false }
    }

    /// Кнопка «Применить» активна: есть непустой текст.
    pub fn can_apply(&self) -> bool {
        !self.response.trim().is_empty()
    }

    pub fn report(&self) -> Option<&PatchReport> {
        self.report.as_ref()
    }

    /// Отчёт готов (из фоновой задачи): заменить и снять флаг «применяю…».
    pub fn set_report(&mut self, report: PatchReport) {
        self.applying = false;
        self.report = Some(report);
    }

    /// Забрать отложенные валидные изменения (клик «Применить только валидные»)
    /// вместе с отчётом-контекстом: ошибки разбора/подготовки не должны
    /// потеряться после записи (иначе причина пропуска блока исчезнет).
    /// `valid_pending` снимается — кнопка пропадает, повторный клик невозможен.
    pub fn take_valid_pending(
        &mut self,
    ) -> Option<(Vec<agent_core::patch::PreparedChange>, PatchReport)> {
        let rep = self.report.as_mut()?;
        let prepared = rep.valid_pending.take()?;
        let ctx = PatchReport {
            parse_errors: rep.parse_errors.clone(),
            parse_warnings: std::mem::take(&mut rep.parse_warnings),
            applied: Vec::new(),
            failed: std::mem::take(&mut rep.failed),
            failed_blocks: std::mem::take(&mut rep.failed_blocks),
            backed_up: 0,
            valid_pending: None,
            can_undo: false,
            status: None,
        };
        Some((prepared, ctx))
    }

    /// Фаза 1 в фоновой задаче: разбор + подготовка всех валидных блоков.
    /// Чистый разбор сразу пишет на диск (обычный путь «всё или ничего»);
    /// при ошибках на диск не пишется ничего — валидные ждут клика владельца.
    pub fn compute_report(root: &Path, base: &Path, text: &str) -> PatchReport {
        let mut rep = dry_run(root, text);
        match (rep.valid_pending.is_some(), rep.status.is_some()) {
            // Есть валидные блоки и есть проблемы — ждём «Применить только валидные».
            (true, true) => rep,
            // Чистый разбор: применяем сразу все блоки (содержимое не копируем —
            // забираем из отчёта, чтобы не дублировать файлы в памяти).
            (true, false) => {
                let prepared = rep.valid_pending.take().unwrap_or_default();
                Self::apply_valid_report(root, base, prepared, rep)
            }
            // Валидных нет (только ошибки) либо нет блоков вообще.
            (false, _) => rep,
        }
    }

    /// Фаза 2: запись (внутри — бэкап и полный откат при ошибке записи).
    /// Без self — тоже для фоновой задачи.
    pub fn apply_valid_report(
        root: &Path,
        base: &Path,
        prepared: Vec<agent_core::patch::PreparedChange>,
        ctx: PatchReport,
    ) -> PatchReport {
        apply_prepared(root, &backup_root(base), prepared, ctx)
    }

    /// Откат последнего патча (быстрая операция — выполняется в обработчике
    /// клика, как в egui).
    pub fn undo(&mut self, root: &Path, base: &Path) {
        match undo_last(root, &backup_root(base)) {
            Ok(n) => {
                log::info!("откат: восстановлено файлов {n}");
                if let Some(rep) = self.report.as_mut() {
                    rep.can_undo = false;
                    rep.status = Some(format!("откат выполнен: восстановлено файлов {n}"));
                }
            }
            Err(e) => {
                log::error!("откат: {e}");
                if let Some(rep) = self.report.as_mut() {
                    rep.status = Some(format!("откат не выполнен: {e}"));
                }
            }
        }
    }
}
