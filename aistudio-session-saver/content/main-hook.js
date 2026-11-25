// MAIN world: обёртка fetch/XHR страницы. Никаких chrome.* API — наружу только
// DOM-событие 'aiss:capture' (имя берётся из capture-config.js через dataset).
(function () {
  'use strict';
  const config = window.__AISS_CONFIG; // задаётся capture-config.js, грузится раньше
  const stats = { inspected: 0, candidates: 0, published: 0, rejected: 0 };

  function debugOn() {
    return document.documentElement.dataset.aissDebug === '1';
  }

  function resolveUrl(value) {
    try {
      return new URL(typeof value === 'string' ? value : value && value.url, location.href).href;
    } catch {
      return '';
    }
  }

  function isCandidate(url) {
    return !!url && config.urlIncludes.some((part) => url.includes(part));
  }

  // Компактная структура БЕЗ значений: ключи объектов, размеры массивов и строк;
  // одиночные массивы разворачиваем на глубину 2 ($rpc заворачивает ответы в [ ... ]).
  // Содержимое чатов в лог не попадает (только длины и имена полей).
  function structureOf(value, depth) {
    try {
      if (Array.isArray(value)) {
        const head = `array×${value.length}`;
        return depth > 0 && value.length ? `${head}[0]=${structureOf(value[0], depth - 1)}` : head;
      }
      if (value && typeof value === 'object') {
        const keys = Object.keys(value);
        if (!keys.length) return '{}';
        const names = keys.length <= 10 ? keys.join(',') : `${keys.slice(0, 10).join(',')}…`;
        if (depth > 0 && keys.length === 1) return `{${names}}: ${structureOf(value[keys[0]], depth - 1)}`;
        return `{${names}}`;
      }
      if (typeof value === 'string') return `string(${value.length})`;
      return typeof value;
    } catch {
      return '?';
    }
  }

  // $rpc может отдавать содержимое файла base64-строкой внутри JSON: маркеры формы
  // ищем и в декодированных длинных base64-кувшинах (содержимое в лог не пишем).
  function hasDecodedMarkers(text) {
    const base64Run = /[A-Za-z0-9+/=_-]{1000,}/g;
    let match;
    while ((match = base64Run.exec(text)) !== null) {
      try {
        const decoded = atob(match[0].replace(/-/g, '+').replace(/_/g, '/'));
        if (config.shapeMarkers.some((marker) => decoded.includes(marker))) return true;
      } catch {
        // не base64 — пропускаем кусок
      }
    }
    return false;
  }

  // Разбор тела ответа: вердикт 'chat' | 'candidate' | 'other' | 'non-json' (debug).
  // Bearer-токен из ответа GenerateAccessToken: единственный токен страницы,
  // который Drive API может принять (SAPISIDHASH отвергнут по обоим вариантам —
  // лог 03:26:44: и захваченный, и свой, HTTP 401). Страница вызывает этот RPC
  // при каждой загрузке (был даже на чате без вложений, лог 03:07:43) и сама
  // пишет чат-файл на Drive — токен с drive-скоупом у неё есть. Значение в лог
  // никогда не попадает, только в dataset (как aissAuth).
  function capturePageToken(url, text) {
    if (!/GenerateAccessToken/.test(url)) return;
    try {
      const parsed = JSON.parse(text);
      const token = Array.isArray(parsed)
        ? parsed.find((v) => typeof v === 'string' && v.length >= 50)
        : typeof parsed === 'string' && parsed.length >= 50 ? parsed : null;
      if (token) document.documentElement.dataset.aissPageToken = token;
    } catch {
      // не критично
    }
  }

  // ЗАПРОС GenerateAccessToken запоминаем целиком (url+тело+заголовки, тело
  // маленькое): мост сможет ПОВТОРИТЬ этот RPC со свежей SAPISIDHASH-подписью,
  // когда захваченный Bearer протухнет — страница зовёт RPC один раз на загрузку,
  // а access-токены живут ~1 час (диагноз 19.11.25: «работает только после F5»).
  // Значения в лог не пишутся — только факт захвата (§ приватности).
  function captureTokenReq(url, init, body) {
    if (!/GenerateAccessToken/.test(url) || typeof body !== 'string' || !body || body.length > 100000) return;
    try {
      const headers = {};
      new Headers(init && init.headers).forEach((value, name) => { headers[name] = value; });
      document.documentElement.dataset.aissTokenReq = JSON.stringify({ url, body, headers });
    } catch {
      // не критично — стратегия повтора тогда честно скажет «не из чего»
    }
  }

  function handleBody(url, text, reqIds) {
    stats.inspected += 1;
    // Публичный web-key страницы (key= в URL запросов к googleapis) нужен мосту
    // для прямых запросов Drive; публикуем через dataset (общий для миров).
    try {
      const keyParam = new URL(url, location.href).searchParams.get('key');
      if (keyParam) document.documentElement.dataset.aissApiKey = keyParam;
    } catch {
      // невалидный URL — не критично
    }
    capturePageToken(url, text);
    if (!text || text.length > config.maxCaptureBytes) {
      stats.rejected += 1;
      return;
    }
    if (!isCandidate(url)) {
      if (debugOn()) publish({ url: url.slice(0, 500), size: text.length, verdict: 'other', capturedAt: Date.now() });
      return;
    }
    let parsed;
    try {
      parsed = JSON.parse(text);
    } catch {
      stats.rejected += 1;
      // Кандидат по URL, но не JSON — в debug это важно увидеть при калибровке.
      if (debugOn()) publish({ url: url.slice(0, 500), size: text.length, verdict: 'non-json', capturedAt: Date.now() });
      return;
    }
    if (!parsed || typeof parsed !== 'object') {
      stats.rejected += 1;
      return;
    }
    stats.candidates += 1;
    const markersHit =
      config.shapeMarkers.some((marker) => text.includes(marker)) || hasDecodedMarkers(text);
    const verdict = markersHit ? 'chat' : 'candidate';
    publish({
      url: url.slice(0, 500),
      size: text.length,
      verdict,
      capturedAt: Date.now(),
      text,
      shape: structureOf(parsed, 2),
      ...(reqIds && reqIds.length ? { reqIds } : {}),
    });
  }

  // ID-подобные токены из тела запроса RPC: только строки в кавычках (имена
  // ресурсов/ID, не содержимое). Нужны для диагностики «File not found»: если
  // ID из URL не равен ID файла на Drive — настоящий виден в запросе страницы.
  function idTokensFromBody(body) {
    if (typeof body !== 'string' || !body || body.length > 500000) return [];
    const tokens = new Set();
    const re = /"([A-Za-z0-9_/.-]{20,120})"/g;
    let match;
    while ((match = re.exec(body)) !== null) {
      tokens.add(match[1]);
      if (tokens.size >= 8) break;
    }
    return [...tokens];
  }

  // Заголовок с ДРАЙВОВОГО запроса страницы — единственный «страничный» вид
  // авторизации, который Drive API принимает доказанно (RPC-заголовки он
  // отвергает, логи 03:14:54/03:26:44). Для моста — тихая стратегия сохранения.
  function captureAuth(url, args) {
    if (!/^https:\/\/[a-z.-]*googleapis\.com\/drive\//.test(url)) return;
    try {
      const raw = (args[1] && args[1].headers) || (args[0] && args[0].headers);
      if (!raw) return;
      const auth = new Headers(raw).get('authorization');
      if (auth) document.documentElement.dataset.aissAuthDrive = auth;
    } catch {
      // не критично
    }
  }

  function publish(record) {
    stats.published += 1;
    window.dispatchEvent(new CustomEvent(config.events.capture, { detail: record }));
  }

  // fetch: клонируем ответ ДО того, как его прочитает страница (наши обработчики
  // подключены раньше, чем обработчики страницы, потому что обёртка стоит первой).
  const originalFetch = window.fetch;
  window.fetch = function patchedFetch(...args) {
    const url = resolveUrl(args[0]);
    captureAuth(url, args);
    captureTokenReq(url, args[1], args[1] && typeof args[1].body === 'string' ? args[1].body : null);
    let reqIds = null;
    if (isCandidate(url) && args[1] && typeof args[1].body === 'string') {
      const tokens = idTokensFromBody(args[1].body);
      if (tokens.length) reqIds = tokens;
    }
    const promise = originalFetch.apply(this, args);
    if (isCandidate(url) || debugOn()) {
      promise
        .then((response) => {
          const length = Number(response.headers.get('content-length') || 0);
          if (length > config.maxCaptureBytes) return;
          response
            .clone()
            .text()
            .then((text) => handleBody(url, text, reqIds))
            .catch(() => {});
        })
        .catch(() => {});
    }
    return promise;
  };

  // XMLHttpRequest: URL запоминаем в open, тело разбираем на load.
  const xhrProto = XMLHttpRequest.prototype;
  const originalOpen = xhrProto.open;
  const originalSend = xhrProto.send;
  const originalSetHeader = xhrProto.setRequestHeader;
  xhrProto.open = function patchedOpen(method, url, ...rest) {
    this.__aissUrl = resolveUrl(url);
    return originalOpen.call(this, method, url, ...rest);
  };
  xhrProto.setRequestHeader = function patchedSetHeader(name, value) {
    try {
      const url = this.__aissUrl || '';
      if (/GenerateAccessToken/.test(url)) {
        (this.__aissReqHeaders = this.__aissReqHeaders || {})[String(name)] = String(value);
      }
      if (
        String(name).toLowerCase() === 'authorization' &&
        /^https:\/\/[a-z.-]*googleapis\.com\/drive\//.test(url)
      ) {
        document.documentElement.dataset.aissAuthDrive = String(value);
      }
    } catch {
      // не критично
    }
    return originalSetHeader.call(this, name, value);
  };
  xhrProto.send = function patchedSend(...args) {
    captureTokenReq(this.__aissUrl || '', { headers: this.__aissReqHeaders || null }, typeof args[0] === 'string' ? args[0] : null);
    const reqIds = isCandidate(this.__aissUrl || '') ? idTokensFromBody(args[0]) : [];
    this.addEventListener('load', () => {
      try {
        if (!(isCandidate(this.__aissUrl) || debugOn())) return;
        // responseType 'json'/'arraybuffer'/'blob' раньше молча пропускались — а
        // часть клиентов страницы ходит именно так. Достаём текст из каждого типа.
        const type = this.responseType || 'text';
        if (type === 'text') {
          handleBody(this.__aissUrl, this.responseText, reqIds);
        } else if (type === 'json') {
          handleBody(this.__aissUrl, this.response == null ? '' : JSON.stringify(this.response), reqIds);
        } else if (type === 'arraybuffer') {
          handleBody(this.__aissUrl, new TextDecoder().decode(this.response), reqIds);
        } else if (type === 'blob') {
          this.response.text().then((text) => handleBody(this.__aissUrl, text, reqIds)).catch(() => {});
        }
      } catch (error) {
        console.warn('[AISS hook] ошибка разбора XHR:', error);
      }
    });
    return originalSend.apply(this, args);
  };

  console.info('[AISS hook] перехват fetch/XHR установлен');
})();
