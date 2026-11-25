// MAIN world, document_start. SSOT конфигурации перехвата контент-слоя.
// chrome.* API в MAIN world недоступны, поэтому настройки живут здесь,
// а имена DOM-событий MAIN↔ISOLATED передаются через documentElement.dataset
// (dataset — часть DOM, он общий для обоих миров).
(function () {
  'use strict';
  window.__AISS_CONFIG = {
    // Кандидаты перехвата по URL. Калибровка 05.11.25 по реальному трафику:
    // сайт тянет чаты через content.googleapis.com/drive/v3/files/<id> (тело JSON — alt=media),
    // метаданные файлов — там же, RPC сайта — *.clients6.google.com/$rpc/.
    // drive.googleapis.com и batchexecute оставлены: другие сценарии (плюс диагностика).
    urlIncludes: ['drive.googleapis.com', 'content.googleapis.com', 'clients6.google.com', 'batchexecute'],
    // Маркеры формы JSON чата: повышают вердикт записи до 'chat'.
    shapeMarkers: ['chunkedPrompt', 'systemInstruction'],
    maxCaptureBytes: 20 * 1024 * 1024,
    events: { capture: 'aiss:capture' },
  };
  document.documentElement.dataset.aissEvents = JSON.stringify(window.__AISS_CONFIG.events);
})();
