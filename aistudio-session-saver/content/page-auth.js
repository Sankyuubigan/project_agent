// ISOLATED world: «свежий токен» — повтор RPC GenerateAccessToken страницы.
// Захваченные у страницы Bearer-токены живут ~1 час, а страница зовёт RPC один
// раз на загрузку (диагноз 19.11.25: «сохранение работает только после F5»).
// Мы запоминаем ЗАПРОС этого RPC (dataset.aissTokenReq, пишет main-hook) и
// повторяем его с СОБСТВЕННОЙ свежей SAPISIDHASH-подписью: той же, которой
// страница авторизует свои RPC (Drive API такую подпись отвергает — проверено
// логом 03:26:44 — но RPC-бэкенду clients6 она подходит). Новый Bearer кладём
// обратно в dataset.aissPageToken — следующие сохранения снова идут по быстрым
// страничным кандидатам без повторов RPC.
(function () {
  'use strict';

  // SAPISIDHASH <unix>_<sha1("<sapisid> <unix> <origin>")> — формат Google
  // (итерации 10/12: не HMAC, простой SHA-1 склейки; WebCrypto SHA-1).
  async function sapisidHashHeader(sapisid) {
    const unix = Math.floor(Date.now() / 1000);
    const data = new TextEncoder().encode(`${sapisid} ${unix} ${location.origin}`);
    const digest = await crypto.subtle.digest('SHA-1', data);
    const hex = [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
    return `SAPISIDHASH ${unix}_${hex}`;
  }

  // SAPISID не HttpOnly — Google сам считает подпись в JS страницы. Какое из
  // имён живёт в браузере — зависит от профиля: пробуем все три известных.
  function readSapisid() {
    for (const name of ['SAPISID', '__Secure-3PAPISID', '__Secure-1PAPISID']) {
      const match = document.cookie.match(new RegExp(`(?:^|\\s)${name}=([^;]+)`));
      if (match) return decodeURIComponent(match[1]);
    }
    return null;
  }

  // Ответ RPC такой же, как у capturePageToken в main-hook: массив со строкой-
  // токеном (лог 23:26:40: array×1[0]=string(270)); голая длинная строка тоже
  // принимается — на всякий будущий формат.
  function parseToken(text) {
    try {
      const parsed = JSON.parse(text);
      if (Array.isArray(parsed)) {
        return parsed.find((v) => typeof v === 'string' && v.length >= 50) || null;
      }
      return typeof parsed === 'string' && parsed.length >= 50 ? parsed : null;
    } catch {
      return null;
    }
  }

  // Повтор запроса с подменой authorization; остальные заголовки — захваченные
  // у страницы (content-type, x-goog-*). Куки браузер приложит сам.
  async function replay(request, authorization) {
    const response = await fetch(request.url, {
      method: 'POST',
      credentials: 'include',
      headers: { ...request.headers, authorization },
      body: request.body,
    });
    const token = parseToken(await response.text());
    if (!token) throw new Error(`RPC ответил без токена (HTTP ${response.status})`);
    return token;
  }

  // Публичный API: возвращает 'Bearer <токен>' или кидает честную ошибку со
  // всеми причинами (§2.2).
  async function freshBearer() {
    let request;
    try {
      request = JSON.parse(document.documentElement.dataset.aissTokenReq || 'null');
    } catch {
      request = null;
    }
    if (!request || typeof request.body !== 'string' || !request.body) {
      throw new Error('страница не вызывала GenerateAccessToken (тело не захвачено) — повторить не из чего');
    }
    if (!/^https:\/\//.test(String(request.url))) {
      throw new Error('в захваченном запросе нет корректного URL');
    }
    const attempts = [];
    const sapisid = readSapisid();
    if (sapisid) {
      attempts.push({ label: 'свежая SAPISIDHASH из куки', auth: await sapisidHashHeader(sapisid) });
    }
    const captured = request.headers && request.headers.authorization;
    if (captured) attempts.push({ label: 'подпись страницы как есть', auth: captured });
    if (!attempts.length) {
      throw new Error('нет ни SAPISID-куки, ни захваченного заголовка — повтор невозможен');
    }
    const failures = [];
    for (const attempt of attempts) {
      try {
        const token = await replay(request, attempt.auth);
        // Кэш: следующие сохранения идут по быстрым страничным кандидатам.
        document.documentElement.dataset.aissPageToken = token;
        document.documentElement.dataset.aissPageTokenAt = String(Date.now());
        return `Bearer ${token}`;
      } catch (error) {
        failures.push(`${attempt.label} — ${String((error && error.message) || error)}`);
      }
    }
    throw new Error(`повтор GenerateAccessToken не удался (${failures.join('; ')})`);
  }

  window.__aissPageAuth = { freshBearer };
})();
