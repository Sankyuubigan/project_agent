// Единая точка записи логов фонового слоя: console + кольцевой буфер в chrome.storage.local.
// Раздел «Логи» в popup читает тот же буфер — ошибки не остаются невидимыми (core §2.2).
// Без top-level await: фон стартует синхронно (см. service-worker.js).
import { PROTOCOL } from '../shared/protocol.js';

const MAX_LOGS = 300;
const KEYS = PROTOCOL.STORAGE_KEYS;

// 'YYYY-MM-DD HH:MM:SS' локального времени хоста.
function localTimestamp() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}

export async function appendLog(level, message) {
  const line = { t: localTimestamp(), level, message: String(message).slice(0, 1000) };
  (level === 'error' ? console.error : level === 'warn' ? console.warn : console.log)(`[AISS ${level}] ${line.message}`);
  try {
    const stored = await chrome.storage.local.get(KEYS.LOGS);
    const logs = stored[KEYS.LOGS] || [];
    logs.push(line);
    while (logs.length > MAX_LOGS) logs.shift();
    await chrome.storage.local.set({ [KEYS.LOGS]: logs });
  } catch (error) {
    console.error('[AISS logs] не удалось записать лог в storage:', error);
  }
}

export async function getLogs() {
  const stored = await chrome.storage.local.get(KEYS.LOGS);
  return stored[KEYS.LOGS] || [];
}

export async function clearLogs() {
  await chrome.storage.local.set({ [KEYS.LOGS]: [] });
}
