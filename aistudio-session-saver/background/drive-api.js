// Поиск и скачивание файлов Google Drive (API v3) под токеном конкретного аккаунта.
import { appendLog } from './logs.js';
import { getAccessToken } from './drive-auth.js';
import * as store from './accounts-store.js';

const DRIVE_FILES_URL = 'https://www.googleapis.com/drive/v3/files';

// Экранирование значения в q по правилам Drive API: backslash и одиночная кавычка.
function escapeQueryValue(value) {
  return value.replace(/\\/g, '\\\\').replace(/'/g, "\\'");
}

async function authedGet(email, url) {
  const token = await getAccessToken(email);
  const response = await fetch(url, { headers: { Authorization: `Bearer ${token}` } });
  if (!response.ok) {
    const body = (await response.text().catch(() => '')).slice(0, 200);
    throw new Error(`Drive API: HTTP ${response.status} ${body}`);
  }
  return response;
}

// Точный поиск по имени: name = '<значение>' (не contains).
export async function searchExact(email, exactName) {
  const query = `name = '${escapeQueryValue(exactName)}' and trashed = false`;
  const url = `${DRIVE_FILES_URL}?q=${encodeURIComponent(query)}&fields=${encodeURIComponent('files(id,name,mimeType,modifiedTime,size)')}&spaces=drive&pageSize=50`;
  const data = await (await authedGet(email, url)).json();
  const files = data.files || [];
  appendLog('info', `Поиск «${exactName}» @${email}: найдено ${files.length}`);
  return files;
}

// Поиск по всем добавленным аккаунтам параллельно; ошибка одного аккаунта не роняет остальные.
export async function searchAllAccounts(exactName) {
  const name = String(exactName || '').trim();
  if (!name) throw new Error('Пустое имя для поиска');
  const accounts = await store.listAccountsFull();
  if (!accounts.length) throw new Error('Не добавлено ни одного аккаунта: popup → «Поиск» → «+ аккаунт» (инструкция: docs/SETUP.md)');
  appendLog('info', `Поиск «${name}» по ${accounts.length} аккаунт(ам)`);
  const settled = await Promise.allSettled(accounts.map((account) => searchExact(account.email, name)));
  return settled.map((result, index) =>
    result.status === 'fulfilled'
      ? { email: accounts[index].email, ok: true, files: result.value }
      : { email: accounts[index].email, ok: false, error: String((result.reason && result.reason.message) || result.reason) }
  );
}

export async function downloadFileText(email, fileId) {
  appendLog('info', `Скачивание файла ${fileId} @${email}`);
  return (await authedGet(email, `${DRIVE_FILES_URL}/${encodeURIComponent(fileId)}?alt=media`)).text();
}

async function bearerGet(token, url) {
  const response = await fetch(url, {
    credentials: 'omit',
    headers: { Authorization: `Bearer ${token}` },
  });
  if (!response.ok) {
    const body = (await response.text().catch(() => '')).slice(0, 200);
    const error = new Error(`Drive API: HTTP ${response.status} ${body}`);
    error.status = response.status;
    throw error;
  }
  return response;
}

// Метаданные + содержимое по переданному Bearer-токену (из service worker без CORS).
export async function fetchFileMetaAndTextWithToken(token, fileId) {
  if (typeof token !== 'string' || !token) throw new Error('Пустой Bearer-токен для Drive');
  const id = encodeURIComponent(fileId);
  const metaUrl = `${DRIVE_FILES_URL}/${id}?supportsAllDrives=true&fields=id,name,mimeType`;
  const meta = await (await bearerGet(token, metaUrl)).json();
  const text = await (await bearerGet(token, `${DRIVE_FILES_URL}/${id}?supportsAllDrives=true&alt=media`)).text();
  return { text, name: meta.name || '', mimeType: meta.mimeType || '', id: fileId, url: `${DRIVE_FILES_URL}/${id}?alt=media` };
}

// Метаданные + содержимое одним вызовом — то, что мосту нужно для конверта
// сохранения, когда страничной авторизации нет (стратегия 2, фича B).
export async function fetchFileMetaAndText(email, fileId) {
  const token = await getAccessToken(email);
  return fetchFileMetaAndTextWithToken(token, fileId);
}
