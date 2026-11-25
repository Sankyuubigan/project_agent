// ISOLATED world, только верхний фрейм: панель «Ответы» — сохранение ОДНОГО
// ответа модели в markdown (PRP: tasks/prp-save-answer-md.md). Сеть и разбор
// чата — только через window.__aissApi моста (SSOT); здесь только UI.
// Все вставки через textContent — данные чатов не исполняются и не попадают
// в логи (в панели это интерфейс для юзера, не журнал).
(async function () {
  'use strict';
  // Скрипт грузится с all_frames:true — UI и тянем API только в верхнем фрейме,
  // иначе в каждом скрытом iframe 5 с висит поллинг __aissApi (баг v0.1.24).
  if (window.top !== window) return;
  let PROTOCOL;
  try {
    PROTOCOL = await (await fetch(chrome.runtime.getURL('shared/protocol.json'))).json();
  } catch (error) {
    console.error('[AISS answers] не удалось прочитать protocol.json:', error);
    return;
  }

  // Мост — асинхронный IIFE и может ещё не опубликовать API: ждём до 5 с (полл).
  async function waitForApi(attemptsLeft = 50) {
    if (window.__aissApi) return window.__aissApi;
    if (attemptsLeft <= 0) return null;
    await new Promise((resolve) => setTimeout(resolve, 100));
    return waitForApi(attemptsLeft - 1);
  }

  const api = await waitForApi();
  if (!api) {
    console.warn('[AISS answers] мост не поднялся за 5 с — панель «Ответы» недоступна');
    return;
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  const answersButton = document.createElement('button');
  answersButton.id = 'aiss-answers-btn';
  answersButton.type = 'button';
  answersButton.title = 'Сохранить один ответ нейросети в markdown (файл в загрузках)';
  answersButton.textContent = '📄 Ответы';
  answersButton.dataset.state = 'idle';
  (document.body || document.documentElement).appendChild(answersButton);

  const sessionMdButton = document.createElement('button');
  sessionMdButton.id = 'aiss-session-md-btn';
  sessionMdButton.type = 'button';
  sessionMdButton.title = 'Сохранить ВСЮ сессию целиком в один markdown-файл (без мыслей)';
  sessionMdButton.textContent = '📝 Сессия в .md';
  sessionMdButton.dataset.state = 'idle';
  (document.body || document.documentElement).appendChild(sessionMdButton);
  sessionMdButton.addEventListener('click', saveSessionMd);

  const panel = document.createElement('div');
  panel.id = 'aiss-answers-panel';
  panel.hidden = true;
  document.body.appendChild(panel);

  // Метка открытия: закрытие/переоткрытие обнуляет результат фетча в полёте.
  let openToken = 0;

  answersButton.addEventListener('click', () => {
    if (panel.hidden) openPanel();
    else closePanel();
  });

  document.addEventListener('click', (event) => {
    if (panel.hidden) return;
    if (panel.contains(event.target) || answersButton.contains(event.target)) return;
    closePanel();
  });

  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && !panel.hidden) closePanel();
  });

  function closePanel() {
    panel.hidden = true;
    answersButton.dataset.state = 'idle';
    openToken += 1; // фетч в полёте — его результат никому не нужен
  }

  function flash(text, isError) {
    let status = panel.querySelector('.aiss-panel-status');
    if (!status) {
      status = el('div', 'aiss-panel-status', '');
      panel.prepend(status);
    }
    status.textContent = text;
    status.classList.toggle('aiss-panel-error', !!isError);
  }

  // Первая непустая строка как превью (только UI, в логи не едет).
  function preview(text, chars) {
    const first = text.split('\n').find((line) => line.trim()) || '';
    return `${first.trim().slice(0, 60)}… (${chars} симв.)`;
  }

  async function openPanel() {
    const token = ++openToken;
    panel.hidden = false;
    answersButton.dataset.state = 'loading';
    panel.replaceChildren(el('div', 'aiss-panel-title', 'Ответы нейросети'), el('div', 'aiss-panel-status', 'Загружаю файл чата с Drive…'));
    try {
      const content = await api.fetchPromptContent();
      const data = api.parseMessages(content.text);
      if (!data) throw new Error('файл чата не разобрался: не формат AI Studio');
      const modelMessages = data.messages.filter((m) => m.role === 'model');
      if (!modelMessages.length) throw new Error('ответов модели в чате нет');
      if (token !== openToken) return; // панель уже закрыли — рисовать некуда
      answersButton.dataset.state = 'idle';
      renderList(modelMessages, content);
      api.log('info', `панель «Ответы»: ${modelMessages.length} ответов модели из ${data.messages.length} сообщений`);
    } catch (error) {
      if (token !== openToken) return;
      answersButton.dataset.state = 'error';
      const message = String((error && error.message) || error);
      panel.replaceChildren(el('div', 'aiss-panel-title', 'Ответы нейросети'), el('div', 'aiss-panel-status aiss-panel-error', `Не получилось: ${message}`));
      api.log('error', `панель «Ответы»: ${message}`);
    }
  }

  function renderList(modelMessages, content) {
    const rows = modelMessages.map((message, i) => {
      const num = String(i + 1).padStart(2, '0');
      const row = el('button', 'aiss-answer-row');
      row.type = 'button';
      const empty = !message.text;
      row.textContent = empty
        ? `${num}. (пустой ответ${message.finishReason ? `, ${message.finishReason}` : ''})`
        : `${num}. ${preview(message.text, message.chars)}`;
      row.title = empty
        ? 'Пустой ответ — сохранять нечего'
        : `Сохранить ответ ${num} (${message.chars} символов) в .md`;
      if (empty) row.disabled = true;
      row.addEventListener('click', async () => {
        row.disabled = true;
        try {
          await saveAnswer(message, num, content);
        } finally {
          row.disabled = false;
        }
      });
      return row;
    });
    panel.replaceChildren(el('div', 'aiss-panel-title', 'Ответы нейросети — клик сохраняет в .md'), ...rows);
  }

  async function saveAnswer(message, num, content) {
    // Имя чата — заголовок из AI Studio; оно может содержать «/» (напр. «archive/»).
    // В name этот «/» иначе стал бы разделителем папок и ломал путь → chrome.downloads
    // «Invalid filename». Схлопываем разделители, оставляя заголовок одной папкой.
    const chatName = String(content.name || '').replace(/[\\/]+/g, ' ').trim() || `чат-${api.promptId()}`;
    try {
      const response = await chrome.runtime.sendMessage({
        type: PROTOCOL.MSG.SAVE_RESPONSE_MD,
        text: message.text,
        folder: chatName,
        name: `${num}-ответ`,
        source: content.url,
      });
      if (!response || !response.ok) throw new Error((response && response.error) || 'фон не ответил');
      flash(`✓ Сохранено: ${response.data.filename}`, false);
      api.log('info', `ответ ${num} (${message.chars} симв.) сохранён в ${response.data.filename}`);
    } catch (error) {
      const message = String((error && error.message) || error);
      flash(`Ответ ${num}: ${message}`, true);
      api.log('error', `сохранение ответа ${num} не удалось: ${message}`);
    }
  }

  // Вся сессия целиком в один markdown (prp-session-md.md): шапка + секции
  // 👤/🤖. Мысли отфильтрованы в parseMessages; пустые/ошибочные генерации —
  // видимые маркеры, не тишина (§2.2). Тексты как есть — это и есть их md.
  function buildSessionMd(data, content) {
    const header = [
      `# ${content.name || 'Сессия AI Studio'}`,
      '',
      `> Экспорт сессии AI Studio · ${new Date().toLocaleString('ru-RU')} · AI Studio Session Saver v${chrome.runtime.getManifest().version}`,
      '',
    ];
    const sections = data.messages.map((m) => {
      const label = m.role === 'user' ? '👤 Пользователь' : m.role === 'model' ? '🤖 Модель' : `❓ ${m.role || '?'}`;
      const emptyLabel = m.role === 'user' ? 'пустое сообщение' : 'пустой ответ';
      let body = m.text;
      if (!body) {
        body = m.error
          ? `_(ошибка генерации: ${m.error})_`
          : `_(${emptyLabel}${m.finishReason ? ` — ${m.finishReason}` : ''})_`;
      } else if (m.error) {
        body = `${body}\n\n_(ошибка генерации: ${m.error})_`;
      }
      return [`## ${label}`, '', body, ''];
    });
    return [...header, ...sections.flat()].join('\n');
  }

  async function saveSessionMd() {
    if (sessionMdButton.dataset.state === 'loading') return;
    sessionMdButton.dataset.state = 'loading';
    try {
      const content = await api.fetchPromptContent();
      const data = api.parseMessages(content.text);
      if (!data) throw new Error('файл чата не разобрался: не формат AI Studio');
      const model = data.messages.filter((m) => m.role === 'model').length;
      const user = data.messages.filter((m) => m.role === 'user').length;
      api.log('info', `сессия в md: ${data.messages.length} сообщений (model ${model}, user ${user})`);
      const response = await chrome.runtime.sendMessage({
        type: PROTOCOL.MSG.SAVE_RESPONSE_MD,
        text: buildSessionMd(data, content),
        name: String(content.name || '').replace(/[\\/]+/g, ' ').trim() || `чат-${api.promptId()}`,
        source: content.url,
      });
      if (!response || !response.ok) throw new Error((response && response.error) || 'фон не ответил');
      sessionMdButton.dataset.state = 'saved';
      sessionMdButton.title = `Сохранено: ${response.data.filename}`;
      api.log('info', `сессия сохранена в ${response.data.filename}`);
    } catch (error) {
      const message = String((error && error.message) || error);
      sessionMdButton.dataset.state = 'error';
      sessionMdButton.title = `Ошибка: ${message}`;
      api.log('error', `сохранение сессии в md не удалось: ${message}`);
    } finally {
      setTimeout(() => {
        const state = sessionMdButton.dataset.state;
        if (state === 'saved' || state === 'error') sessionMdButton.dataset.state = 'idle';
      }, 2500);
    }
  }
})();
