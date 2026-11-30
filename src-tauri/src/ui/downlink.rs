//! Downlink (чат → проект): поле ответа LLM, двухфазное применение правок
//! (dry-run → запись с бэкапом), «применить только валидные», Undo.
//! Модель отчёта и текст для буфера — SSOT в `agent_core::patch::PatchReport`.

use std::path::{Path, PathBuf};

use tauri_plugin_egui::egui;

use super::style;
use agent_core::patch::{apply_prepared, dry_run, undo_last, LineTone, PatchReport};

/// Папка бэкапа последнего патча (относительно base — папки exe).
const BACKUP_DIR: &str = r"backup\last_patch";

/// Состояние Downlink-части главной вкладки.
pub struct DownlinkState {
    response: String,
    /// Отчёт последнего разбора/применения (показ + кнопки).
    report: Option<PatchReport>,
}

impl DownlinkState {
    pub fn new() -> Self {
        Self { response: String::new(), report: None }
    }

    pub fn draw(&mut self, ui: &mut egui::Ui, root: Option<&Path>, base: &Path) {
        ui.heading("Чат → проект");
        // Поле занимает остаток панели (минус ряд кнопок и место под отчёт):
        // фиксированный desired_rows задавал минимум ВЫСОТЫ панели, и
        // разделитель «отпрыгивал» к минимальной высоте контента.
        let report_space = if self.report.as_ref().is_some_and(PatchReport::has_content) {
            170.0
        } else {
            0.0
        };
        let edit_height = (ui.available_height() - 44.0 - report_space).max(80.0);
        // Поле в скролле с потолком edit_height: multiline TextEdit в egui растёт
        // с контентом без ограничения (высота add_sized — только минимум), большой
        // ответ раздувал панель и уводил кнопку «Применить изменения» за экран.
        let response = egui::ScrollArea::vertical()
            .id_salt("downlink_response_scroll")
            .auto_shrink(false)
            .max_height(edit_height)
            .show(ui, |ui| {
                ui.add_sized(
                    [ui.available_width(), edit_height],
                    egui::TextEdit::multiline(&mut self.response)
                        .hint_text("Вставь ответ LLM с блоками <<<FILE: путь>>>…<<<END_FILE: путь>>>")
                        .font(egui::TextStyle::Monospace)
                        .margin(egui::Margin::same(8))
                        .id_salt("downlink_response"),
                )
            })
            .inner;
        super::text_menu::attach(&response, &self.response);
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            let root_ready = root.is_some();
            // Пустое поле ответа (или из одних пробелов/переводов строк) —
            // кнопка неактивна: клик по пустому даёт бессмысленный отчёт разбора.
            let has_text = !self.response.trim().is_empty();
            if style::accent_button(
                ui,
                "Применить изменения",
                root_ready && has_text,
                style::GREEN,
                style::GREEN_HOVER,
            ) {
                if let Some(root) = root {
                    self.apply(root, base);
                }
            }
            let can_undo = self.report.as_ref().is_some_and(|r| r.can_undo);
            if style::outline_button(ui, "Откатить последний патч", can_undo, style::AMBER) {
                if let Some(root) = root {
                    self.undo(root, base);
                }
            }
            if !root_ready {
                ui.weak("сначала выбери папку проекта справа");
            }
        });
        self.draw_report(ui, root, base);

        // Добивка до конца панели: egui хранит высоту панели ПО КОНТЕНТУ, и
        // если контент короче выделенной высоты хоть на пиксель, панель
        // «сжимается» кадр за кадром (наблюдалось: 340 → 176 по ~13px/кадр,
        // драг съедался самосжатием — «разделитель отпрыгивает»).
        let rest = ui.available_height();
        if rest > 0.0 {
            ui.add_space(rest);
        }
    }

    fn draw_report(&mut self, ui: &mut egui::Ui, root: Option<&Path>, base: &Path) {
        let Some(rep) = &self.report else { return };
        if !rep.has_content() {
            return;
        }
        ui.separator();
        // Отчёт в скролле с потолком высоты: длинный отчёт не должен задавать
        // минимальную высоту панели (иначе разделитель «отпрыгивает»).
        let mut apply_valid = false;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .max_height(150.0)
            .show(ui, |ui| {
                // Копирование отчёта: без него ошибку нельзя перенести в чат
                // LLM (жалоба владельца 27.11.26). Текст — из SSOT-форматтера.
                if style::outline_button(ui, "Копировать отчёт", true, style::BLUE) {
                    let text = rep.to_text();
                    match crate::clipboard::copy_text(&text) {
                        Ok(()) => log::info!(
                            "downlink: отчёт скопирован в буфер ({} симв.)",
                            text.chars().count()
                        ),
                        Err(e) => log::error!("downlink: отчёт не скопирован: {e}"),
                    }
                }
                // Построчно по SSOT-тонам: «✓ применено» зелёное, ошибки красные —
                // один цвет на весь отчёт красил успех красным (жалоба 27.11.26).
                // Статус приходит первой строкой из `lines()` — отдельно не дублируем.
                for line in rep.lines() {
                    let mut rich = egui::RichText::new(&line.text);
                    rich = match line.tone {
                        LineTone::Success => rich.color(egui::Color32::LIGHT_GREEN),
                        LineTone::Danger => rich.color(egui::Color32::LIGHT_RED),
                        LineTone::Warning => rich.color(egui::Color32::YELLOW),
                        LineTone::Muted => rich.weak(),
                        LineTone::Normal => rich,
                    };
                    ui.label(rich);
                }

                // «Применить только валидные»: готовые prepared-изменения ждут кнопки.
                if rep.valid_pending.is_some() {
                    ui.add_space(4.0);
                    if ui.button("Применить только валидные").clicked() {
                        apply_valid = true;
                    }
                }
            });
        if apply_valid {
            if let Some(root) = root {
                self.apply_valid_only(root, base);
            }
        }
    }

    /// Полный цикл: разбор → dry-run всех изменений → запись. Чистый разбор
    /// пишет сразу; при ошибках на диск не пишется ничего — валидные ждут
    /// решения владельца (кнопка «Применить только валидные»).
    fn apply(&mut self, root: &Path, base: &Path) {
        let mut rep = dry_run(root, &self.response);
        if rep.valid_pending.is_some() && rep.status.is_none() {
            // Чистый разбор: применяем сразу все блоки.
            let prepared = rep.valid_pending.take().unwrap_or_default();
            rep = apply_prepared(root, &backup_root(base), prepared, rep);
        }
        self.report = Some(rep);
    }

    fn apply_valid_only(&mut self, root: &Path, base: &Path) {
        let Some(rep) = self.report.as_mut() else { return };
        let Some(prepared) = rep.valid_pending.take() else { return };
        let ctx = PatchReport {
            parse_errors: std::mem::take(&mut rep.parse_errors),
            parse_warnings: std::mem::take(&mut rep.parse_warnings),
            applied: Vec::new(),
            failed: std::mem::take(&mut rep.failed),
            failed_blocks: std::mem::take(&mut rep.failed_blocks),
            backed_up: 0,
            valid_pending: None,
            can_undo: false,
            status: None,
        };
        self.report = Some(apply_prepared(root, &backup_root(base), prepared, ctx));
    }

    fn undo(&mut self, root: &Path, base: &Path) {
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

fn backup_root(base: &Path) -> PathBuf {
    base.join(BACKUP_DIR)
}
