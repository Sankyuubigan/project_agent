// Сохранение текста в файл через chrome.downloads.
// MV3: URL.createObjectURL недоступен в service worker — используется data URL (base64).
import { appendLog } from './logs.js';

const DOWNLOAD_DIR = 'AI-Studio-Sessions';

// 'YYYYMMDD-HHMMSS' локального времени.
function timestamp() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

// Windows-безопасный сегмент имени: запрещённые символы → '_', схлопывание
// пробелов, обрезка хвостовых точек/пробелов (Windows их не допускает), лимит
// длины и защита от зарезервированных имён (CON, NUL, COM1…). Иначе
// chrome.downloads отклоняет файл «Invalid filename» на «...», «CON», длинном сегменте.
const RESERVED_RE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])$/i;
function sanitizeFilename(name) {
  let s = String(name)
    .replace(/[\\/:*?"<>|\u0000-\u001f]+/g, '_')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/[. ]+$/g, '')
    .slice(0, 120);
  if (!s) s = 'session';
  if (RESERVED_RE.test(s)) s = `_${s}`;
  return s;
}

function toBase64Utf8(text) {
  const bytes = new TextEncoder().encode(text);
  let binary = '';
  const CHUNK = 0x8000;
  for (let i = 0; i < bytes.length; i += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(i, i + CHUNK));
  }
  return btoa(binary);
}

// Сохраняет текст в «Загрузки/AI-Studio-Sessions/», возвращает имя файла.
// folder и name — РАЗДЕЛЬНЫЕ сегменты (никакого split('/') и склейки в UI):
// folder (опц.) — имя чата как папка (фича «Ответы»: «<чат>/<NN>-ответ»);
// name — имя файла. Санитизация каждого сегмента под Windows. Без name —
// timestamp-фолбэк. mime/ext задают формат: json (дефолт) или md.
export async function saveTextFile(text, { folder, name, mime = 'application/json', ext = '.json', source } = {}) {
  if (typeof text !== 'string' || !text.trim()) throw new Error('Пустой захват: сохранять нечего');
  const hasName = typeof name === 'string' && name.trim().length > 0;
  let file = hasName ? sanitizeFilename(name) : `session-${timestamp()}`;
  if (file.toLowerCase().endsWith(ext.toLowerCase())) file = file.slice(0, -ext.length) || 'session';
  const dir = typeof folder === 'string' && folder.trim().length > 0 ? sanitizeFilename(folder) : '';
  const base = dir ? `${dir}/${file}` : file;
  const filename = `${DOWNLOAD_DIR}/${base}${ext}`;
  const dataUrl = `data:${mime};base64,${toBase64Utf8(text)}`;
  let downloadId;
  try {
    downloadId = await chrome.downloads.download({ url: dataUrl, filename, saveAs: false, conflictAction: 'uniquify' });
  } catch (error) {
    throw new Error(`chrome.downloads отклонил сохранение: ${error.message}`);
  }
  // text.length — символы (кириллица в файле занимает 2 байта), поэтому «символов».
  appendLog('info', `Сохранено: ${filename} (${text.length} символов, источник: ${String(source || 'нет').slice(0, 120)})`);
  return { filename, downloadId };
}

// Оболочка прежних .json-путей (сессия целиком, «скачать» из поиска).
export async function saveJsonFromText(text, name, sourceUrl) {
  return saveTextFile(text, { name, source: sourceUrl });
}
