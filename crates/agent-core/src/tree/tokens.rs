//! Подсчёт токенов — тонкий фасад над SSOT-крейтом `token-count-tools`
//! (тот же крейт, что у CLI `agent-tools tokens`; см. `tools/README.md`).
//!
//! Здесь остаётся только host-специфика: кэш по ключу `(path, counter)` и
//! формат отображения (`spaced`, порог дерева). Алгоритмы счёта — в крейте:
//! - [`Counter::Gemma`] — 262k, словарь семейства Gemini (дефолт в настройках);
//! - [`Counter::O200k`] — прежний счётчик VibeBridge (GPT-4o-класс).
//!
//! Кэш — глобальный `Mutex<HashMap>`; повторный подсчёт неизменённого файла
//! мгновенен. Ключ включает счётчик: переключение режима в настройках не
//! отдаёт числа чужого словаря.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::SystemTime;

pub use token_count_tools::{normalize_newlines, Counter, TokenCount};

/// Порог отображения токенов ОДНОГО файла (порт file_processing.py; в старой
/// версии применялся в treeview_scanner.py): файл с бо́льшим числом токенов
/// показывается в дереве как «> 50 000», точное число не рисуется. Суммы и
/// подсчёт порог не ограничивает.
pub const MAX_TOKENS_FOR_DISPLAY: usize = 50_000;

/// Число с пробельными группами разрядов («50 000») — формат старой версии.
pub fn spaced(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, b) in s.bytes().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(b as char);
    }
    out
}

/// Ключ кэша: (mtime, size).
#[derive(Clone, Copy)]
struct Stamp {
    mtime: SystemTime,
    size: u64,
}

/// Запись кэша: один файл мог быть посчитан разными счётчиками.
#[derive(Default)]
struct Cached {
    stamp: Option<Stamp>,
    /// Токены по счётчику (None — файл не текстовый/не читается как UTF-8).
    by_counter: HashMap<Counter, Option<usize>>,
}

/// Кэш подсчёта токенов.
pub struct TokenCache {
    map: Mutex<HashMap<PathBuf, Cached>>,
}

impl TokenCache {
    /// Токены файла выбранным счётчиком. `Ok(None)` — файл не текстовый для
    /// подсчёта (слишком большой/не читается как UTF-8), ошибка чтения — `Err`.
    pub fn count_file(&self, path: &Path, counter: Counter) -> Result<Option<usize>, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("{path:?}: {e}"))?;
        let stamp = Stamp {
            mtime: meta.modified().map_err(|e| format!("{path:?}: {e}"))?,
            size: meta.len(),
        };

        {
            let map = self.lock();
            if let Some(cached) = map.get(path) {
                if cached.stamp_is(stamp) {
                    if let Some(tokens) = cached.by_counter.get(&counter) {
                        return Ok(*tokens);
                    }
                }
            }
        }

        if stamp.size > super::scanner::MAX_FILE_SIZE_BYTES {
            self.remember(path, stamp, counter, None);
            return Ok(None);
        }

        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("{path:?}: не UTF-8 или не читается: {e}"))?;
        let tokens = match counter.count_text_normalized(&text) {
            Ok(count) => Some(count.tokens),
            Err(e) => {
                log::error!("токены {path:?} ({counter}): {e}");
                None
            }
        };
        self.remember(path, stamp, counter, tokens);
        Ok(tokens)
    }

    /// Токены строки выбранным счётчиком (буфер обмена/черновик), без кэша.
    pub fn count_text(&self, text: &str, counter: Counter) -> Option<usize> {
        match counter.count_text_normalized(text) {
            Ok(count) => Some(count.tokens),
            Err(e) => {
                log::error!("токены текста ({counter}): {e}");
                None
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Cached>> {
        self.map.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn remember(&self, path: &Path, stamp: Stamp, counter: Counter, tokens: Option<usize>) {
        let mut map = self.lock();
        let entry = map.entry(path.to_path_buf()).or_default();
        if !entry.stamp_is(stamp) {
            // Файл изменился — старые числа всех счётчиков недействительны.
            entry.by_counter.clear();
            entry.stamp = Some(stamp);
        }
        entry.by_counter.insert(counter, tokens);
    }
}

impl Cached {
    fn stamp_is(&self, stamp: Stamp) -> bool {
        matches!(self.stamp, Some(s) if s.mtime == stamp.mtime && s.size == stamp.size)
    }
}

/// Глобальный кэш приложения.
pub fn token_cache() -> &'static TokenCache {
    static CACHE: OnceLock<TokenCache> = OnceLock::new();
    CACHE.get_or_init(|| TokenCache {
        map: Mutex::new(HashMap::new()),
    })
}
