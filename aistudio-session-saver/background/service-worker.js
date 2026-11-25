// Точка входа фонового слоя: маршрутизация сообщений popup ↔ контент-скрипт ↔ API.
// Фоновый слой — единственный, кто ходит в сеть, держит токены и вызывает chrome.downloads.
//
// НИКАКИХ top-level await: протокол приходит статическим импортом (shared/protocol.js),
// сетевых запросов при старте нет вообще. Иначе воркер может зависнуть при запуске
// и молча не отвечать никому (случай v0.1.2–0.1.3).
import { PROTOCOL } from '../shared/protocol.js';
import { appendLog, getLogs, clearLogs } from './logs.js';
import { saveJsonFromText, saveTextFile } from './downloads.js';
import * as store from './accounts-store.js';
import { addAccount } from './drive-auth.js';
import { searchAllAccounts, downloadFileText, fetchFileMetaAndText } from './drive-api.js';

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  handleMessage(msg)
    .then((data) => sendResponse({ ok: true, data }))
    .catch((error) => {
      const message = String((error && error.message) || error);
      appendLog('error', `background: ${message}`);
      sendResponse({ ok: false, error: message });
    });
  return true; // ответ уходит асинхронно
});

// Журнал загрузки: если этой строки нет во вкладке «Логи» — фоновый слой не запускался.
appendLog('info', `service worker запущен, версия ${chrome.runtime.getManifest().version}`);
chrome.runtime.onInstalled.addListener((details) => {
  appendLog('info', `onInstalled: ${details.reason}, версия ${chrome.runtime.getManifest().version}`);
});

async function handleMessage(msg) {
  if (!msg || typeof msg.type !== 'string') throw new Error('Сообщение без type');
  switch (msg.type) {
    case PROTOCOL.MSG.SAVE_SESSION:
      // Прямой путь (мост уже получил чистый файл с Drive) или последний захват.
      return msg.payload && msg.payload.text
        ? saveJsonFromText(msg.payload.text, msg.payload.url, msg.payload.name)
        : saveLastCapture();
    case PROTOCOL.MSG.SAVE_RESPONSE_MD: {
      // Один ответ модели → markdown (панель «Ответы», response-ui.js; PRP prp-save-answer-md.md).
      if (!msg.name) throw new Error('Не передано имя файла — запрос панели «Ответы» некорректен');
      return saveTextFile(msg.text, msg.name, { mime: 'text/markdown;charset=utf-8', ext: '.md', source: msg.source });
    }
    case PROTOCOL.MSG.CAPTURE_DATA:
      return rememberCapture(msg);
    case PROTOCOL.MSG.SEARCH:
      return searchAllAccounts(msg.name);
    case PROTOCOL.MSG.ADD_ACCOUNT:
      return addAccount();
    case PROTOCOL.MSG.REMOVE_ACCOUNT:
      await store.removeAccount(msg.email);
      appendLog('info', `Аккаунт удалён: ${msg.email}`);
      return { removed: msg.email };
    case PROTOCOL.MSG.LIST_ACCOUNTS:
      return store.listAccounts();
    case PROTOCOL.MSG.DOWNLOAD_FILE: {
      const text = await downloadFileText(msg.email, msg.fileId);
      return saveJsonFromText(text, msg.fileId);
    }
    case PROTOCOL.MSG.DOWNLOAD_BY_ID: {
      // Файл по ID без привязки к аккаунту: чат может лежать в любом из
      // добавленных. Первый успех выигрывает, ошибки собираются честно.
      const accounts = await store.listAccountsFull();
      if (!accounts.length) {
        throw new Error('OAuth расширения не настроен: ни одного аккаунта — popup → «Поиск» → «+ аккаунт» (инструкция: docs/SETUP.md)');
      }
      const failures = [];
      for (const account of accounts) {
        try {
          return { ...(await fetchFileMetaAndText(account.email, msg.fileId)), email: account.email };
        } catch (error) {
          failures.push(`${account.email}: ${String((error && error.message) || error)}`);
        }
      }
      throw new Error(`Ни один добавленный аккаунт не отдал файл: ${failures.join('; ')}`);
    }
    case PROTOCOL.MSG.LOG:
      return appendLog(msg.level || 'info', `контент: ${msg.message}`);
    case PROTOCOL.MSG.GET_LOGS:
      return getLogs();
    case PROTOCOL.MSG.CLEAR_LOGS:
      return clearLogs();
    default:
      throw new Error(`Неизвестный тип сообщения: ${msg.type}`);
  }
}

// Захват приходит из любого фрейма страницы; фон — единое хранилище последнего захвата.
// Текст больше лимита storage.session не хранится — об этом честно скажет сохранение.
const MAX_SESSION_TEXT_BYTES = 8 * 1024 * 1024;

async function rememberCapture(msg) {
  // Приоритет: chat сильнее candidate; среди кандидатов побеждает более крупный
  // (мелкие metadata-ответы не должны затирать потенциальное тело чата).
  const stored = await chrome.storage.session.get(PROTOCOL.STORAGE_KEYS.LAST_CAPTURE);
  const current = stored[PROTOCOL.STORAGE_KEYS.LAST_CAPTURE];
  if (current) {
    if (current.verdict === 'chat' && msg.verdict !== 'chat') return { stored: false };
    if (current.verdict === 'candidate' && msg.verdict === 'candidate' && msg.size < current.size) return { stored: false };
  }
  const meta = { url: msg.url, size: msg.size, verdict: msg.verdict, capturedAt: msg.capturedAt };
  const hasText = typeof msg.text === 'string' && msg.text.length > 0;
  if (hasText && msg.text.length > MAX_SESSION_TEXT_BYTES) {
    appendLog('warn', `Захват ${msg.text.length} байт больше лимита хранения сессии — сохранены только метаданные`);
  }
  await chrome.storage.session.set({
    [PROTOCOL.STORAGE_KEYS.CAPTURE_STATUS]: meta,
    [PROTOCOL.STORAGE_KEYS.LAST_CAPTURE]: {
      ...meta,
      text: hasText && msg.text.length <= MAX_SESSION_TEXT_BYTES ? msg.text : null,
    },
  });
  return { stored: true };
}

// Сохранение (кнопка на странице и «Сохранить сейчас» в popup) читает последний захват из фона.
async function saveLastCapture() {
  const stored = await chrome.storage.session.get(PROTOCOL.STORAGE_KEYS.LAST_CAPTURE);
  const capture = stored[PROTOCOL.STORAGE_KEYS.LAST_CAPTURE];
  if (!capture) {
    throw new Error('Захвата нет: обнови страницу AI Studio при включённом расширении, открой чат и нажми кнопку снова.');
  }
  if (!capture.text) {
    throw new Error('Захват без текста (ответ больше лимита хранения) — сохрани через «Поиск» по имени файла на Drive.');
  }
  return saveJsonFromText(capture.text, capture.url);
}
