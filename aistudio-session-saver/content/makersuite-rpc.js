// ISOLATED world, только верхний фрейм. Транспорт к собственному RPC-бэкенду
// AI Studio (alkalimakersuite-pa.clients6.google.com) и к Google Drive через фон.
// SAPISIDHASH считается заново в момент запроса из живых кук, access-токен
// (ya29.) кэшируется в памяти замыкания с привязкой к authUser и TTL 45 мин.
(function () {
  'use strict';
  if (window.top !== window) return;

  const ORIGIN = 'https://aistudio.google.com';
  const RPC_BASE =
    'https://alkalimakersuite-pa.clients6.google.com/$rpc/google.internal.alkali.applications.makersuite.v1.MakerSuiteService/';
  const TOKEN_TTL_MS = 45 * 60 * 1000;
  const SAPISID_COOKIES = [
    ['SAPISID', 'SAPISIDHASH'],
    ['__Secure-1PAPISID', 'SAPISID1PHASH'],
    ['__Secure-3PAPISID', 'SAPISID3PHASH'],
  ];
  const FORBIDDEN_HEADERS = new Set([
    'authorization',
    'cookie',
    'host',
    'origin',
    'referer',
    'content-length',
    'user-agent',
    'x-origin',
  ]);

  let protocolPromise = null;
  function getProtocol() {
    if (!protocolPromise) {
      protocolPromise = fetch(chrome.runtime.getURL('shared/protocol.json')).then((r) => r.json());
    }
    return protocolPromise;
  }

  // Аккаунт из URL (/u/<N>/), иначе ?authuser=, иначе '0'.
  function getAuthUser() {
    const m = /\/u\/(\d+)(?:\/|$)/.exec(location.pathname);
    return m ? m[1] : new URL(location.href).searchParams.get('authuser') || '0';
  }

  function readSapisidCookies() {
    const map = new Map();
    for (const pair of document.cookie.split(';')) {
      const idx = pair.indexOf('=');
      if (idx < 0) continue;
      const name = pair.slice(0, idx).trim();
      const value = pair.slice(idx + 1).trim();
      if (name && value && !map.has(name)) map.set(name, value);
    }
    const out = [];
    for (const [name, scheme] of SAPISID_COOKIES) {
      if (map.has(name)) out.push({ scheme, value: map.get(name) });
    }
    return out;
  }

  // SAPISIDHASH <unix>_<sha1("<unix> <value> <origin>")> — timestamp ПЕРВЫМ.
  async function sapisidHash(sapisid, scheme) {
    const unix = Math.floor(Date.now() / 1000);
    const data = new TextEncoder().encode(`${unix} ${sapisid} ${ORIGIN}`);
    const d = await crypto.subtle.digest('SHA-1', data);
    const hex = [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join('');
    return `${scheme} ${unix}_${hex}`;
  }

  // Все доступные куки → одна строка authorization через пробел (как у Google).
  async function buildSapisidAuth() {
    const parts = [];
    for (const c of readSapisidCookies()) parts.push(await sapisidHash(c.value, c.scheme));
    return parts.join(' ');
  }

  // Публичный web-ключ MakerSuite из <script type="application/json"> (поле WIu0Nc).
  function getRpcApiKey() {
    for (const s of document.scripts) {
      if (s.type !== 'application/json') continue;
      try {
        const j = JSON.parse(s.textContent);
        const walk = (o, d) => {
          if (d > 6 || !o || typeof o !== 'object') return null;
          for (const k of Object.keys(o)) {
            if (k === 'WIu0Nc' && typeof o[k] === 'string') return o[k];
            if (o[k] && typeof o[k] === 'object') {
              const r = walk(o[k], d + 1);
              if (r) return r;
            }
          }
          return null;
        };
        const key = walk(j, 0);
        if (key) return key;
      } catch { /* не JSON */ }
    }
    return null;
  }

  function sanitizeCapturedHeaders(raw) {
    const out = {};
    if (!raw || typeof raw !== 'object') return out;
    for (const [k, v] of Object.entries(raw)) {
      const key = String(k).toLowerCase();
      if (!FORBIDDEN_HEADERS.has(key) && !key.startsWith('sec-') && typeof v === 'string' && v) {
        out[key] = v;
      }
    }
    return out;
  }

  function readDatasetJson(attr) {
    try {
      return JSON.parse(document.documentElement.dataset[attr] || 'null');
    } catch {
      return null;
    }
  }

  function buildRpcHeaders(auth, authUser, extraHeaders) {
    const headers = {
      accept: '*/*',
      'content-type': 'application/json+protobuf',
      'x-user-agent': 'grpc-web-javascript/0.1',
      ...sanitizeCapturedHeaders(extraHeaders),
      authorization: auth,
      'x-goog-authuser': authUser,
    };
    if (!headers['x-goog-api-key']) {
      const key = getRpcApiKey();
      if (key) headers['x-goog-api-key'] = key;
    }
    return headers;
  }

  async function postRpc(url, headers, body, label) {
    let r;
    try {
      r = await fetch(url, { method: 'POST', credentials: 'include', headers, body });
    } catch (error) {
      throw new Error(`${label} (сеть/CORS): ${(error && error.message) || error}`);
    }
    if (!r.ok) {
      const snippet = (await r.text().catch(() => '')).replace(/\s+/g, ' ').slice(0, 160);
      throw new Error(`${label} → HTTP ${r.status}${snippet ? ` ${snippet}` : ''}`);
    }
    return r.json();
  }

  // POST к RPC MakerSuite. Строгая проверка response.ok до разбора тела.
  async function callMakerSuiteRpc(method, body) {
    const auth = await buildSapisidAuth();
    if (!auth) throw new Error('нет SAPISID-кук — RPC-авторизация невозможна');
    const captured = readDatasetJson('aissRpcHeaders');
    const headers = buildRpcHeaders(auth, getAuthUser(), captured);
    return postRpc(RPC_BASE + method, headers, JSON.stringify(body), method);
  }

  function extractBearerToken(resp) {
    const list = Array.isArray(resp) ? resp : [resp];
    const strict = list.find((v) => typeof v === 'string' && /^ya29\.[A-Za-z0-9._-]+$/.test(v));
    if (strict) return strict;
    return list.find((v) => typeof v === 'string' && /^[A-Za-z0-9._-]{60,}$/.test(v)) || null;
  }

  // Кэш ya29-токена в памяти замыкания (НЕ в dataset): привязка к authUser + TTL.
  let cache = { token: null, authUser: null, expiresAt: 0 };
  async function getFreshDriveBearer({ forceRefresh } = {}) {
    const authUser = getAuthUser();
    const now = Date.now();
    if (!forceRefresh && cache.token && cache.authUser === authUser && now < cache.expiresAt) return cache.token;

    const auth = await buildSapisidAuth();
    if (!auth) throw new Error('нет SAPISID-кук — RPC-авторизация невозможна');

    const req = readDatasetJson('aissTokenReq');
    const rpcHeaders = readDatasetJson('aissRpcHeaders');
    const capturedHeaders = (req && req.headers) || rpcHeaders || null;
    const url = (req && req.url) || RPC_BASE + 'GenerateAccessToken';
    const body = (req && req.body) || JSON.stringify(['users/me']);

    const attempts = [];
    if (capturedHeaders) attempts.push({ url, headers: buildRpcHeaders(auth, authUser, capturedHeaders), body });
    attempts.push({ url: RPC_BASE + 'GenerateAccessToken', headers: buildRpcHeaders(auth, authUser, null), body });

    let resp = null;
    let lastError = null;
    for (const attempt of attempts) {
      try {
        resp = await postRpc(attempt.url, attempt.headers, attempt.body, 'GenerateAccessToken');
        lastError = null;
        break;
      } catch (error) {
        lastError = error;
      }
    }
    if (lastError) throw lastError;

    const token = extractBearerToken(resp);
    if (!token) throw new Error('GenerateAccessToken не вернул ya29-токен');
    cache = { token, authUser, expiresAt: now + TOKEN_TTL_MS };
    return token;
  }

  // Канонический Drive JSON через фоновый слой (host_permissions без CORS).
  // Один авто-повтор с forceRefresh при HTTP 401.
  async function fetchDriveDocument(id, { forceRefresh } = {}) {
    const token = await getFreshDriveBearer({ forceRefresh });
    const protocol = await getProtocol();
    let response;
    try {
      response = await chrome.runtime.sendMessage({
        type: protocol.MSG.FETCH_DRIVE_WITH_TOKEN,
        fileId: id,
        token,
      });
    } catch (error) {
      throw new Error(`Drive (фон): ${(error && error.message) || error}`);
    }
    if (response && response.ok) return response.data;
    const errText = (response && response.error) || 'фон не ответил';
    const is401 = (response && response.status === 401) || /\bHTTP 401\b/.test(errText);
    if (is401 && !forceRefresh) {
      cache = { token: null, authUser: null, expiresAt: 0 };
      return fetchDriveDocument(id, { forceRefresh: true });
    }
    throw new Error(`Drive (Bearer): ${errText}`);
  }

  window.__aissRpc = { getAuthUser, getRpcApiKey, callMakerSuiteRpc, getFreshDriveBearer, fetchDriveDocument };
})();