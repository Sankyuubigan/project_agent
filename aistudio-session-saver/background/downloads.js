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

function sanitizeFilename(name) {
  return name.replace(/[\\/:*?"<>|\u0000-\u001f]/g, '_').trim() || 'session';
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
// baseName — имя файла (имя чата с Drive) или «папка/имя» для вложенной папки
// (фича «Ответы»: «<чат>/<NN>-ответ») — санитизация по сегментам; без имени —
// timestamp-фолбэк. mime/ext задают формат: json (дефолт) или md («Ответы»).
export async function saveTextFile(text, baseName, { mime = 'application/json', ext = '.json', source } = {}) {
  if (typeof text !== 'string' || !text.trim()) throw new Error('Пустой захват: сохранять нечего');
  const segments = String(baseName || '')
    .split('/')
    .map((part) => sanitizeFilename(part))
    .filter(Boolean);
  const last = segments.length - 1;
  if (last >= 0 && segments[last].toLowerCase().endsWith(ext.toLowerCase())) {
    segments[last] = segments[last].slice(0, -ext.length);
  }
  const base = segments.length ? segments.join('/') : `session-${timestamp()}`;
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
export async function saveJsonFromText(text, sourceUrl, suggestedName) {
  return saveTextFile(text, suggestedName, { source: sourceUrl });
}
