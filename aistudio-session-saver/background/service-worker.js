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
import { searchAllAccounts, downloadFileText, fetchFileMetaAndText, fetchFileMetaAndTextWithToken } from './drive-api.js';

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  handleMessage(msg)
    .then((data) => sendResponse({ ok: true, data }))
    .catch((error) => {
      const message = String((error && error.message) || error);
      appendLog('error', `background: ${message}`);
      sendResponse({ ok: false, error: message, status: error && error.status });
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
      if (!msg.payload || !msg.payload.text) throw new Error('Нет текста сессии для сохранения');
      return saveJsonFromText(msg.payload.text, msg.payload.name, msg.payload.url);
    case PROTOCOL.MSG.SAVE_RESPONSE_MD: {
      // Один ответ модели → markdown (панель «Ответы», response-ui.js) или вся сессия .md.
      if (!msg.name) throw new Error('Не передано имя файла — запрос панели «Ответы» некорректен');
      return saveTextFile(msg.text, { folder: msg.folder, name: msg.name, mime: 'text/markdown;charset=utf-8', ext: '.md', source: msg.source });
    }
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
    case PROTOCOL.MSG.FETCH_DRIVE_WITH_TOKEN:
      return fetchFileMetaAndTextWithToken(msg.token, msg.fileId);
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
