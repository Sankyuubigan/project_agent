//! Каскад поиска якоря SEARCH/REPLACE (вердикт спеца №2, БЕЗ Левенштейна):
//! 1) точное совпадение после нормализации `\r\n`→`\n`;
//! 2) построчный `trim_end` (устойчивость к хвостовым пробелам/CR);
//! 3) relative indentation (одинаковый сдвиг отступа во всём фрагменте).
//!
//! Совпадений строго одно: 0 → `AnchorError::NotFound`, ≥2 → `Ambiguous`.

/// Ошибка поиска якоря.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnchorError {
    /// Совпадений 0. `hint` — ближайшее окно файла и первое расхождение
    /// строк (PRP 19.11.26 шаг 5): сразу видно, что SEARCH выдан по другой
    /// версии файла. None — SEARCH пуст или сравнивать нечего.
    NotFound { hint: Option<String> },
    /// Совпадений больше одного — нужен более длинный фрагмент.
    Ambiguous { count: usize },
}

impl AnchorError {
    pub fn reason(&self) -> String {
        match self {
            AnchorError::NotFound { hint } => match hint {
                Some(h) => format!("SEARCH не найден в файле ({h})"),
                None => "SEARCH не найден в файле".to_string(),
            },
            AnchorError::Ambiguous { count } => {
                format!("SEARCH встречается {count} раз — нужен более длинный уникальный фрагмент")
            }
        }
    }
}

/// Применить одну точечную замену каскадом. Результат — LF.
pub fn apply_edit(content: &str, search: &str, replace: &str) -> Result<String, AnchorError> {
    let content_n = content.replace("\r\n", "\n");
    let search_n = search.replace("\r\n", "\n");
    let replace_n = replace.replace("\r\n", "\n");

    if search_n.is_empty() {
        return Err(AnchorError::NotFound { hint: None });
    }

    // Уровень 1: точное совпадение.
    let hits = find_all(&content_n, &search_n);
    if hits.len() == 1 {
        return Ok(splice_str(&content_n, hits[0], search_n.len(), &replace_n));
    }
    if hits.len() > 1 {
        return Err(AnchorError::Ambiguous { count: hits.len() });
    }

    let lines: Vec<&str> = content_n.split('\n').collect();
    // Хвостовой `\n` в SEARCH — граница строки, а не требование пустой
    // строки после неё (иначе построчный матчинг этот хвост не находит).
    let search_lines = line_split(&search_n);
    if search_lines.len() > lines.len() {
        return Err(AnchorError::NotFound {
            hint: Some(format!(
                "SEARCH содержит {} строк — в файле {}",
                search_lines.len(),
                lines.len()
            )),
        });
    }

    // Уровень 2: построчный trim_end.
    let mut hits2 = Vec::new();
    for start in 0..=(lines.len() - search_lines.len()) {
        let window = &lines[start..start + search_lines.len()];
        if window.iter().zip(&search_lines).all(|(a, b)| a.trim_end() == b.trim_end()) {
            hits2.push(start);
        }
    }
    if hits2.len() == 1 {
        return Ok(splice_window(&lines, hits2[0], search_lines.len(), &line_split(&replace_n)));
    }
    if hits2.len() > 1 {
        return Err(AnchorError::Ambiguous { count: hits2.len() });
    }

    // Уровень 3: relative indentation — тела строк равны, сдвиг отступа
    // одинаков по всем строкам фрагмента.
    let mut hits3 = Vec::new();
    for start in 0..=(lines.len() - search_lines.len()) {
        if rel_indent_window_match(&lines, &search_lines, start) {
            hits3.push(start);
        }
    }
    if hits3.len() == 1 {
        let start = hits3[0];
        let delta = indent_len(lines[start]) as isize - indent_len(search_lines[0]) as isize;
        let shifted = shift_lines(&replace_n, delta);
        return Ok(splice_window(&lines, start, search_lines.len(), &line_split(&shifted)));
    }
    if hits3.len() > 1 {
        return Err(AnchorError::Ambiguous { count: hits3.len() });
    }

    Err(AnchorError::NotFound {
        hint: diff_hint(&content_n, &search_n),
    })
}

/// Подсказка-дифф при NotFound (PRP 19.11.26 шаг 5): лучшее окно файла по
/// числу строк SEARCH, совпавших с trim_end, и первое расхождение в нём.
/// Ни одна строка не совпала — показывается первая строка SEARCH (обычно
/// значит, что SEARCH выдан по совсем другой версии файла).
fn diff_hint(content_n: &str, search_n: &str) -> Option<String> {
    let lines: Vec<&str> = content_n.split('\n').collect();
    let search_lines = line_split(search_n);
    let first_search = search_lines.first()?;

    let mut best_start = 0usize;
    let mut best_score = 0usize;
    if search_lines.len() <= lines.len() {
        for start in 0..=(lines.len() - search_lines.len()) {
            let score = lines[start..start + search_lines.len()]
                .iter()
                .zip(&search_lines)
                .filter(|(a, b)| a.trim_end() == b.trim_end())
                .count();
            if score > best_score {
                best_score = score;
                best_start = start;
            }
        }
    }
    if best_score == 0 {
        return Some(format!(
            "ни одна строка SEARCH не совпадает с файлом (первая строка SEARCH: «{}»)",
            truncate_line(first_search, 120),
        ));
    }
    for (i, sl) in search_lines.iter().enumerate() {
        let cl = lines[best_start + i].trim_end();
        let sl = sl.trim_end();
        if cl != sl {
            // Окно ВОКРУГ первого различающегося символа, а не первые 120
            // символов строки: реальное расхождение часто дальше 120-го
            // символа, и обрезанные начала выглядели одинаковыми — модель
            // не понимала, что чинить (кейс владельца 30.11.26, core_rules.md).
            let (file_win, search_win, at) = diff_window(cl, sl, DIFF_WINDOW_RADIUS);
            return Some(format!(
                "ближайшее совпадение со строки файла {} ({} из {} строк SEARCH совпали); \
                 первое расхождение — строка {} из {}, символ {}: файл: «{}», SEARCH: «{}»",
                best_start + 1,
                best_score,
                search_lines.len(),
                i + 1,
                search_lines.len(),
                at + 1,
                file_win,
                search_win,
            ));
        }
    }
    None
}

/// Сколько символов показывать слева и справа от расхождения.
const DIFF_WINDOW_RADIUS: usize = 60;

/// Окно строк вокруг первого различающегося символа (по символам, не байтам).
/// Возвращает (окно файла, окно SEARCH, индекс расхождения с нуля). Одно из
/// окон может быть короче — когда строка кончилась раньше расхождения.
fn diff_window(file_line: &str, search_line: &str, radius: usize) -> (String, String, usize) {
    let file: Vec<char> = file_line.chars().collect();
    let search: Vec<char> = search_line.chars().collect();
    let mut at = 0usize;
    while at < file.len() && at < search.len() && file[at] == search[at] {
        at += 1;
    }
    let start = at.saturating_sub(radius);
    let end = at.saturating_add(radius);
    (char_window(&file, start, end), char_window(&search, start, end), at)
}

/// Срез символов `start..end` с маркерами обрезки `…`.
fn char_window(chars: &[char], start: usize, end: usize) -> String {
    let end = end.min(chars.len());
    let start = start.min(end);
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

/// Обрезка строки для подсказки (по символам, не байтам — пути/кириллица).
fn truncate_line(line: &str, max: usize) -> String {
    let t = line.trim_end();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(max).collect::<String>())
    }
}

/// Все позиции вхождений `needle` в `hay`.
fn find_all(hay: &str, needle: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(slice) = hay.get(from..) {
        let Some(pos) = slice.find(needle) else { break };
        out.push(from + pos);
        from += pos + 1;
    }
    out
}

/// Окно уровня 3: тела (без ведущего отступа) равны построчно И
/// дельта отступа одинакова для всех строк фрагмента.
fn rel_indent_window_match(lines: &[&str], search_lines: &[&str], start: usize) -> bool {
    let first_delta =
        indent_len(lines[start]) as isize - indent_len(search_lines[0]) as isize;
    search_lines
        .iter()
        .enumerate()
        .all(|(i, sl)| {
            let cl = lines[start + i];
            cl.trim_start() == sl.trim_start()
                && indent_len(cl) as isize - indent_len(sl) as isize == first_delta
        })
}

fn indent_len(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

/// Заменить в строке `content` байт-диапазон на `replacement`.
fn splice_str(content: &str, start: usize, len: usize, replacement: &str) -> String {
    let mut out = String::with_capacity(content.len() + replacement.len());
    out.push_str(&content[..start]);
    out.push_str(replacement);
    out.push_str(&content[start + len..]);
    out
}

/// Сплайс по строкам: заменить окно `start..start+len` на `replace_lines`.
/// Хвостовой перевод строки результата дают хвостовые элементы `lines`
/// (split сохраняет завершающий `""`), поэтому замена берётся без своего
/// хвостового `\n` (иначе он превращается в паразитную пустую строку).
fn splice_window(lines: &[&str], start: usize, len: usize, replace_lines: &[&str]) -> String {
    let mut out_lines: Vec<&str> = Vec::with_capacity(lines.len() + replace_lines.len());
    out_lines.extend(&lines[..start]);
    out_lines.extend(replace_lines.iter().copied());
    out_lines.extend(&lines[start + len..]);
    out_lines.join("\n")
}

/// split('\n') с отбрасыванием ОДНОГО хвостового пустого элемента: хвостовой
/// `\n` в SEARCH/REPLACE — граница строки, а не пустая строка после неё.
/// Пустая строка в середине (двойной `\n`) сохраняется как элемент.
fn line_split(s: &str) -> Vec<&str> {
    let mut v: Vec<&str> = s.split('\n').collect();
    if v.len() > 1 && v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

/// Сдвиг отступа строк замены: положительный `delta` — добавить пробелы,
/// отрицательный — снять ведущие символы отступа.
fn shift_lines(replace: &str, delta: isize) -> String {
    if delta == 0 {
        return replace.to_string();
    }
    replace
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                return line.to_string();
            }
            if delta > 0 {
                format!("{}{}", " ".repeat(delta as usize), line)
            } else {
                let cut = (-delta as usize).min(indent_len(line));
                line.chars().skip(cut).collect()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}
