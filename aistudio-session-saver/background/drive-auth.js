// OAuth на каждый аккаунт отдельно: refresh-токен живёт в chrome.storage.local.
// chrome.identity.getAuthToken намеренно не используется: при многих аккаунтах
// в профиле он возвращает токен «не того» аккаунта — здесь аккаунт выбирается явно.
import { PROTOCOL } from '../shared/protocol.js';
import { appendLog } from './logs.js';
import * as store from './accounts-store.js';
const AUTH_ENDPOINT = 'https://accounts.google.com/o/oauth2/v2/auth';
const TOKEN_ENDPOINT = 'https://oauth2.googleapis.com/token';
const USERINFO_ENDPOINT = 'https://www.googleapis.com/oauth2/v3/userinfo';
const TOKEN_LIFETIME_MARGIN_MS = 60_000;

async function getClientId() {
  const stored = await chrome.storage.local.get(PROTOCOL.STORAGE_KEYS.CLIENT_ID);
  const clientId = stored[PROTOCOL.STORAGE_KEYS.CLIENT_ID];
  if (!clientId) throw new Error('OAuth Client ID не задан. Открой popup → «Настройки» (инструкция: docs/SETUP.md).');
  return clientId;
}

async function exchangeCodeForTokens(code, clientId, redirectUri) {
  const response = await fetch(TOKEN_ENDPOINT, {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({
      code,
      client_id: clientId,
      redirect_uri: redirectUri,
      grant_type: 'authorization_code',
    }),
  });
  if (!response.ok) {
    const body = (await response.text().catch(() => '')).slice(0, 200);
    throw new Error(`Обмен code на токены не удался: HTTP ${response.status} ${body}`);
  }
  const data = await response.json();
  if (!data.refresh_token) throw new Error('Google не вернул refresh_token — повтори добавление аккаунта (в запросе должен быть prompt=consent)');
  return { accessToken: data.access_token, refreshToken: data.refresh_token, expiry: Date.now() + data.expires_in * 1000 };
}

async function fetchEmail(accessToken) {
  const response = await fetch(USERINFO_ENDPOINT, { headers: { Authorization: `Bearer ${accessToken}` } });
  if (!response.ok) throw new Error(`Не удалось узнать email аккаунта: HTTP ${response.status}`);
  const data = await response.json();
  if (!data.email) throw new Error('Google не вернул email аккаунта');
  return data.email;
}

// Запуск окна авторизации Google с явным выбором аккаунта. Возвращает email.
export async function addAccount() {
  const clientId = await getClientId();
  const redirectUri = chrome.identity.getRedirectURL();
  const params = new URLSearchParams({
    client_id: clientId,
    response_type: 'code',
    redirect_uri: redirectUri,
    scope: `${PROTOCOL.SCOPES.DRIVE_READONLY} ${PROTOCOL.SCOPES.USERINFO_EMAIL}`,
    access_type: 'offline',
    prompt: 'consent select_account',
  });
  appendLog('info', 'Добавление аккаунта: открываю окно авторизации Google');
  const redirect = await chrome.identity.launchWebAuthFlow({ url: `${AUTH_ENDPOINT}?${params}`, interactive: true });
  if (!redirect) throw new Error('Окно авторизации закрыто без результата');
  const code = new URL(redirect).searchParams.get('code');
  if (!code) throw new Error(`В ответе авторизации нет code: ${redirect.slice(0, 120)}`);
  const tokens = await exchangeCodeForTokens(code, clientId, redirectUri);
  const email = await fetchEmail(tokens.accessToken);
  await store.saveAccount({ email, refreshToken: tokens.refreshToken, accessToken: tokens.accessToken, expiry: tokens.expiry });
  appendLog('info', `Аккаунт добавлен: ${email}`);
  return email;
}

// Действующий access-токен аккаунта: из хранилища либо через refresh.
export async function getAccessToken(email) {
  const account = await store.findAccount(email);
  if (!account) throw new Error(`Аккаунт ${email} не добавлен`);
  if (account.accessToken && account.expiry - TOKEN_LIFETIME_MARGIN_MS > Date.now()) return account.accessToken;
  if (!account.refreshToken) throw new Error(`Аккаунт ${email} требует перелогина (нет refresh-токена): «+ аккаунт» → выбрать его заново`);
  const clientId = await getClientId();
  const response = await fetch(TOKEN_ENDPOINT, {
    method: 'POST',
    headers: { 'Content-Type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ client_id: clientId, refresh_token: account.refreshToken, grant_type: 'refresh_token' }),
  });
  if (!response.ok) {
    const body = (await response.text().catch(() => '')).slice(0, 200);
    throw new Error(`Обновление токена ${email} не удалось: HTTP ${response.status} ${body}`);
  }
  const data = await response.json();
  const updated = { ...account, accessToken: data.access_token, expiry: Date.now() + data.expires_in * 1000 };
  await store.saveAccount(updated);
  return updated.accessToken;
}
