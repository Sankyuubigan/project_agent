// Popup: вкладки «Сохранение», «Поиск», «Логи», «Настройки».
// Динамические строки вставляются через textContent (данные чатов/URL не исполняются).
(async function () {
  'use strict';
  const PROTOCOL = await (await fetch(chrome.runtime.getURL('shared/protocol.json'))).json();

  const $ = (selector) => document.querySelector(selector);

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined) node.textContent = text;
    return node;
  }

  async function send(type, extra) {
    const response = await chrome.runtime.sendMessage({ type, ...extra });
    if (!response) throw new Error('Фоновый слой не ответил');
    if (!response.ok) throw new Error(response.error);
    return response.data;
  }

  function flash(node, message, isError) {
    node.textContent = message;
    node.classList.toggle('error', !!isError);
    node.hidden = false;
  }

  // --- вкладки ---
  for (const tab of document.querySelectorAll('nav button')) {
    tab.addEventListener('click', () => {
      document.querySelectorAll('nav button').forEach((b) => b.classList.toggle('active', b === tab));
      document.querySelectorAll('main > section').forEach((section) => {
        section.hidden = section.id !== `tab-${tab.dataset.tab}`;
      });
      if (tab.dataset.tab === 'logs') renderLogs();
      if (tab.dataset.tab === 'save') renderStatus();
      if (tab.dataset.tab === 'search') renderAccounts();
    });
  }

  // --- Сохранение ---
  const saveResult = $('#save-result');

  // «Сохранить сейчас» дёргает сохранение АКТИВНОЙ вкладки AI Studio через тот же
  // пайплайн, что и кнопка на странице (SAVE_NOW → bridge.saveSession), а не мусор
  // из LAST_CAPTURE (пассивный захват удалён).
  $('#save-now').addEventListener('click', async () => {
    saveResult.hidden = true;
    try {
      const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
      if (!tab || !/^https:\/\/aistudio\.google\.com\//.test(tab.url || '')) {
        flash(saveResult, 'Открой вкладку чата AI Studio (aistudio.google.com/prompts/…)', true);
        return;
      }
      await chrome.tabs.sendMessage(tab.id, { type: PROTOCOL.MSG.SAVE_NOW });
      flash(saveResult, 'Команда на сохранение отправлена — результат на кнопке страницы и во вкладке «Логи»', false);
    } catch (error) {
      flash(saveResult, `Ошибка: ${error.message}`, true);
    }
  });

  async function renderStatus() {
    const debugStored = await chrome.storage.local.get(PROTOCOL.STORAGE_KEYS.DEBUG);
    $('#save-status').textContent =
      'Сохранение идёт из данных чата (свежий токен), без F5. Открой чат на aistudio.google.com и нажми кнопку на странице или «Сохранить сейчас».';
    $('#debug-toggle').checked = !!debugStored[PROTOCOL.STORAGE_KEYS.DEBUG];
  }

  $('#debug-toggle').addEventListener('change', async (event) => {
    await chrome.storage.local.set({ [PROTOCOL.STORAGE_KEYS.DEBUG]: event.target.checked });
    flash(saveResult, `Debug-режим ${event.target.checked ? 'включён' : 'выключен'} (перехваченные запросы — во вкладке «Логи»)`, false);
  });

  // --- Поиск ---
  const searchResult = $('#search-result');
  const accountsBox = $('#accounts');

  $('#add-account').addEventListener('click', async () => {
    $('#add-account').disabled = true;
    try {
      const email = await send(PROTOCOL.MSG.ADD_ACCOUNT);
      await renderAccounts();
      flash(searchResult, `Аккаунт добавлен: ${email}`, false);
    } catch (error) {
      flash(searchResult, `Не удалось добавить аккаунт: ${error.message}`, true);
    } finally {
      $('#add-account').disabled = false;
    }
  });

  async function renderAccounts() {
    accountsBox.replaceChildren();
    let accounts = [];
    try {
      accounts = await send(PROTOCOL.MSG.LIST_ACCOUNTS);
    } catch (error) {
      flash(searchResult, `Ошибка списка аккаунтов: ${error.message}`, true);
      return;
    }
    if (!accounts.length) {
      accountsBox.appendChild(el('div', 'muted', 'Аккаунты не добавлены'));
      return;
    }
    for (const account of accounts) {
      const row = el('div', 'account-row');
      row.appendChild(el('span', '', account.email));
      const remove = el('button', 'link', 'удалить');
      remove.addEventListener('click', async () => {
        await send(PROTOCOL.MSG.REMOVE_ACCOUNT, { email: account.email });
        await renderAccounts();
      });
      row.appendChild(remove);
      accountsBox.appendChild(row);
    }
  }

  $('#do-search').addEventListener('click', async () => {
    const name = $('#search-name').value.trim();
    searchResult.hidden = true;
    searchResult.classList.remove('error');
    try {
      const groups = await send(PROTOCOL.MSG.SEARCH, { name });
      renderSearchGroups(groups);
    } catch (error) {
      flash(searchResult, `Ошибка поиска: ${error.message}`, true);
    }
  });

  function renderSearchGroups(groups) {
    searchResult.replaceChildren();
    let total = 0;
    for (const group of groups) {
      const box = el('div', 'account-group');
      box.appendChild(
        el(
          'div',
          group.ok ? 'account-title' : 'account-title error',
          group.ok ? `${group.email}: найдено ${group.files.length}` : `${group.email}: ошибка — ${group.error}`
        )
      );
      if (group.ok) {
        if (!group.files.length) box.appendChild(el('div', 'muted', 'ничего не найдено'));
        for (const file of group.files) {
          total += 1;
          const row = el('div', 'file-row');
          const info = el(
            'span',
            'file-info',
            `${file.name} · ${formatDate(file.modifiedTime)}${file.size ? ` · ${formatSize(file.size)}` : ''}`
          );
          const download = el('button', 'link', 'скачать');
          download.addEventListener('click', async () => {
            download.disabled = true;
            try {
              const data = await send(PROTOCOL.MSG.DOWNLOAD_FILE, { email: group.email, fileId: file.id });
              info.textContent = `✓ ${data.filename}`;
            } catch (error) {
              info.textContent = `ошибка: ${error.message}`;
            } finally {
              download.disabled = false;
            }
          });
          row.append(info, download);
          box.appendChild(row);
        }
      }
      searchResult.appendChild(box);
    }
    searchResult.prepend(el('div', 'muted', `Всего найдено: ${total}`));
    searchResult.hidden = false;
  }

  function formatDate(iso) {
    return iso ? new Date(iso).toLocaleString('ru-RU') : '—';
  }

  function formatSize(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n <= 0) return '';
    return n >= 1024 * 1024 ? `${(n / 1024 / 1024).toFixed(1)} МБ` : `${Math.ceil(n / 1024)} КБ`;
  }

  // --- Логи ---
  // Логи читаются из storage НАПРЯМУЮ, без фонового слоя: даже если фон не поднялся,
  // вкладка покажет, что успело записаться, и честно скажет, отвечает ли фон (core §2.2).
  // Пинг с таймаутом: зависший фон не должен подвешивать и вкладку логов.
  function withTimeout(promise, ms, message) {
    const timeout = new Promise((_, reject) => setTimeout(() => reject(new Error(message)), ms));
    timeout.catch(() => {}); // проигравшая сторона race не должна давать unhandled rejection
    return Promise.race([promise, timeout]);
  }

  async function renderLogs() {
    const box = $('#logs-list');
    box.replaceChildren();
    box.appendChild(el('div', 'muted', `расширение v${chrome.runtime.getManifest().version}`));
    let swAlive = true;
    let swError = '';
    try {
      await withTimeout(send(PROTOCOL.MSG.GET_LOGS), 5000, 'таймаут 5 с — фон завис при запуске');
    } catch (error) {
      swAlive = false;
      swError = error.message;
    }
    box.appendChild(
      el('div', swAlive ? 'muted' : 'error', swAlive ? 'фон: отвечает' : `фон: НЕ отвечает (${swError})`)
    );
    const stored = await chrome.storage.local.get(PROTOCOL.STORAGE_KEYS.LOGS);
    const logs = stored[PROTOCOL.STORAGE_KEYS.LOGS] || [];
    if (!logs.length) box.appendChild(el('div', 'muted', 'Логов пока нет'));
    for (const line of logs) {
      box.appendChild(el('div', `log-line ${line.level}`, `${line.t} [${line.level}] ${line.message}`));
    }
    box.scrollTop = box.scrollHeight;
  }

  $('#clear-logs').addEventListener('click', async () => {
    await send(PROTOCOL.MSG.CLEAR_LOGS);
    await renderLogs();
  });

  // --- Настройки ---
  const settingsResult = $('#settings-result');
  const clientIdStored = await chrome.storage.local.get(PROTOCOL.STORAGE_KEYS.CLIENT_ID);
  $('#client-id').value = clientIdStored[PROTOCOL.STORAGE_KEYS.CLIENT_ID] || '';
  $('#save-client-id').addEventListener('click', async () => {
    await chrome.storage.local.set({ [PROTOCOL.STORAGE_KEYS.CLIENT_ID]: $('#client-id').value.trim() });
    flash(settingsResult, 'Client ID сохранён', false);
  });
  $('#ext-id').textContent = chrome.runtime.id;

  // Вкладка «Сохранение» видна сразу — грузим статус без ожидания клика.
  renderStatus();
})();
