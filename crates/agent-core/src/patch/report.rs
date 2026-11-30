//! Отчёт разбора/применения патча — единая модель и текстовый формат.
//!
//! SSOT для обоих UI-движков (gpui и egui): структура отчёта и текст для
//! буфера обмена живут здесь, поэтому отчёт выглядит и копируется одинаково.
//! `dry_run` — общий цикл «разбор → подготовка валидных блоков»: ошибки
//! разбора НЕ блокируют подготовку остальных блоков (решение владельца
//! 27.11.26: 23 рабочих блока должны применяться, даже если 1 битый).
//! На диск при этом ничего не пишется — запись только по явному клику
//! «Применить только валидные».

use std::path::Path;

use super::applier::{apply, prepare};
use super::models::{ApplyReport, PatchError, PreparedChange};
use super::parser::{parse, render_change};

/// Статус, когда dry-run нашёл проблемы: запись не выполнялась.
const NOTHING_WRITTEN: &str = "на диск ничего не записано";
/// Статус, когда в ответе вообще нет блоков изменений.
const NO_BLOCKS: &str = "в ответе нет блоков изменений (<<<FILE: …>>> или <<<DELETE_FILE: …>>>)";

/// Результат разбора/применения для показа в UI и копирования.
#[derive(Debug, Default)]
pub struct PatchReport {
    /// Ошибки разбора (блоки, которые нельзя применить).
    pub parse_errors: Vec<PatchError>,
    /// Предупреждения разбора (голый END_FILE, пустой блок и т.п.).
    pub parse_warnings: Vec<String>,
    /// Относительные пути успешно записанных файлов.
    pub applied: Vec<String>,
    /// Ошибки подготовки/записи: путь и причина.
    pub failed: Vec<(String, String)>,
    /// Битые блоки (путь + обратный рендер `<<<FILE: …>>>`): их модель должна
    /// переслать исправленными, не пересылая весь набор заново (30.11.26).
    pub failed_blocks: Vec<(String, String)>,
    /// Сколько файлов попало в бэкап (Undo вернёт всё).
    pub backed_up: usize,
    /// Валидные подготовленные изменения (кнопка «применить только валидные»).
    pub valid_pending: Option<Vec<PreparedChange>>,
    pub can_undo: bool,
    pub status: Option<String>,
}

/// Важность строки отчёта — задаёт цвет в обоих UI (SSOT раскраски).
///
/// Один цвет на весь отчёт красил бы «✓ применено» красным (жалоба владельца
/// 27.11.26), поэтому цвет выбирается построчно, а не для блока целиком.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineTone {
    /// Обычный текст (статус, счётчики).
    Normal,
    /// Успех: применённые файлы (зелёный).
    Success,
    /// Ошибка: ошибки разбора, ошибки подготовки/записи (красный).
    Danger,
    /// Предупреждение (жёлтый).
    Warning,
    /// Второстепенное: бэкап, подсказки (приглушённый).
    Muted,
}

impl LineTone {
    /// CSS-подобный маркер для лога/отладки (не для UI).
    pub fn as_str(self) -> &'static str {
        match self {
            LineTone::Normal => "normal",
            LineTone::Success => "success",
            LineTone::Danger => "danger",
            LineTone::Warning => "warning",
            LineTone::Muted => "muted",
        }
    }
}

/// Строка отчёта с уровнем важности — единый источник и текста, и цвета.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    pub tone: LineTone,
    pub text: String,
}

impl ReportLine {
    pub fn new(tone: LineTone, text: impl Into<String>) -> Self {
        Self { tone, text: text.into() }
    }
}

impl PatchReport {
    /// Есть ли что показывать (общее условие раннего выхода обоих UI).
    pub fn has_content(&self) -> bool {
        !self.parse_errors.is_empty()
            || !self.parse_warnings.is_empty()
            || !self.applied.is_empty()
            || !self.failed.is_empty()
            || !self.failed_blocks.is_empty()
            || self.valid_pending.is_some()
            || self.status.is_some()
    }

    /// Строки отчёта с важностью — рендер обоих UI идёт по этому списку,
    /// поэтому раскраска не может разойтись между gpui и egui.
    pub fn lines(&self) -> Vec<ReportLine> {
        let mut out: Vec<ReportLine> = Vec::new();
        if let Some(status) = &self.status {
            out.push(ReportLine::new(LineTone::Normal, status.clone()));
        }
        if !self.parse_errors.is_empty() {
            out.push(ReportLine::new(
                LineTone::Danger,
                format!("Ошибки разбора ({}):", self.parse_errors.len()),
            ));
            for e in &self.parse_errors {
                let who = e.path.as_deref().unwrap_or("(без пути)");
                out.push(ReportLine::new(LineTone::Danger, format!("{who}: {}", e.reason)));
            }
        }
        for w in &self.parse_warnings {
            out.push(ReportLine::new(LineTone::Warning, format!("⚠ {w}")));
        }
        if !self.applied.is_empty() {
            out.push(ReportLine::new(
                LineTone::Success,
                format!("Применено ({}):", self.applied.len()),
            ));
            for rel in &self.applied {
                out.push(ReportLine::new(LineTone::Success, format!("✓ {rel}")));
            }
        }
        if !self.failed.is_empty() {
            out.push(ReportLine::new(
                LineTone::Danger,
                format!("Ошибки ({}):", self.failed.len()),
            ));
            for (path, reason) in &self.failed {
                out.push(ReportLine::new(LineTone::Danger, format!("✗ {path}: {reason}")));
            }
        }
        if self.backed_up > 0 {
            out.push(ReportLine::new(
                LineTone::Muted,
                format!("в бэкапе файлов: {} (Undo вернёт всё)", self.backed_up),
            ));
        }
        // Секция для модели: без неё LLM не знает исходного текста битого блока
        // и пересылает все блоки заново (жалоба владельца 30.11.26).
        if !self.failed_blocks.is_empty() {
            out.push(ReportLine::new(
                LineTone::Normal,
                "Перешли исправленными ТОЛЬКО эти блоки (остальные не пересылай):".to_string(),
            ));
            for (path, block) in &self.failed_blocks {
                out.push(ReportLine::new(LineTone::Muted, format!("— {path} —")));
                // Блок построчно: оба UI рендерят строку отчёта одной строкой.
                for line in block.lines() {
                    out.push(ReportLine::new(LineTone::Normal, line.to_string()));
                }
            }
        }
        if let Some(pending) = &self.valid_pending {
            let total = pending.len() + self.failed.len();
            out.push(ReportLine::new(
                LineTone::Normal,
                format!("Валидных изменений: {} из {total}", pending.len()),
            ));
        }
        out
    }

    /// Текст отчёта для буфера обмена и лога — ровно то, что видит владелец.
    /// Собирается из тех же строк, что и рендер (текст не разойдётся с экраном).
    pub fn to_text(&self) -> String {
        self.lines()
            .into_iter()
            .map(|l| l.text)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Фаза 1: разбор ответа + dry-run подготовки всех распознанных блоков.
///
/// Ошибки разбора не мешают подготовке остальных блоков: валидные попадают
/// в [`PatchReport::valid_pending`] и ждут решения владельца. Чистый разбор
/// (без ошибок) отдаёт `status: None` — вызывающий применяет сразу.
pub fn dry_run(root: &Path, text: &str) -> PatchReport {
    let parsed = parse(text);
    for w in &parsed.warnings {
        log::warn!("патч: {w}");
    }
    for e in &parsed.errors {
        log::error!(
            "патч: {}: {}",
            e.path.as_deref().unwrap_or("(без пути)"),
            e.reason
        );
    }

    if parsed.changes.is_empty() {
        if parsed.errors.is_empty() {
            return PatchReport {
                status: Some(NO_BLOCKS.to_string()),
                ..Default::default()
            };
        }
        log::warn!("патч: изменений нет — только ошибки разбора");
        return PatchReport {
            parse_errors: parsed.errors,
            parse_warnings: parsed.warnings,
            status: Some(NOTHING_WRITTEN.to_string()),
            ..Default::default()
        };
    }

    let mut ok: Vec<PreparedChange> = Vec::new();
    let mut failed: Vec<(String, String)> = Vec::new();
    let mut failed_blocks: Vec<(String, String)> = Vec::new();
    for change in &parsed.changes {
        match prepare(root, change) {
            Ok(p) => ok.push(p),
            Err(e) => {
                log::error!("патч {}: {}", e.path, e.reason);
                failed.push((e.path, e.reason));
                // Текст блока — в отчёт: модель чинит его, а не весь набор.
                failed_blocks.push((change.path.clone(), render_change(change)));
            }
        }
    }

    let clean = parsed.errors.is_empty() && failed.is_empty();
    let status = if clean {
        None
    } else {
        Some(format!(
            "{NOTHING_WRITTEN} — валидных блоков: {}, ошибок разбора: {}, ошибок подготовки: {}",
            ok.len(),
            parsed.errors.len(),
            failed.len()
        ))
    };

    PatchReport {
        parse_errors: parsed.errors,
        parse_warnings: parsed.warnings,
        applied: vec![],
        failed,
        failed_blocks,
        backed_up: 0,
        valid_pending: if ok.is_empty() { None } else { Some(ok) },
        can_undo: false,
        status,
    }
}

/// Фаза 2: запись подготовленных изменений (бэкап + «всё или ничего»).
///
/// `ctx` — отчёт dry-run: его ошибки разбора и подготовки сохраняются, чтобы
/// после частичного применения владелец видел, какие блоки остались битыми.
pub fn apply_prepared(
    root: &Path,
    backup_root: &Path,
    prepared: Vec<PreparedChange>,
    mut ctx: PatchReport,
) -> PatchReport {
    let report: ApplyReport = apply(root, backup_root, &prepared);
    log::info!(
        "патч применён: {}, ошибок {}, в бэкапе {}",
        report.applied.len(),
        report.failed.len(),
        report.backed_up.len()
    );
    for f in &report.failed {
        log::error!("патч {}: {}", f.path, f.reason);
    }

    // Ошибки подготовки уже в ctx.failed — ошибки записи добавляются к ним,
    // а не затирают их (иначе причина пропуска блока теряется после клика).
    // Ветку статуса выбирает ТОЛЬКО отказ записи: ошибка подготовки при
    // успешной записи — это «применено 9, пропущено 1», а не «полный откат»
    // (ложный «полный откат» при записанных файлах — баг 30.11.26).
    let write_failed = !report.failed.is_empty();
    ctx.failed
        .extend(report.failed.into_iter().map(|f| (f.path, f.reason)));
    ctx.applied = report.applied;
    ctx.backed_up = report.backed_up.len();
    ctx.valid_pending = None;
    ctx.can_undo = !report.backed_up.is_empty();
    // При отказе ЗАПИСИ блоки в отчёт не добавляются: причина на диске, а не
    // в тексте ответа — пересылать модели те же файлы заново бессмысленно и
    // раздувает отчёт на тысячи строк. В отчёт идут только битые блоки,
    // отсеянные на подготовке (их модель и должна исправить).
    // Статус обязан называть пропущенные блоки: иначе частичное применение
    // выглядит как полный успех (решение владельца 27.11.26).
    ctx.status = Some(if write_failed {
        "запись не выполнена (полный откат) — см. ошибки".to_string()
    } else if ctx.parse_errors.is_empty() && ctx.failed.is_empty() {
        format!("применено файлов: {}", ctx.applied.len())
    } else {
        format!(
            "применено файлов: {}; пропущено битых блоков: {} (см. ошибки)",
            ctx.applied.len(),
            ctx.parse_errors.len() + ctx.failed.len()
        )
    });
    ctx
}
