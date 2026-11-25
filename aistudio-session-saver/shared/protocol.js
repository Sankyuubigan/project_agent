// ССОТ контракта слоёв: типы сообщений, ключи storage, OAuth-скипы.
// ПАРНЫЙ файл shared/protocol.json — его читают контент-скрипты и popup через fetch
// (классические скрипты не умеют import). Менять оба файла СИНХРОННО.
//
// Почему фон берёт протокол отсюда, а не fetch'ем: в v0.1.2–0.1.3 сервис-воркер
// зависал при запуске на fetch chrome-extension:// ресурса (не завершается в части
// окружений — прокси/блокировщики), все сообщения вечно ждали ответа. Статический
// импорт синхронен — висеть нечему.
export const PROTOCOL = Object.freeze({
  MSG: Object.freeze({
    SAVE_SESSION: 'aiss/save-session',
    SAVE_RESPONSE_MD: 'aiss/save-response-md',
    CAPTURE_DATA: 'aiss/capture-data',
    SEARCH: 'aiss/search',
    ADD_ACCOUNT: 'aiss/add-account',
    REMOVE_ACCOUNT: 'aiss/remove-account',
    LIST_ACCOUNTS: 'aiss/list-accounts',
    DOWNLOAD_FILE: 'aiss/download-file',
    DOWNLOAD_BY_ID: 'aiss/download-by-id',
    LOG: 'aiss/log',
    GET_LOGS: 'aiss/get-logs',
    CLEAR_LOGS: 'aiss/clear-logs',
  }),
  STORAGE_KEYS: Object.freeze({
    ACCOUNTS: 'accounts',
    LOGS: 'logs',
    CAPTURE_STATUS: 'captureStatus',
    LAST_CAPTURE: 'lastCapture',
    DEBUG: 'debugMode',
    CLIENT_ID: 'oauthClientId',
  }),
  SCOPES: Object.freeze({
    DRIVE_READONLY: 'https://www.googleapis.com/auth/drive.readonly',
    USERINFO_EMAIL: 'https://www.googleapis.com/auth/userinfo.email',
  }),
});
