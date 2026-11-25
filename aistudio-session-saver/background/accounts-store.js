// Хранилище аккаунтов. SSOT: chrome.storage.local, ключ — из shared/protocol(.js|.json).
// Токены живут только здесь; наружу (ответы, логи) отдаётся только email.
// Без top-level await: фон стартует синхронно (см. service-worker.js).
import { PROTOCOL } from '../shared/protocol.js';

const KEYS = PROTOCOL.STORAGE_KEYS;

async function readAll() {
  const stored = await chrome.storage.local.get(KEYS.ACCOUNTS);
  return stored[KEYS.ACCOUNTS] || [];
}

async function writeAll(accounts) {
  await chrome.storage.local.set({ [KEYS.ACCOUNTS]: accounts });
}

// Без токенов — для UI.
export async function listAccounts() {
  return (await readAll()).map((account) => ({ email: account.email }));
}

// С токенами — только для внутренних слоёв (auth, api).
export async function listAccountsFull() {
  return readAll();
}

export async function saveAccount(account) {
  const accounts = await readAll();
  const index = accounts.findIndex((a) => a.email === account.email);
  if (index >= 0) accounts[index] = { ...accounts[index], ...account };
  else accounts.push(account);
  await writeAll(accounts);
}

export async function findAccount(email) {
  return (await readAll()).find((account) => account.email === email) || null;
}

export async function removeAccount(email) {
  await writeAll((await readAll()).filter((account) => account.email !== email));
}
