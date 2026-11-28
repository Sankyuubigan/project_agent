//! Буфер обмена Windows (инфраструктура UI, ядро буфера не знает):
//! - текст — `arboard` (промпт, ответ LLM);
//! - список файлов CF_HDROP — `clipboard-win` («как из Проводника»):
//!   картинки-вложения в веб-чат вставляются одним Ctrl+V;
//! - собранный промпт — md-файл + текст одновременно (`copy_markdown_file`):
//!   Ctrl+V в чате прикрепляет файл, в обычном поле вставляет текст;
//! - картинка ИЗ буфера (Win+Shift+S) → PNG-байты (`png`, чистый Rust).

use std::fs;
use std::path::{Path, PathBuf};

/// Папка md-файлов для вставки «файлом»: `<base>/clipboard`.
const CLIPBOARD_DIR: &str = "clipboard";
/// Имя md-файла, если у проекта нет пригодного имени папки.
const FALLBACK_STEM: &str = "prompt";

/// Скопировать текст в буфер.
pub fn copy_text(text: &str) -> Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text.to_owned()))
        .map_err(|e| format!("буфер обмена (текст): {e}"))
}

/// Прочитать текст из буфера обмена.
pub fn read_text() -> Result<String, String> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.get_text())
        .map_err(|e| format!("буфер обмена (чтение): {e}"))
}

/// Скопировать список файлов как CF_HDROP.
pub fn copy_file_list(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("список файлов для буфера пуст".to_string());
    }
    let strs: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    // Клипборд открыт на время записи; drop закрывает (обязательное правило Win32).
    let _clip = clipboard_win::Clipboard::new_attempts(10)
        .map_err(|e| format!("буфер обмена: не открыт ({e})"))?;
    clipboard_win::raw::set_file_list(&strs).map_err(|e| format!("буфер обмена (CF_HDROP): {e}"))
}

/// Достать картинку из буфера (скриншот Win+Shift+S) и закодировать в PNG.
pub fn png_from_clipboard() -> Result<Vec<u8>, String> {
    let img = arboard::Clipboard::new()
        .and_then(|mut c| c.get_image())
        .map_err(|e| format!("в буфере нет картинки: {e}"))?;
    encode_png(img.width as u32, img.height as u32, &img.bytes)
}

/// RGBA → PNG в память. arboard отдаёт ровно `w*h*4` байт RGBA8.
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use png::{BitDepth, ColorType, Encoder};
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(format!(
            "картинка из буфера: ожидалось {expected} байт RGBA, получено {}",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    // Скоуп нужен: Writer держит &mut out до конца блока.
    {
        let mut encoder = Encoder::new(&mut out, width, height);
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| format!("PNG header: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG data: {e}"))?;
    }
    Ok(out)
}

// — собранный промпт: md-файл + текст в одном буфере

/// Имя md-файла промпта: имя папки проекта, очищенное от недопустимых
/// в Windows символов (имена с `:`/`*` ломают CF_HDROP при вставке).
pub fn prompt_stem(root: Option<&Path>) -> String {
    let raw = root
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut stem: String = raw
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
        .collect();
    // Windows не принимает имена с хвостовыми точками/пробелами.
    while stem.ends_with('.') || stem.ends_with(' ') {
        stem.pop();
    }
    // Потолок длины: имя + `.md` влезает в MAX_PATH с большим запасом.
    let stem: String = stem.chars().take(80).collect();
    let stem = stem.trim().to_string();
    if stem.is_empty() {
        FALLBACK_STEM.to_string()
    } else {
        stem
    }
}

/// Записать текст промпта в `<dir>/<stem>.md` (перезапись; UTF-8 без BOM).
fn write_md_file(dir: &Path, stem: &str, text: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{stem}.md"));
    fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Скопировать собранный промпт в буфер ДВУМЯ форматами сразу:
/// - CF_HDROP — `<base>/clipboard/<stem>.md` (Ctrl+V в веб-чате прикрепляет файл);
/// - CF_UNICODETEXT — тот же текст (вставка в обычные текстовые поля).
///
/// `Ok(путь)` — в буфере и файл, и текст. `Err` — что-то попало не полностью;
/// сообщение честно говорит, что именно скопировано (идёт в статус UI).
pub fn copy_markdown_file(base: &Path, stem: &str, text: &str) -> Result<PathBuf, String> {
    let dir = base.join(CLIPBOARD_DIR);
    let md = write_md_file(&dir, stem, text);
    match &md {
        Ok(path) => log::info!("буфер: промпт записан файлом {}", path.display()),
        Err(e) => log::warn!("буфер: md-файл не записан ({e}) — копируется только текст"),
    }

    // Одна сессия открытия: set_file_list/set_string_with буфер НЕ чистят
    // (NoClear) — empty() ровно один раз в начале.
    let set_result = (|| -> Result<(), String> {
        let _clip = clipboard_win::Clipboard::new_attempts(10)
            .map_err(|e| format!("буфер обмена: не открыт ({e})"))?;
        clipboard_win::raw::empty().map_err(|e| format!("буфер обмена (очистка): {e}"))?;
        let mut problems: Vec<String> = Vec::new();
        if let Ok(path) = &md {
            let path_str = path.display().to_string();
            if let Err(e) = clipboard_win::raw::set_file_list(&[path_str]) {
                problems.push(format!("файл в буфер не попал ({e})"));
            }
        }
        if let Err(e) = clipboard_win::raw::set_string_with(text, clipboard_win::options::NoClear) {
            problems.push(format!("текст в буфер не попал ({e})"));
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    })();

    match (set_result, md) {
        (Ok(()), Ok(path)) => {
            log::info!(
                "буфер: промпт скопирован (файл + текст, {} симв.)",
                text.chars().count()
            );
            Ok(path)
        }
        (Ok(()), Err(e)) => {
            log::warn!("буфер: текст скопирован, md-файл не создан: {e}");
            Err(format!("текст скопирован в буфер, но md-файл не создан: {e}"))
        }
        (Err(e), Ok(path)) => {
            log::error!("буфер: {e}");
            Err(format!("{e}; файл создан: {}", path.display()))
        }
        (Err(e), Err(fe)) => {
            log::error!("буфер: {e}; md-файл не создан: {fe}");
            Err(format!("{e}; md-файл не создан: {fe}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stem_sanitizes_windows_forbidden_chars() {
        assert_eq!(prompt_stem(Some(Path::new(r"C:\proj\my:proj*"))), "my_proj_");
    }

    #[test]
    fn stem_falls_back_when_missing() {
        assert_eq!(prompt_stem(None), "prompt");
        assert_eq!(prompt_stem(Some(Path::new(""))), "prompt");
    }

    #[test]
    fn stem_trims_trailing_dots_and_spaces() {
        assert_eq!(prompt_stem(Some(Path::new(r"C:\proj\abc. . "))), "abc");
    }

    #[test]
    fn stem_length_is_capped() {
        let long = "a".repeat(200);
        assert_eq!(prompt_stem(Some(Path::new(&long))).chars().count(), 80);
    }

    #[test]
    fn write_md_file_overwrites_and_is_utf8_without_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_md_file(dir.path(), "проект", "первый").unwrap();
        assert_eq!(path, dir.path().join("проект.md"));
        // Повторная запись — перезапись того же файла (стабильное имя).
        write_md_file(dir.path(), "проект", "второй").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes, "второй".as_bytes());
        assert_ne!(bytes.first(), Some(&0xEF));
    }
}
