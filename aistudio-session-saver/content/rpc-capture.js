// MAIN world, document_start, только верхний фрейм. Минимальный захват
// безопасных заголовков RPC-запросов MakerSuite (fetch + XMLHttpRequest) в
// dataset: без чтения/клонирования тел ответов и без сохранения authorization.
(function () {
  'use strict';
  if (window.top !== window) return;

  const TOKEN_RPC_RE = /\/GenerateAccessToken(?:\?|$)/;
  const RPC_HOST_RE = /^https:\/\/alkalimakersuite-pa\.clients6\.google\.com\/\$rpc\//;
  const SKIP_HEADERS = new Set([
    'authorization',
    'cookie',
    'host',
    'origin',
    'referer',
    'content-length',
    'user-agent',
    'x-origin',
  ]);

  function resolveUrl(input) {
    try {
      const raw =
        typeof input === 'string'
          ? input
          : input instanceof URL
            ? input.href
            : (input && input.url) || '';
      return raw ? new URL(raw, location.href).href : '';
    } catch {
      return '';
    }
  }

  function collectHeaders(source, target) {
    if (!source) return;
    try {
      new Headers(source).forEach((value, name) => {
        const key = String(name).toLowerCase();
        if (!SKIP_HEADERS.has(key) && !key.startsWith('sec-')) target[key] = value;
      });
    } catch { /* не критично */ }
  }

  function recordRpcRequest(url, headers, body) {
    if (!url) return;
    if (TOKEN_RPC_RE.test(url)) {
      const payload = { url, headers };
      if (typeof body === 'string' && body) payload.body = body;
      document.documentElement.dataset.aissTokenReq = JSON.stringify(payload);
    } else if (RPC_HOST_RE.test(url) && headers && Object.keys(headers).length) {
      document.documentElement.dataset.aissRpcHeaders = JSON.stringify(headers);
    }
  }

  const origFetch = window.fetch;
  window.fetch = function patchedFetch(...args) {
    try {
      const first = args[0];
      const init = args[1];
      const url = resolveUrl(first);
      if (TOKEN_RPC_RE.test(url) || RPC_HOST_RE.test(url)) {
        const headers = {};
        if (first && typeof first === 'object' && first.headers) collectHeaders(first.headers, headers);
        if (init && init.headers) collectHeaders(init.headers, headers);
        const body = init && typeof init.body === 'string' ? init.body : null;
        recordRpcRequest(url, headers, body);
      }
    } catch { /* не критично */ }
    return origFetch.apply(this, args);
  };

  const XHR = XMLHttpRequest.prototype;
  const origOpen = XHR.open;
  const origSetHeader = XHR.setRequestHeader;
  const origSend = XHR.send;

  XHR.open = function patchedOpen(method, url, ...rest) {
    try {
      this.__aissUrl = resolveUrl(url);
      this.__aissHeaders = {};
    } catch { /* не критично */ }
    return origOpen.call(this, method, url, ...rest);
  };

  XHR.setRequestHeader = function patchedSetHeader(name, value) {
    try {
      if (this.__aissHeaders && name) {
        const key = String(name).toLowerCase();
        if (!SKIP_HEADERS.has(key) && !key.startsWith('sec-')) {
          this.__aissHeaders[key] = String(value);
        }
      }
    } catch { /* не критично */ }
    return origSetHeader.call(this, name, value);
  };

  XHR.send = function patchedSend(body) {
    try {
      if (this.__aissUrl && (TOKEN_RPC_RE.test(this.__aissUrl) || RPC_HOST_RE.test(this.__aissUrl))) {
        recordRpcRequest(this.__aissUrl, this.__aissHeaders || {}, typeof body === 'string' ? body : null);
      }
    } catch { /* не критично */ }
    return origSend.call(this, body);
  };
})();