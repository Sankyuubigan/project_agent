// ISOLATED world, все фреймы: мост MAIN ↔ background. Захваты уходят в фон —
// фон единое хранилище последнего захвата. Кнопка живёт только в верхнем фрейме.
(async function () {
  'use strict';
  const isTopFrame = window.top === window;
  let PROTOCOL;
  try {
    PROTOCOL = await (await fetch(chrome.runtime.getURL('shared/protocol.json'))).json();
  } catch (error) {
    // Тишина запрещена (core §2.2): фон пишет любой неизвестный type в лог как
    // ошибку («Неизвестный тип сообщения: …»), поэтому причина едет внутри type.
    console.error('[AISS bridge] не удалось прочитать protocol.json:', error);
    chrome.runtime
      .sendMessage({ type: `bridge-boot-failed: не прочитан protocol.json: ${(error && error.message) || error}` })
      .catch(() => {});
    if (isTopFrame) {
      const fail = document.createElement('button');
      fail.id = 'aiss-save-btn';
      fail.type = 'button';
      fail.disabled = true;
      fail.textContent = '⚠ Ошибка инициализации (логи в popup)';
      fail.dataset.state = 'error';
      (document.body || document.documentElement).appendChild(fail);
    }
    return;
  }
  const OTHER_SAMPLE = 5; // (совместимость) в debug: первый «не-кандидат» и далее каждый N-й

  let debugMode = false;
  let button = null;

  // Debug-флаг для MAIN world передаётся через dataset (общий для миров) в каждом фрейме.
  function applyDebugFlag(withBootLog) {
    chrome.storage.local.get(PROTOCOL.STORAGE_KEYS.DEBUG).then((stored) => {
      debugMode = !!stored[PROTOCOL.STORAGE_KEYS.DEBUG];
      document.documentElement.dataset.aissDebug = debugMode ? '1' : '0';
      if (withBootLog) {
        forwardLog('info', `bridge запущен [${isTopFrame ? 'top' : 'frame'}] ${location.href.slice(0, 100)}, debug=${debugMode}`);
      }
    });
  }
  applyDebugFlag(true);
  chrome.storage.onChanged.addListener((changes, area) => {
    if (area === 'local' && changes[PROTOCOL.STORAGE_KEYS.DEBUG]) applyDebugFlag(false);
  });

  // Зонд SSR: часть данных Google вшивает прямо в HTML (AF_initDataCallback), такие
  // ответы не проходят через fetch/XHR и невидимы для перехвата. Считаем размеры
  // таких скриптов (без содержимого) — если чат приходит SSR-ом, это сразу видно.
  if (isTopFrame) {
    setTimeout(() => {
      if (!debugMode) return;
      try {
        const scripts = [...document.querySelectorAll('script')].filter((node) =>
          (node.textContent || '').includes('AF_initDataCallback')
        );
        const total = scripts.reduce((sum, node) => sum + node.textContent.length, 0);
        forwardLog('info', `SSR-скрипты с данными: ${scripts.length} шт, ${total} байт суммарно (AF_initDataCallback)`);
      } catch (error) {
        forwardLog('warn', `SSR-зонд не сработал: ${(error && error.message) || error}`);
      }
    }, 3000);
  }

  function forwardLog(level, message) {
    chrome.runtime.sendMessage({ type: PROTOCOL.MSG.LOG, level, message }).catch(() => {});
  }

  function setState(next) {
    if (button) button.dataset.state = next;
  }

  if (!isTopFrame) return; // кнопка и UI — только в верхнем фрейме

  button = document.createElement('button');
  button.id = 'aiss-save-btn';
  button.type = 'button';
  button.title = 'Сохранить сессию AI Studio целиком (JSON из данных сайта)';
  button.textContent = '💾 Сохранить сессию';
  button.addEventListener('click', saveSession);
  mountButton();

  function mountButton() {
    if (document.body) document.body.appendChild(button);
    else setTimeout(mountButton, 500);
  }

  function backToBase() {
    setTimeout(() => setState('idle'), 2500);
  }

  // --- прямое получение чистого файла чата с Drive ---
  // URL чата /prompts/<id> — это ID файла на Drive (папка «Google AI Studio»);
  // сайт сам ходит в content.googleapis.com с cookie-авторизацией и публичным key,
  // который перехватчик публикует через dataset. Контент-скрипт шлёт fetch с теми
  // же cookie-ами (network-контекст у контент-скрипта — страницы), CORS разрешён.
  // Без якоря ^: чат живёт в /prompts/<id>, /u/<N>/prompts/<id> и /app/u/<N>/prompts/<id>
  // (реальные URL из логов юзера, аккаунты u/0…u/5). new_chat — новый пустой чат,
  // не файл на Drive.
  const PROMPT_URL_RE = /\/prompts\/([A-Za-z0-9_-]+)/;
  const DRIVE_TIMEOUT_MS = 60000;

  function promptId() {
    const match = PROMPT_URL_RE.exec(location.pathname);
    return match && match[1] !== 'new_chat' ? match[1] : null;
  }

  // Фон скачивает файл сам под OAuth-токеном добавленного аккаунта (Источник 3).
  async function fetchViaBackground(id) {
    const response = await chrome.runtime
      .sendMessage({ type: PROTOCOL.MSG.DOWNLOAD_BY_ID, fileId: id })
      .catch(() => null);
    if (response && response.ok) return response.data;
    throw new Error((response && response.error) || 'фон не ответил');
  }

  // Единый источник контента чата (SSOT для всех кнопок). Без гадания и без F5:
  //   Источник 1 — Drive JSON через свежий ya29-токен (makersuite-rpc.js, в памяти,
  //     GenerateAccessToken с живым SAPISIDHASH + 1 авто-ретрай на 401);
  //   Источник 3 — OAuth фона (только если в расширении добавлен аккаунт).
  // Источник 2 (ResolveDriveResource) не реализован: сайт его не вызывает, формат
  // ненаблюдаем — гадать запрещено. Источник 1 доказанно работает (калибровка 200).
  async function fetchPromptContent() {
    const id = promptId();
    if (!id) {
      const onChatPage = PROMPT_URL_RE.test(location.pathname);
      throw new Error(
        onChatPage
          ? 'это новый пустой чат — сохранять пока нечего'
          : 'Открой чат (адрес aistudio.google.com/prompts/…), тогда сохранится именно он'
      );
    }
    const rpc = window.__aissRpc;
    if (!rpc) throw new Error('транспорт makersuite-rpc.js не загрузился');
    const failures = [];
    try {
      return await rpc.fetchDriveDocument(id);
    } catch (error) {
      failures.push(`Drive (свежий ya29) — ${String((error && error.message) || error)}`);
      if (debugMode) forwardLog('info', `Источник 1 не сработал: ${failures[failures.length - 1]}`);
    }
    try {
      return await fetchViaBackground(id);
    } catch (error) {
      failures.push(`OAuth фона — ${String((error && error.message) || error)}`);
    }
    throw new Error(`Сохранить не удалось ни одним способом. ${failures.join('; ')}`);
  }

  // Общий разбор файла чата — SSOT для конверта сессии (buildEnvelope) и панели
  // «Ответы» (response-ui.js через window.__aissApi). messages — читаемая часть
  // без мыслей (isThought-чанков) со счётчиками; null, если это не JSON или не
  // формат чата AI Studio. Чистка оригинала от мусора Google — отдельно, в конверте.
  function parseMessages(originalText) {
    let parsed;
    try {
      parsed = JSON.parse(originalText);
    } catch {
      return null; // не JSON
    }
    const chunks = parsed && parsed.chunkedPrompt && Array.isArray(parsed.chunkedPrompt.chunks)
      ? parsed.chunkedPrompt.chunks
      : null;
    if (!chunks) return null; // не формат чата AI Studio
    // Мысли модели (isThought) в читаемую часть не попадают (решение юзера:
    // «мысли лишние») — только счётчики в stats и cleaned.removedThoughts.
    const thoughtCount = chunks.filter((chunk) => chunk.isThought).length;
    const messages = chunks
      .filter((chunk) => !chunk.isThought)
      .map((chunk, index) => ({
        index,
        role: chunk.role || '?',
        chars: (chunk.text || '').length,
        ...(chunk.errorMessage ? { error: chunk.errorMessage } : {}),
        // Заблокированные генерации в Drive JSON приходят без errorMessage:
        // пустой текст + finishReason вроде PROHIBITED_CONTENT — показываем как есть.
        ...(chunk.finishReason && chunk.finishReason !== 'STOP' ? { finishReason: chunk.finishReason } : {}),
        ...(chunk.driveDocument && chunk.driveDocument.id ? { attachmentId: chunk.driveDocument.id } : {}),
        text: chunk.text || '',
      }));
    const stats = {
      messages: messages.length,
      user: messages.filter((m) => m.role === 'user').length,
      model: messages.filter((m) => m.role === 'model').length,
      attachments: messages.filter((m) => m.attachmentId).length,
      thoughts: thoughtCount,
      // Провал = errorMessage ИЛИ пустой ответ модели (finishReason PROHIBITED_CONTENT и т.п.)
      failedGenerations: messages.filter((m) => m.error || (m.role === 'model' && !m.text)).length,
      totalChars: messages.reduce((sum, m) => sum + m.chars, 0),
      hasSystemInstruction: !!(parsed.systemInstruction && Object.keys(parsed.systemInstruction).length),
    };
    const pending = parsed.chunkedPrompt.pendingInputs;
    if (Array.isArray(pending) && pending.length) stats.unsentDrafts = pending.length;
    return { parsed, chunks, thoughtCount, messages, stats };
  }

  // Конверт: счётчики и читаемые сообщения наверху, ниже — копия оригинала в
  // «чистом режиме» (решение юзера): все сообщения на месте, но без мыслей
  // (isThought-чанки), подписей thoughtSignature и стриминговых дублей parts[].text
  // (склейка частей проверяется: равна chunk.text — удаляем, иначе части остаются).
  function buildEnvelope(originalText, driveFile) {
    const data = parseMessages(originalText);
    if (!data) return originalText; // не JSON или не формат чата — сохраняем как есть
    const { parsed, chunks, thoughtCount, messages, stats } = data;

    // Чистый режим: все сообщения остаются, из копии оригинала убираем мысли
    // (isThought-чанки целиком) и мусор Google: thoughtSignature (крипто-блобы,
    // ~77% размера) и parts[].text — стриминг-дубли chunk.text. Если склейка
    // parts ≠ text — части оставляем (снимаем только подписи): потеря текста
    // невозможна. Размер исходника до чистки фиксируем в cleaned.rawChars.
    let removedSignatureChars = 0;
    let removedDuplicateChars = 0;
    const cleanChunks = [];
    for (const chunk of chunks) {
      if (chunk.isThought) continue;
      const clean = { ...chunk };
      if (typeof clean.thoughtSignature === 'string') {
        removedSignatureChars += clean.thoughtSignature.length;
        delete clean.thoughtSignature;
      }
      if (Array.isArray(clean.parts)) {
        const joined = clean.parts
          .filter((part) => part && typeof part.text === 'string')
          .map((part) => part.text)
          .join('');
        for (const part of clean.parts) {
          if (part && typeof part.thoughtSignature === 'string') {
            removedSignatureChars += part.thoughtSignature.length;
          }
        }
        if (clean.text != null && joined === clean.text) {
          removedDuplicateChars += joined.length;
          delete clean.parts;
        } else {
          clean.parts = clean.parts.map((part) => {
            const stripped = { ...part };
            delete stripped.thoughtSignature;
            delete stripped.thought;
            return stripped;
          });
        }
      }
      cleanChunks.push(clean);
    }
    const cleanedOriginal = { ...parsed, chunkedPrompt: { ...parsed.chunkedPrompt, chunks: cleanChunks } };
    return JSON.stringify(
      {
        savedBy: `AI Studio Session Saver v${chrome.runtime.getManifest().version}`,
        savedAt: new Date().toISOString(),
        source: driveFile.url,
        driveFile: { id: driveFile.id, name: driveFile.name },
        cleaned: {
          removedThoughts: thoughtCount,
          removedSignatureChars,
          removedDuplicateChars,
          rawChars: originalText.length,
        },
        stats,
        messages,
        original: cleanedOriginal,
      },
      null,
      2
    );
  }

  // Кнопка не может висеть вечно: если фон не ответил за таймаут — честная ошибка.
  const SAVE_TIMEOUT_MS = 15000;
  function withTimeout(promise, ms, message) {
    const timeout = new Promise((_, reject) => setTimeout(() => reject(new Error(message)), ms));
    timeout.catch(() => {}); // проигравшая сторона race не должна давать unhandled rejection
    return Promise.race([promise, timeout]);
  }

  async function saveSession() {
    if (button.dataset.state === 'saving') return;
    setState('saving');
    try {
      // Чистый путь: сам запрашиваем файл чата у Drive (JSON без RPC-обёртки).
      const content = await withTimeout(fetchPromptContent(), DRIVE_TIMEOUT_MS, 'Drive не ответил за 60 с');
      const response = await withTimeout(
        chrome.runtime.sendMessage({
          type: PROTOCOL.MSG.SAVE_SESSION,
          payload: {
            text: buildEnvelope(content.text, content),
            url: content.url,
            // Имя чата может содержать «/» — схлопываем, иначе split('/') в
            // downloads.js сделает лишние папки → Invalid filename.
            name: String(content.name || '').replace(/[\\/]+/g, ' ').trim(),
          },
        }),
        SAVE_TIMEOUT_MS,
        'фон не ответил за 15 с — см. вкладку «Логи» в popup'
      );
      if (!response || !response.ok) throw new Error((response && response.error) || 'фоновый слой не ответил');
      setState('saved');
      button.title = `Сохранено: ${response.data.filename}`;
      backToBase();
    } catch (error) {
      setState('error');
      reportError(`Сохранение не удалось: ${(error && error.message) || error}`);
      backToBase();
    }
  }

  function reportError(message) {
    console.error('[AISS bridge]', message);
    forwardLog('error', message);
  }

  // Popup «Сохранить сейчас» шлёт SAVE_NOW активной вкладке — запускаем тот же
  // saveSession(), что и кнопка на странице (единый пайплайн, без LAST_CAPTURE).
  chrome.runtime.onMessage.addListener((msg) => {
    if (msg && msg.type === PROTOCOL.MSG.SAVE_NOW) {
      saveSession();
      return false;
    }
    return false;
  });

  // API для content/response-ui.js (тот же ISOLATED world, скрипт грузится после
  // моста): единственная точка входа в фетч и разбор — SSOT, дублей в UI нет.
  window.__aissApi = {
    fetchPromptContent,
    parseMessages,
    promptId,
    log: forwardLog,
    debug: () => debugMode,
  };
})();
