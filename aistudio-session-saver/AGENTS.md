# AGENTS.md — правила проекта AI Studio Session Saver

## ОБЯЗАТЕЛЬНО: Чтение документации

Перед любой работой над этим проектом ОБЯЗАТЕЛЬНО прочитать документацию из
`D:\Projects\docusaurus-starter\docs\Sega Mega Note\Моя картотека\software\настройки\global_ai_docs`:

1. `core_rules.md` — базовые правила (универсальные)
2. `agent_tools.md` — контракты CLI-инструментов агента

## Что это

Chrome-расширение MV3, vanilla JS без сборки: сохранение сессий aistudio.google.com
из сетевых данных сайта (не DOM) + поиск файлов на Google Drive по точному имени
(мультиаккаунт). PRP: `D:\Projects\chrome-extensions\tasks\aistudio-session-saver-prp.md`.
Установка и настройка: `docs/SETUP.md`.

## Архитектура (кратко)

- `content/capture-config.js` — SSOT конфига перехвата; имена DOM-событий MAIN↔ISOLATED
  передаются через `documentElement.dataset` (dataset общий для миров, JS-глобалы — нет).
- `content/main-hook.js` — MAIN world: обёртка fetch/XHR, публикует захваты DOM-событием.
  chrome.* API недоступны.
- `content/bridge.js` — ISOLATED world: кнопка на странице, хранит последний захват,
  мост в background через chrome.runtime; debug-флаг для MAIN передаёт через dataset.
- `background/service-worker.js` — маршрутизатор сообщений; единственный слой с сетью,
  OAuth-токенами и chrome.downloads.
- `shared/protocol.json` — SSOT типов сообщений, ключей storage и OAuth-scope.
  Все слои читают его через `chrome.runtime.getURL` + fetch (без импорта JSON-модулей).
- `popup/` — UI: статус сохранения, поиск, логи, настройки (Client ID).
- Логи: единая точка `background/logs.js` → console + chrome.storage.local (кольцевой
  буфер, раздел «Логи» в popup). Ошибки не глотаются (core §2.2). Токены и содержимое
  чатов в логи не пишутся.

## Проверки

- Синтаксис: `node --check` (для TLA-модулей проверять как ESM: копия в temp/*.mjs).
- JSON: валидация `manifest.json` и `shared/protocol.json` через node.
- Ручная QA: цикл валидации из PRP §4 + docs/SETUP.md.
